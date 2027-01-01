//! process: environment, arguments, working directory, clocks, stdio and exit.
//!
//! Everything that does not change during a run is handed to JS once, at install
//! time, as JSON: reading process.env.HOME or process.argv[2] afterwards is a
//! property read in the engine and costs no host call. Only the things that
//! genuinely change cross the boundary: cwd, chdir, hrtime, memoryUsage, stdio
//! writes and exit.

use std::cell::{Cell, RefCell};
use std::io::{ErrorKind, Read};
use std::rc::Rc;

use tachyon::engine::api::core::{Js, JsString, RuntimeError, Scope, Stream, Value};

use crate::driver::Driver;
use crate::host::env::Env;
use crate::host::pending::{self, Payload};
use crate::modules::{bytes, node_arch, node_platform, quote};

const PRELUDE: &str = include_str!("../../js/process.js");

const STDIN_CHUNK: usize = 16 * 1024;
const STDIN_BACKLOG: usize = 8;

/// Lazily spawned OS stdin reader and cancellation handle for the current parked read.
#[derive(Default)]
struct StdinState {
    rx: RefCell<Option<crate::host::exec::PipeReader<Vec<u8>>>>,
    cancel: RefCell<Option<tokio::sync::mpsc::Sender<()>>>,
}

impl StdinState {
    fn receiver(&self) -> crate::host::exec::PipeReader<Vec<u8>> {
        if let Some(rx) = self.rx.borrow().as_ref() {
            return rx.clone();
        }
        let (tx, rx) = crate::host::exec::pipe_channel::<Vec<u8>>(STDIN_BACKLOG);
        std::thread::spawn(move || {
            let mut stdin = std::io::stdin();
            let mut buf = vec![0u8; STDIN_CHUNK];
            loop {
                match stdin.read(&mut buf) {
                    Ok(0) => return,
                    Ok(n) => {
                        if tx.blocking_send(buf[..n].to_vec()).is_err() {
                            return;
                        }
                    }
                    Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => return,
                }
            }
        });
        *self.rx.borrow_mut() = Some(rx.clone());
        rx
    }

    fn stop(&self) {
        if let Some(cancel) = self.cancel.borrow_mut().take() {
            let _ = cancel.try_send(());
        }
    }
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    let env = driver.host.env.clone();
    {
        let env = env.clone();
        driver
            .context()
            .define_function(&global, "__process_meta", 0, move |_: &mut Scope<'_>| {
                text(&meta(&env))
            })
            .map_err(|error| format!("__process_meta: {error}"))?;
    }

    {
        let env = env.clone();
        driver
            .context()
            .define_function(&global, "__process_cwd", 0, move |_: &mut Scope<'_>| {
                text(&env.cwd().to_string_lossy())
            })
            .map_err(|error| format!("__process_cwd: {error}"))?;
    }

    {
        let env = env.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_chdir",
                1,
                move |scope: &mut Scope<'_>, path: String| {
                    let target = std::path::PathBuf::from(&path);
                    std::env::set_current_dir(&target)
                        .map_err(|error| super::throw(scope, &error.to_string()))?;
                    env.set_cwd(std::env::current_dir().unwrap_or(target));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__process_chdir: {error}"))?;
    }

    {
        let env = env.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_set_env",
                2,
                move |_: &mut Scope<'_>, key: String, value: String| {
                    env.set(&key, &value);
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__process_set_env: {error}"))?;
    }

    {
        let env = env.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_del_env",
                1,
                move |_: &mut Scope<'_>, key: String| {
                    env.remove(&key);
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__process_del_env: {error}"))?;
    }

    {
        let clock = driver.host.clock.clone();
        driver
            .context()
            .define_function(&global, "__process_now_ns", 0, move |_: &mut Scope<'_>| {
                Ok::<Value, RuntimeError>(Value::Float(clock.elapsed_ns()))
            })
            .map_err(|error| format!("__process_now_ns: {error}"))?;
    }

    {
        let clock = driver.host.clock.clone();
        driver
            .context()
            .define_function(&global, "__process_uptime", 0, move |_: &mut Scope<'_>| {
                Ok::<Value, RuntimeError>(Value::Float(clock.elapsed_ns() / 1e9))
            })
            .map_err(|error| format!("__process_uptime: {error}"))?;
    }

    {
        let heap_used = driver.heap_used();
        let cap = driver.heap_cap;
        driver
            .context()
            .define_function(&global, "__process_memory", 0, move |_: &mut Scope<'_>| {
                text(&memory(&heap_used, cap))
            })
            .map_err(|error| format!("__process_memory: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__process_cpu_usage",
                0,
                move |_: &mut Scope<'_>| text(&cpu_usage()),
            )
            .map_err(|error| format!("__process_cpu_usage: {error}"))?;
    }

    {
        let console = driver.host.console.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_write",
                2,
                move |scope: &mut Scope<'_>,
                      stream: String,
                      body: Value|
                      -> Result<Value, RuntimeError> {
                    let stream = if stream == "stderr" {
                        Stream::Stderr
                    } else {
                        Stream::Stdout
                    };
                    match &body {
                        Value::String(text) => {
                            let utf8 = text.to_utf8_lossy();
                            console.raw(stream, utf8.as_bytes());
                        }
                        _ => {
                            let raw = bytes::take(scope, &body)?;
                            console.raw(stream, &raw);
                        }
                    }
                    Ok(Value::Bool(true))
                },
            )
            .map_err(|error| format!("__process_write: {error}"))?;
    }

    let stdin_state = Rc::new(StdinState::default());
    {
        let stdin_state = Rc::clone(&stdin_state);
        let pending = driver.host.pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_stdin_read",
                0,
                move |scope: &mut Scope<'_>| -> Result<Value, RuntimeError> {
                    let rx = stdin_state.receiver();
                    let (cancel_tx, mut cancel_rx) = tokio::sync::mpsc::channel::<()>(1);
                    if let Some(prev) = stdin_state.cancel.borrow_mut().replace(cancel_tx) {
                        let _ = prev.try_send(());
                    }
                    pending::start(scope, &pending, async move {
                        tokio::select! {
                            biased;
                            _ = cancel_rx.recv() => Ok(Payload::Text("paused".to_string())),
                            result = rx.recv() => match result {
                                Ok(bytes) => Ok(Payload::Bytes(bytes)),
                                Err(_) => Ok(Payload::Text("eof".to_string())),
                            },
                        }
                    })
                },
            )
            .map_err(|error| format!("__process_stdin_read: {error}"))?;
    }

    {
        let stdin_state = Rc::clone(&stdin_state);
        driver
            .context()
            .define_function(
                &global,
                "__process_stdin_stop",
                0,
                move |_: &mut Scope<'_>| {
                    stdin_state.stop();
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__process_stdin_stop: {error}"))?;
    }

    {
        use std::io::IsTerminal;
        driver
            .context()
            .define_function(
                &global,
                "__process_isatty",
                1,
                move |_: &mut Scope<'_>, fd: f64| {
                    let answer = match fd as i32 {
                        0 => std::io::stdin().is_terminal(),
                        1 => std::io::stdout().is_terminal(),
                        2 => std::io::stderr().is_terminal(),
                        _ => false,
                    };
                    Ok::<Value, RuntimeError>(Value::Bool(answer))
                },
            )
            .map_err(|error| format!("__process_isatty: {error}"))?;
    }

    {
        let console = driver.host.console.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_exit",
                1,
                move |scope: &mut Scope<'_>, code: f64| -> Result<Value, RuntimeError> {
                    let code = code as i32;
                    // Under a capturing host (tests, benchmarks) exiting would take
                    // the harness with it, so it raises instead and the test can
                    // assert on it. A real run exits the process.
                    if console.is_captured() {
                        return Err(super::throw(scope, &format!("process.exit({code})")));
                    }
                    std::process::exit(code);
                },
            )
            .map_err(|error| format!("__process_exit: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__process_kill",
                2,
                move |_: &mut Scope<'_>, pid: f64, signal: f64| {
                    let reason = match crate::host::signal::send(pid as i32, signal as i32) {
                        Ok(()) => "",
                        Err(reason) => reason,
                    };
                    text(reason)
                },
            )
            .map_err(|error| format!("__process_kill: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(&global, "__process_signals", 0, move |_: &mut Scope<'_>| {
                text(&crate::host::signal::table_json())
            })
            .map_err(|error| format!("__process_signals: {error}"))?;
    }

    {
        // Answers "" when the signal is now watched, or the reason it cannot be (Node's errno
        // name, such as EINVAL for SIGKILL); the prelude turns that into Node's error.
        let signals = driver.host.signals.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_signal_watch",
                1,
                move |_: &mut Scope<'_>, signal: f64| {
                    let answer = match signals.watch(signal as i32) {
                        Ok(()) => String::new(),
                        Err(reason) => reason,
                    };
                    text(&answer)
                },
            )
            .map_err(|error| format!("__process_signal_watch: {error}"))?;
    }

    {
        let signals = driver.host.signals.clone();
        driver
            .context()
            .define_function(
                &global,
                "__process_signal_unwatch",
                1,
                move |_: &mut Scope<'_>, signal: f64| {
                    signals.unwatch(signal as i32);
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__process_signal_unwatch: {error}"))?;
    }

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("process prelude: {error}"))?;

    {
        let emit = driver
            .eval("globalThis.__process_signal_emit")
            .map_err(|error| format!("__process_signal_emit: {error}"))?;
        let Value::Object(object) = &emit else {
            return Err("__process_signal_emit is not a function".into());
        };
        let callable = driver
            .context()
            .as_callable(object)
            .map_err(|error| format!("__process_signal_emit: {error}"))?
            .ok_or("__process_signal_emit is not a function")?;
        driver.host.signals.set_emit(callable);
    }

    let process = driver
        .eval("globalThis.process")
        .map_err(|error| format!("process object: {error}"))?;
    let names = [
        "env",
        "argv",
        "argv0",
        "execPath",
        "execArgv",
        "title",
        "release",
        "emitWarning",
        "umask",
        "kill",
        "platform",
        "arch",
        "pid",
        "ppid",
        "version",
        "versions",
        "cwd",
        "chdir",
        "nextTick",
        "hrtime",
        "uptime",
        "cpuUsage",
        "memoryUsage",
        "exit",
        "stdin",
        "stdout",
        "stderr",
        "on",
        "off",
        "once",
        "emit",
    ];
    let mut exports = vec![("default".to_string(), process.clone())];
    exports.extend(super::collect(driver, &process, &names)?);
    super::define_with_alias(driver, "process", exports)?;
    Ok(())
}

fn text(body: &str) -> Result<Value, RuntimeError> {
    let body =
        JsString::try_from_utf8(body).map_err(|error| RuntimeError::Internal(error.to_string()))?;
    Ok(Value::String(body))
}

/// The id of the process that started this one, as Node's process.ppid reports it. Read once,
/// with the rest of the meta: a reparented process keeps the number it started with, which is
/// what a script comparing it against its launcher wants.
#[cfg(unix)]
fn parent_pid() -> u32 {
    std::os::unix::process::parent_id()
}

/// Windows keeps the parent's id in the process list, not behind a call of its own: walk a
/// Toolhelp snapshot to this process's entry. 0 when the snapshot cannot be taken.
#[cfg(windows)]
fn parent_pid() -> u32 {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    let me = std::process::id();
    // SAFETY: the snapshot handle is checked before use and closed once; the entry is a plain
    // struct whose dwSize is set as the API requires before the first call.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return 0;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut parent = 0;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            if entry.th32ProcessID == me {
                parent = entry.th32ParentProcessID;
                break;
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        parent
    }
}

#[cfg(not(any(unix, windows)))]
fn parent_pid() -> u32 {
    0
}

/// What does not change: paths, ids, versions and the environment snapshot.
fn meta(env: &Env) -> String {
    let args = env.args();
    let mut out = String::with_capacity(512);
    out.push('{');
    out.push_str("\"execPath\":");
    out.push_str(&quote(
        &std::env::current_exe()
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_default(),
    ));
    out.push_str(",\"platform\":");
    out.push_str(&quote(node_platform()));
    out.push_str(",\"arch\":");
    out.push_str(&quote(node_arch()));
    out.push_str(&format!(",\"pid\":{}", std::process::id()));
    out.push_str(&format!(",\"ppid\":{}", parent_pid()));
    out.push_str(",\"version\":");
    out.push_str(&quote(concat!("v", env!("CARGO_PKG_VERSION"))));
    out.push_str(",\"argv\":[");
    for (index, argument) in args.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&quote(argument));
    }
    out.push(']');
    out.push_str(",\"env\":{");
    for (index, (key, value)) in env.all().iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&quote(key));
        out.push(':');
        out.push_str(&quote(value));
    }
    out.push('}');
    out.push_str(",\"versions\":{");
    out.push_str(&format!("\"xmas\":{}", quote(env!("CARGO_PKG_VERSION"))));
    out.push('}');
    out.push('}');
    out
}

/// memoryUsage: the heap numbers come from the engine's own report, the
/// resident part from the kernel. external and arrayBuffers are reported as
/// zero until the engine tracks them separately.
fn memory(heap_used: &Rc<Cell<usize>>, cap: usize) -> String {
    // Every number is the realm's own heap. Resident memory belongs to the
    // machine, not to this realm, so it is not reported: rss is the heap the
    // engine has reserved. external and arrayBuffers stay zero because buffers
    // and typed arrays are allocated inside that same heap here.
    let used = heap_used.get();
    format!(
        "{{\"rss\":{used},\"heapTotal\":{cap},\"heapUsed\":{used},\"external\":0,\"arrayBuffers\":0}}"
    )
}

fn cpu_usage() -> String {
    #[cfg(all(unix, feature = "libc"))]
    let (user, system) = {
        let mut usage = std::mem::MaybeUninit::<libc::rusage>::zeroed();
        let rc = unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) };
        if rc == 0 {
            let usage = unsafe { usage.assume_init() };
            let to_us = |tv: libc::timeval| -> u64 {
                u64::try_from(tv.tv_sec).unwrap_or(0) * 1_000_000
                    + u64::try_from(tv.tv_usec).unwrap_or(0)
            };
            (to_us(usage.ru_utime), to_us(usage.ru_stime))
        } else {
            (0, 0)
        }
    };
    #[cfg(windows)]
    let (user, system) = {
        #[repr(C)]
        #[derive(Default)]
        struct FileTime {
            low: u32,
            high: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut std::ffi::c_void;
            fn GetProcessTimes(
                process: *mut std::ffi::c_void,
                creation: *mut FileTime,
                exit: *mut FileTime,
                kernel: *mut FileTime,
                user: *mut FileTime,
            ) -> i32;
        }
        let mut creation = FileTime::default();
        let mut exit = FileTime::default();
        let mut kernel = FileTime::default();
        let mut user_t = FileTime::default();
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut creation,
                &mut exit,
                &mut kernel,
                &mut user_t,
            )
        };
        if ok != 0 {
            let to_us =
                |ft: &FileTime| -> u64 { ((u64::from(ft.high) << 32) | u64::from(ft.low)) / 10 };
            (to_us(&user_t), to_us(&kernel))
        } else {
            (0, 0)
        }
    };
    #[cfg(not(any(all(unix, feature = "libc"), windows)))]
    let (user, system) = (0u64, 0u64);
    #[cfg(not(any(unix, windows)))]
    let (user, system) = (0u64, 0u64);
    format!("{{\"user\":{user},\"system\":{system}}}")
}
