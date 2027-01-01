//! Running a command: the child, its two pipes and its exit status.
//!
//! Every blocking step has a thread of its own so the realm thread never waits on one: a reader
//! thread per pipe pushes chunks into a channel, and a watcher thread polls the child until it is
//! gone. JS gets those channels as promises under `src/modules/exec.rs`; nothing here touches the
//! engine.
//!
//! The command is one line of shell, run by the platform's own shell. That is what a
//! `$\`...\`` template means, and it is why quoting lives on the JS side.

use std::io::{ErrorKind, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::host::Env;
use tokio::sync::mpsc;

/// Multiple JS reads compete for one stream, rather than receiving copies.
/// Only the reader holding the FIFO turn can register an mpsc waker. Dropping
/// its future releases the turn; a cancelled read never consumes a chunk.
pub struct PipeReader<T>(Arc<Pipe<T>>);

struct Pipe<T> {
    turn: tokio::sync::Mutex<()>,
    // Held for a single poll only. PTY close must synchronously wake a writer
    // blocked on a full queue, even while another task is waiting for input.
    receiver: Mutex<mpsc::Receiver<T>>,
}

impl<T> Clone for PipeReader<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

pub(crate) fn pipe_channel<T>(capacity: usize) -> (mpsc::Sender<T>, PipeReader<T>) {
    let (tx, rx) = mpsc::channel(capacity);
    let reader = PipeReader(Arc::new(Pipe {
        turn: tokio::sync::Mutex::new(()),
        receiver: Mutex::new(rx),
    }));
    (tx, reader)
}

impl<T> PipeReader<T> {
    pub async fn recv(&self) -> Result<T, std::sync::mpsc::RecvError> {
        let _turn = self.0.turn.lock().await;
        std::future::poll_fn(|cx| self.0.receiver.lock().unwrap().poll_recv(cx))
            .await
            .ok_or(std::sync::mpsc::RecvError)
    }

    pub fn close(&self) {
        self.0.receiver.lock().unwrap().close();
    }

    pub fn is_closed(&self) -> bool {
        self.0.receiver.lock().unwrap().is_closed()
    }
}

/// How long the watcher sleeps between checks. `Child::wait` would hold the child for as long as
/// it runs, and holding it is exactly what would keep `kill` from taking the lock; so it polls a
/// child that is already running as fast as one process exits.
const WATCH_EVERY: Duration = Duration::from_millis(5);

/// How much of a pipe is handed to JS in one chunk, and how many chunks may sit unread before the
/// child is pushed back on.
const CHUNK: usize = 16 * 1024;
const BACKLOG: usize = 8;

/// How a command is started: one line of shell, or a program and its arguments.
pub enum Recipe<'a> {
    /// Through the platform's default shell, which is what a template means.
    Shell(&'a str),
    /// Through an explicit shell (e.g. Git Bash on Windows) when `$.shell` is set.
    ShellWith(&'a str, Option<&'a str>),
    /// Straight to the program, with an argv: no shell, so no quoting and no globs.
    Argv(&'a str, &'a [String]),
}

/// Where the command's input comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stdin {
    /// Closed: the command reads end-of-file at once.
    Null,
    /// A pipe, which the caller writes into through `Running::stdin`.
    Pipe,
    /// Inherited from this process's own standard input.
    Inherit,
}

/// Where one of the command's output streams goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StreamMode {
    /// A pipe, read through `Running::stdout` / `Running::stderr`.
    Pipe,
    /// The file descriptor this process already has.
    Inherit,
    /// Discarded (`/dev/null` / `NUL`).
    Ignore,
}

/// Where the command's output goes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Stdout {
    /// A pipe, read through `Running::stdout` and `Running::stderr`.
    Pipe,
    /// The file descriptors this process already has. Nothing is captured, which is what a
    /// program that talks to the terminal wants: its output is the terminal's.
    Inherit,
}

/// Per-descriptor stdio configuration for a spawned child process.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct StdioConfig {
    pub stdin: Stdin,
    pub stdout: StreamMode,
    pub stderr: StreamMode,
}

/// Process-creation flags for [`spawn_with_options`].
#[derive(Clone, Copy, Default)]
pub struct SpawnOptions {
    /// Start the child in its own session / process group (`setsid` on Unix; detached/new group on Windows).
    pub detached: bool,
    /// Suppress creating a console window on Windows (`CREATE_NO_WINDOW`).
    pub windows_hide: bool,
    /// Pass arguments verbatim without C-runtime escaping on Windows.
    pub windows_verbatim_arguments: bool,
}

/// One running command.
pub struct Running {
    child: Arc<Mutex<Child>>,
    /// The operating system's id for the child: the pid fork gave it on unix, the process id
    /// CreateProcess gave it on windows. Read once at start, so it stays readable after the exit.
    pub pid: u32,
    /// The child leads a process group of its own (on windows: is a shell whose tree `kill` ends),
    /// so `kill` can reach what it started.
    #[cfg_attr(not(any(all(unix, feature = "libc"), windows)), allow(dead_code))]
    group: bool,
    pub stdout: PipeReader<Vec<u8>>,
    pub stderr: PipeReader<Vec<u8>>,
    /// Where to write the command's input. Dropping it closes the pipe, which is how a command
    /// that reads until end-of-file is told there is no more.
    pub stdin: Option<mpsc::Sender<Vec<u8>>>,
    /// One JSON message: `{"code":0,"signal":null}`, sent once the child is gone.
    pub status: PipeReader<String>,
    /// The signal [`Running::signal`] ended the child with, 0 for none. Windows has no signals to
    /// read back off the exit status, so the status reports this one instead, as libuv does.
    #[cfg_attr(unix, allow(dead_code))]
    signaled: Arc<AtomicI32>,
}

impl Running {
    /// Send a chosen signal. On unix this is kill(2) on the child's pid; windows has no signals, so
    /// every one of them ends the process, as Node does there.
    ///
    /// Returns `Ok(true)` if the signal was delivered, or `Ok(false)` if the child has already
    /// exited.
    pub fn signal(&self, number: i32) -> Result<bool, String> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| "the child's lock is poisoned".to_string())?;
        if child
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_some()
        {
            return Ok(false);
        }
        #[cfg(all(unix, feature = "libc"))]
        {
            let pid = child.id() as libc::pid_t;
            if unsafe { libc::kill(pid, number) } < 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ESRCH) {
                    return Ok(false);
                }
                return Err(error.to_string());
            }
            Ok(true)
        }
        #[cfg(not(all(unix, feature = "libc")))]
        {
            if number == 0 {
                return Ok(true);
            }
            match child.kill() {
                Ok(()) => {
                    // The watcher needs this lock to see the child go, so the exit it reports is
                    // this one.
                    self.signaled.store(number, Ordering::SeqCst);
                    Ok(true)
                }
                Err(error) => {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        Ok(false)
                    } else {
                        Err(error.to_string())
                    }
                }
            }
        }
    }

    /// Kill the child. There is no way to send it a chosen signal without libc, so this is SIGKILL
    /// on unix and TerminateProcess on windows, which is what "stop it" means on both.
    ///
    /// A shell command started by [`spawn`] leads its own process group, and on unix the whole group
    /// is killed: a shell that forks the command instead of exec'ing it (dash, which is `/bin/sh` on
    /// Debian and Ubuntu, does that even for `sh -c 'sleep 30'`) would otherwise die alone, and the
    /// orphan would hold the pipes open until it finished on its own.
    pub fn kill(&self) -> Result<(), String> {
        let mut child = self
            .child
            .lock()
            .map_err(|_| "the child's lock is poisoned".to_string())?;
        #[cfg(all(unix, feature = "libc"))]
        if self.group {
            // Once the child is reaped its own pid may be reused UNLESS an inherited stdout/stderr
            // pipe from this launch is still open (meaning at least one descendant in `group`
            // still holds it and the kernel cannot reuse this pgid as a PID in another session, or
            // wait: sending SIGKILL to `-group` only while a pipe stays open ends orphaned
            // grandchildren such as `sleep 30 &` after `sh` exited!).
            let exited = child
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_some();
            if exited && self.stdout.is_closed() && self.stderr.is_closed() {
                return Ok(());
            }
            let group = child.id() as libc::pid_t;
            if unsafe { libc::kill(-group, libc::SIGKILL) } < 0 {
                let error = std::io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ESRCH) {
                    return Ok(());
                }
                return Err(error.to_string());
            }
            return Ok(());
        }
        // The same on windows: TerminateProcess on cmd.exe leaves the command it started running,
        // holding the pipes open, so the tree goes.
        #[cfg(windows)]
        if self.group
            && child
                .try_wait()
                .map_err(|error| error.to_string())?
                .is_none()
        {
            let _ = Command::new("taskkill")
                .args(["/T", "/F", "/PID", &child.id().to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        child.kill().map_err(|error| error.to_string())
    }
}

/// Everything a command said, for the calls that have to wait rather than listen.
pub struct Captured {
    /// The child's operating-system id, as [`Running::pid`].
    pub pid: u32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub status: String,
}

/// Start a command and hand back the channels its output will arrive on.
pub fn spawn(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    stdin: Stdin,
) -> Result<Running, String> {
    launch(
        recipe,
        cwd,
        env,
        StdioConfig {
            stdin,
            stdout: StreamMode::Pipe,
            stderr: StreamMode::Pipe,
        },
        true,
        SpawnOptions::default(),
    )
}

/// Start a command whose output goes where the caller says.
///
/// With [`Stdout::Inherit`] the two receivers come back already closed: there are no bytes to
/// read, because the child wrote them itself. `stdin` still works the same either way.
pub fn spawn_with_stdout(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    stdin: Stdin,
    stdout_where: Stdout,
) -> Result<Running, String> {
    let mode = match stdout_where {
        Stdout::Pipe => StreamMode::Pipe,
        Stdout::Inherit => StreamMode::Inherit,
    };
    launch(
        recipe,
        cwd,
        env,
        StdioConfig {
            stdin,
            stdout: mode,
            stderr: mode,
        },
        false,
        SpawnOptions::default(),
    )
}

/// Start a command with independent stdin/stdout/stderr configuration.
pub fn spawn_with_stdio(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    stdio: StdioConfig,
) -> Result<Running, String> {
    spawn_with_options(recipe, cwd, env, stdio, SpawnOptions::default())
}

/// Start a command with independent stdio configuration and process-creation flags.
pub fn spawn_with_options(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    stdio: StdioConfig,
    options: SpawnOptions,
) -> Result<Running, String> {
    launch(recipe, cwd, env, stdio, false, options)
}

/// Start a command, in a process group of its own when `group` is set (unix only; elsewhere it is
/// ignored). Only [`spawn`] asks for one: `child_process` keeps Node's meaning, where a signal goes
/// to the child alone unless `options.detached` puts it in its own session (`setsid`), and otherwise
/// the child shares the terminal's group so Ctrl-C reaches it.
fn launch(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    stdio: StdioConfig,
    group: bool,
    options: SpawnOptions,
) -> Result<Running, String> {
    // On windows there are no process groups; `group` there means `kill` takes the whole tree.
    let group =
        group && (cfg!(unix) || matches!(recipe, Recipe::Shell(_) | Recipe::ShellWith(_, _)));
    let mut child = start(recipe, cwd, env, stdio, group, options)?;
    let pid = child.id();

    let (stdout_tx, stdout) = pipe_channel(BACKLOG);
    let (stderr_tx, stderr) = pipe_channel(BACKLOG);
    let (status_tx, status) = pipe_channel(1);

    if stdio.stdout == StreamMode::Pipe {
        if let Some(pipe) = child.stdout.take() {
            pump(pipe, stdout_tx);
        }
    } else {
        // Non-piped stream: drop sender immediately so any reader sees EOF.
        drop(stdout_tx);
    }

    if stdio.stderr == StreamMode::Pipe {
        if let Some(pipe) = child.stderr.take() {
            pump(pipe, stderr_tx);
        }
    } else {
        drop(stderr_tx);
    }

    let stdin = child.stdin.take().map(feed);

    let child = Arc::new(Mutex::new(child));
    let signaled = Arc::new(AtomicI32::new(0));
    watch(Arc::clone(&child), Arc::clone(&signaled), status_tx);

    Ok(Running {
        child,
        pid,
        group,
        stdout,
        stderr,
        stdin,
        status,
        signaled,
    })
}

/// Run a command to its end and keep everything it said. This waits, which is what a synchronous
/// call is for: it blocks the thread that asked, and only that thread.
pub fn capture(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    input: Option<&[u8]>,
) -> Result<Captured, String> {
    capture_with_options(recipe, cwd, env, input, SpawnOptions::default())
}

/// Blocking capture with explicit [`SpawnOptions`].
pub fn capture_with_options(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    input: Option<&[u8]>,
    options: SpawnOptions,
) -> Result<Captured, String> {
    let mut child = start(
        recipe,
        cwd,
        env,
        StdioConfig {
            stdin: Stdin::Pipe,
            stdout: StreamMode::Pipe,
            stderr: StreamMode::Pipe,
        },
        false,
        options,
    )?;
    let pid = child.id();

    let writing = child.stdin.take().map(|pipe| {
        let input = input.unwrap_or_default().to_vec();
        std::thread::spawn(move || {
            let mut pipe = pipe;
            if !input.is_empty() {
                let _ = pipe.write_all(&input);
            }
            // Dropping the pipe is the end of the input.
        })
    });

    // Both pipes are read on their own threads: reading them in turn would deadlock on a command
    // that fills the one we are not reading.
    let out = child.stdout.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    });
    let err = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    });

    let status = child.wait().map_err(|error| error.to_string())?;
    let stdout = out.map(join).unwrap_or_default();
    let stderr = err.map(join).unwrap_or_default();
    if let Some(writing) = writing {
        let _ = writing.join();
    }

    Ok(Captured {
        pid,
        stdout,
        stderr,
        status: describe(status, 0),
    })
}

fn join(reader: std::thread::JoinHandle<Vec<u8>>) -> Vec<u8> {
    reader.join().unwrap_or_default()
}

/// The environment a child runs with, from the JSON JS sends.
///
/// `null` (or nothing) means the caller passed no `env`, so the child gets `current`: this
/// runtime's `process.env` as JS sees it now, writes included. An object is the whole environment
/// and replaces ours, which is Node's meaning; `{}` is an empty one. Values must be strings (JS
/// turns them into strings first, as Node does).
pub fn environment(json: &str, current: &Env) -> Result<Vec<(String, String)>, String> {
    let value: serde_json::Value = if json.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_str(json).map_err(|error| format!("environment: {error}"))?
    };
    let object = match value {
        serde_json::Value::Null => return Ok(current.all()),
        serde_json::Value::Object(object) => object,
        _ => return Err("environment: expected an object".to_string()),
    };
    let mut entries = Vec::with_capacity(object.len());
    for (name, value) in object {
        match value {
            serde_json::Value::String(value) => entries.push((name, value)),
            _ => return Err(format!("environment: {name} is not a string")),
        }
    }
    Ok(entries)
}

/// Build the command and start it, with the three standard streams set up as asked.
#[cfg(windows)]
pub(crate) fn resolve_program(
    program: &str,
    env: &[(String, String)],
) -> Result<std::path::PathBuf, String> {
    if program.contains('/') || program.contains('\\') || program.contains(':') {
        return Ok(std::path::PathBuf::from(program));
    }
    let path_val = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v.as_str())
        .unwrap_or("");
    let pathext = env
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("PATHEXT"))
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD");
    let exts: Vec<&str> = pathext.split(';').filter(|e| !e.is_empty()).collect();
    let has_exec_ext = std::path::Path::new(program)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            exts.iter()
                .any(|p| p.trim_start_matches('.').eq_ignore_ascii_case(e))
        });
    let mut dirs: Vec<std::path::PathBuf> = path_val
        .split(';')
        .map(|s| s.trim().trim_matches('"'))
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .collect();
    // Win32 shells fall back to %SystemRoot%\System32 and %SystemRoot% when callers pass an
    // explicit environment without PATH (e.g. `{}`). Keep an explicit non-empty PATH scoped so
    // callers restricting PATH do not accidentally pick up system binaries.
    if dirs.is_empty() {
        let system_root = env
            .iter()
            .find(|(k, v)| k.eq_ignore_ascii_case("SystemRoot") && !v.is_empty())
            .or_else(|| {
                env.iter()
                    .find(|(k, v)| k.eq_ignore_ascii_case("windir") && !v.is_empty())
            })
            .map(|(_, v)| v.clone())
            .or_else(|| std::env::var("SystemRoot").ok().filter(|v| !v.is_empty()))
            .or_else(|| std::env::var("windir").ok().filter(|v| !v.is_empty()))
            .unwrap_or_else(|| r"C:\Windows".to_string());
        let root_path = std::path::PathBuf::from(system_root.trim_end_matches(['\\', '/']));
        dirs.push(root_path.join("System32"));
        dirs.push(root_path);
    }
    for dir in &dirs {
        if has_exec_ext {
            let candidate = dir.join(program);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
        for ext in &exts {
            let mut name = String::with_capacity(program.len() + ext.len() + 1);
            name.push_str(program);
            if !ext.starts_with('.') {
                name.push('.');
            }
            name.push_str(ext);
            let candidate = dir.join(&name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(format!(
        "ENOENT: no such file or directory, spawn '{program}'"
    ))
}

fn start(
    recipe: Recipe<'_>,
    cwd: Option<&str>,
    env: &[(String, String)],
    stdio: StdioConfig,
    group: bool,
    options: SpawnOptions,
) -> Result<Child, String> {
    // A program carried in a compiled executable is written out to a real file first.
    let real = match recipe {
        Recipe::Argv(program, arguments) => crate::vfs::for_spawn(program, arguments, cwd)?,
        _ => crate::vfs::for_spawn("", &[], cwd)?,
    };
    let recipe = match (&real, recipe) {
        (Some((program, arguments, _)), Recipe::Argv(..)) => {
            Recipe::Argv(program.as_str(), arguments.as_slice())
        }
        (_, recipe) => recipe,
    };
    let cwd = match &real {
        Some((_, _, dir)) => dir.as_deref(),
        None => cwd,
    };
    let mut builder = match recipe {
        Recipe::Shell(command) => shell(command, None),
        Recipe::ShellWith(command, custom) => {
            #[cfg(windows)]
            let custom_resolved = match custom {
                Some(sh) if !sh.contains('/') && !sh.contains('\\') && !sh.contains(':') => {
                    Some(resolve_program(sh, env)?)
                }
                other => other.map(std::path::PathBuf::from),
            };
            #[cfg(not(windows))]
            let custom_resolved = custom.map(std::path::PathBuf::from);
            shell(command, custom_resolved.as_deref())
        }
        Recipe::Argv(program, arguments) => {
            #[cfg(windows)]
            let mut builder = Command::new(resolve_program(program, env)?);
            #[cfg(not(windows))]
            let mut builder = Command::new(program);
            #[cfg(windows)]
            if options.windows_verbatim_arguments {
                use std::os::windows::process::CommandExt;
                for argument in arguments.iter() {
                    builder.raw_arg(argument);
                }
            } else {
                builder.args(arguments);
            }
            #[cfg(not(windows))]
            builder.args(arguments);
            builder
        }
    };

    if let Some(dir) = cwd {
        builder.current_dir(dir);
    }
    // `env` is the child's whole environment, never an addition to ours: without the clear,
    // `Command` would hand the child everything this process holds (tokens, keys) underneath what
    // the caller asked for. "Inherit" is resolved by the caller into the full list, see
    // [`environment`].
    builder.env_clear();
    for (name, value) in env {
        builder.env(name, value);
    }
    let map_out = |mode: StreamMode| match mode {
        StreamMode::Pipe => Stdio::piped(),
        StreamMode::Inherit => Stdio::inherit(),
        StreamMode::Ignore => Stdio::null(),
    };
    builder
        .stdin(match stdio.stdin {
            Stdin::Null => Stdio::null(),
            Stdin::Pipe => Stdio::piped(),
            Stdin::Inherit => Stdio::inherit(),
        })
        .stdout(map_out(stdio.stdout))
        .stderr(map_out(stdio.stderr));

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        if options.detached {
            #[cfg(feature = "libc")]
            unsafe {
                builder.pre_exec(|| {
                    if libc::setsid() == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    Ok(())
                });
            }
            #[cfg(not(feature = "libc"))]
            {
                builder.process_group(0);
            }
        } else if group {
            builder.process_group(0);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = group;
        let mut flags = 0u32;
        if options.windows_hide {
            flags |= CREATE_NO_WINDOW;
        }
        if options.detached {
            flags |= CREATE_NEW_PROCESS_GROUP;
            // Win32 CreateProcessW rejects combining DETACHED_PROCESS and CREATE_NO_WINDOW
            // (ERROR_INVALID_PARAMETER); when both are requested, CREATE_NO_WINDOW keeps it hidden.
            if !options.windows_hide {
                flags |= DETACHED_PROCESS;
            }
        }
        if flags != 0 {
            builder.creation_flags(flags);
        }
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (group, options);

    builder.spawn().map_err(|error| {
        let prefix = match error.kind() {
            ErrorKind::NotFound => "ENOENT",
            ErrorKind::PermissionDenied => "EACCES",
            _ => "EIO",
        };
        format!("{prefix}: {}: {error}", describe_recipe(&recipe))
    })
}

fn describe_recipe(recipe: &Recipe<'_>) -> String {
    match recipe {
        Recipe::Shell(command) | Recipe::ShellWith(command, _) => (*command).to_string(),
        Recipe::Argv(program, arguments) => {
            let mut line = (*program).to_string();
            for argument in arguments.iter() {
                line.push(' ');
                line.push_str(argument);
            }
            line
        }
    }
}

/// The platform's shell, one line of it.
fn shell(command: &str, custom: Option<&std::path::Path>) -> Command {
    // What Node runs: `cmd.exe /d /s /c "<command>"`, the line handed over as written. Through
    // `arg` it would be quoted for the C runtime's argv rules, which cmd.exe does not follow: every
    // `"` inside came out as `\"`, and a quoted value no longer was one.
    #[cfg(windows)]
    let shell = {
        use std::os::windows::process::CommandExt;
        match custom {
            Some(path) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let mut cmd = Command::new(path);
                if name == "cmd" || name == "cmd.exe" {
                    cmd.raw_arg(format!("/d /s /c \"{command}\""));
                } else if name == "powershell"
                    || name == "powershell.exe"
                    || name == "pwsh"
                    || name == "pwsh.exe"
                {
                    cmd.args(["-NoProfile", "-Command", command]);
                } else {
                    cmd.arg("-c").arg(command);
                }
                cmd
            }
            None => {
                let mut cmd = Command::new("cmd.exe");
                cmd.raw_arg(format!("/d /s /c \"{command}\""));
                cmd
            }
        }
    };
    #[cfg(not(windows))]
    let shell = {
        let mut cmd = match custom {
            Some(path) => Command::new(path),
            None => Command::new("/bin/sh"),
        };
        cmd.arg("-c").arg(command);
        cmd
    };
    shell
}

/// Read a pipe to its end on a thread of its own. Dropping the sender at the end is what tells JS
/// the pipe closed, so there is no separate end-of-file message to send.
fn pump(mut pipe: impl Read + Send + 'static, into: mpsc::Sender<Vec<u8>>) {
    std::thread::spawn(move || {
        let mut buffer = vec![0u8; CHUNK];
        loop {
            match pipe.read(&mut buffer) {
                Ok(0) => return,
                Ok(read) => {
                    // A full channel means JS is behind: waiting here is the backpressure the
                    // child feels, and it costs nothing on this thread.
                    if into.blocking_send(buffer[..read].to_vec()).is_err() {
                        return;
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return,
            }
        }
    });
}

/// Take what JS writes and put it in the command's input.
fn feed(mut pipe: std::process::ChildStdin) -> mpsc::Sender<Vec<u8>> {
    let (into, mut from) = mpsc::channel::<Vec<u8>>(BACKLOG);
    std::thread::spawn(move || {
        while let Some(bytes) = from.blocking_recv() {
            if pipe.write_all(&bytes).is_err() {
                return;
            }
            let _ = pipe.flush();
        }
        // Dropping the pipe here is the end of the input.
    });
    into
}

/// Poll the child until it is gone, then say how it went.
fn watch(child: Arc<Mutex<Child>>, signaled: Arc<AtomicI32>, into: mpsc::Sender<String>) {
    std::thread::spawn(move || {
        loop {
            let status = {
                let mut child = match child.lock() {
                    Ok(child) => child,
                    Err(_) => return,
                };
                match child.try_wait() {
                    Ok(Some(status)) => status,
                    Ok(None) => {
                        drop(child);
                        std::thread::sleep(WATCH_EVERY);
                        continue;
                    }
                    Err(_) => return,
                }
            };
            let _ = into.blocking_send(describe(status, signaled.load(Ordering::SeqCst)));
            return;
        }
    });
}

/// How the child ended, as JSON, because that is what crosses the pending channel as text.
///
/// `signaled` is the signal [`Running::signal`] sent, 0 for none; only windows reads it.
fn describe(status: std::process::ExitStatus, signaled: i32) -> String {
    #[cfg(not(unix))]
    if signaled != 0 {
        return format!("{{\"code\":null,\"signal\":{signaled}}}");
    }
    #[cfg(unix)]
    let _ = signaled;
    let code = match status.code() {
        Some(code) => code.to_string(),
        None => "null".to_string(),
    };
    #[cfg(unix)]
    let signal = {
        use std::os::unix::process::ExitStatusExt;
        match status.signal() {
            Some(signal) => signal.to_string(),
            None => "null".to_string(),
        }
    };
    #[cfg(not(unix))]
    let signal = "null".to_string();
    format!("{{\"code\":{code},\"signal\":{signal}}}")
}

/// Clear `HANDLE_FLAG_INHERIT` on this process's standard handles so detached or ignored
/// grandchildren cannot accidentally inherit a parent's stdout/stderr pipes and block EOF.
#[cfg(windows)]
pub fn clear_stdio_inheritance() {
    use std::ffi::c_void;

    const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn SetHandleInformation(object: *mut c_void, mask: u32, flags: u32) -> i32;
    }

    let invalid = std::ptr::without_provenance_mut::<c_void>(usize::MAX);
    for std_handle in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        let handle = unsafe { GetStdHandle(std_handle) };
        if !handle.is_null() && handle != invalid {
            unsafe {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

#[cfg(test)]
mod pipe_tests {
    use super::pipe_channel;
    use futures_lite::future::{block_on, poll_once};

    #[test]
    fn cancelled_read_releases_next_reader_and_close_releases_writer() {
        block_on(async {
            let (tx, first) = pipe_channel(1);
            let second = first.clone();
            let mut waiting = Box::pin(first.recv());
            let mut next = Box::pin(second.recv());
            assert!(poll_once(&mut waiting).await.is_none());
            assert!(poll_once(&mut next).await.is_none());
            drop(waiting);
            tx.send(1).await.unwrap();
            assert_eq!(next.await, Ok(1));

            tx.send(2).await.unwrap();
            let mut blocked = Box::pin(tx.send(3));
            assert!(poll_once(&mut blocked).await.is_none());
            first.close();
            assert_eq!(blocked.await.unwrap_err().0, 3);
            assert_eq!(second.recv().await, Ok(2));
            assert_eq!(second.recv().await, Err(std::sync::mpsc::RecvError));
        });
    }
}
