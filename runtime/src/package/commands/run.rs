//! Run command implementation.

use color_eyre::eyre::{ContextCompat, Result};
use color_eyre::owo_colors::OwoColorize;
use compact_str::CompactString;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, exit};
use std::time::{Duration, Instant};

use crate::package::commands::exec::shell;
use crate::package::commands::{install, new_path};
use crate::package::progress::PROGRESS_BAR;
use crate::package::util::read_package;
use crate::package::watch::watch;

/// Terminate a supervised child and its entire process group, then reap it so no zombie remains.
pub fn terminate_child_tree(child: &mut Child) {
    let pid = child.id();

    #[cfg(unix)]
    {
        unsafe extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        const SIGTERM: i32 = 15;
        const SIGKILL: i32 = 9;

        // Signal the entire process group (child was spawned with process_group(0)).
        unsafe {
            kill(-(pid as i32), SIGTERM);
        }
        let deadline = Instant::now() + Duration::from_millis(200);
        loop {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => break,
            }
        }
        unsafe {
            kill(-(pid as i32), SIGKILL);
        }
        let _ = child.wait();
    }

    #[cfg(not(unix))]
    {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// Configure a command to run in its own process group so restart can terminate the whole tree.
fn configure_process_group(cmd: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
}

/// Supervise a restartable child command under `watch_paths`.
///
/// The watcher is created before the first spawn so edits that happen during startup are never
/// missed. When a watched file changes, the running child process group is terminated and reaped
/// cleanly before respawning. If the child exits on its own (including with a non-zero exit code),
/// the supervisor stays alive and waits for the next file change.
fn supervise_loop(
    watch_paths: &[PathBuf],
    mut spawn_child: impl FnMut() -> Result<Child>,
) -> Result<()> {
    let watcher = watch(watch_paths.iter().map(|path| path.as_ref()))?;

    loop {
        let mut child = match spawn_child() {
            Ok(child) => child,
            Err(err) => {
                eprintln!("{} {err:#}", " WATCH ".on_red());
                let event = watcher.next();
                log_change(&event.paths);
                continue;
            }
        };

        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        let code = status.code().unwrap_or(1);
                        eprintln!(
                            "{} Process exited with code {code}; waiting for changes...",
                            " WATCH ".on_purple()
                        );
                    }
                    // Wait for the next file change before respawning.
                    let event = watcher.next();
                    while watcher.try_next().is_some() {}
                    log_change(&event.paths);
                    break;
                }
                Ok(None) => {
                    if let Some(event) = watcher.next_timeout(Duration::from_millis(20)) {
                        while watcher.try_next().is_some() {}
                        log_change(&event.paths);
                        terminate_child_tree(&mut child);
                        break;
                    }
                }
                Err(_) => {
                    terminate_child_tree(&mut child);
                    let event = watcher.next();
                    while watcher.try_next().is_some() {}
                    log_change(&event.paths);
                    break;
                }
            }
        }
    }
}

fn log_change(paths: &[PathBuf]) {
    let display = paths
        .first()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "<unknown>".to_string());
    PROGRESS_BAR.suspend(|| {
        eprintln!("{} File modified: {display}", " WATCH ".on_purple());
    });
    PROGRESS_BAR.finish_and_clear();
}

/// Run a script from package.json.
///
/// Without --watch this is one run. With --watch, the script runs in a supervised process group
/// and restarts cleanly whenever a watched file changes.
pub fn cmd_run(
    arg: &crate::package::Options,
    name: &CompactString,
    watch_paths: &[PathBuf],
    watch_enabled: bool,
) -> Result<()> {
    let package = read_package()?;
    let script = package
        .scripts
        .get(name)
        .wrap_err(format!("Script `{name}` is not defined"))?
        .as_str()
        .wrap_err(format!("Script `{name}` is not a string"))?
        .to_string();

    install(arg)?;
    let cwd = std::env::current_dir()?;
    let path_env = new_path()?;

    if !watch_enabled {
        let mut new_env = HashMap::new();
        new_env.insert(OsString::from("PATH"), path_env);
        let exit_code = shell(&script, cwd, new_env)?;
        if exit_code != 0 {
            exit(exit_code);
        }
        return Ok(());
    }

    let effective_paths: Vec<PathBuf> = if watch_paths.is_empty() {
        vec![cwd.clone()]
    } else {
        watch_paths.to_vec()
    };

    supervise_loop(&effective_paths, || {
        #[cfg(unix)]
        let mut cmd = {
            let mut c = Command::new("sh");
            c.arg("-c").arg(&script);
            c
        };
        #[cfg(windows)]
        let mut cmd = {
            let mut c = Command::new("cmd");
            c.arg("/C").arg(&script);
            c
        };
        cmd.current_dir(&cwd).env("PATH", &path_env);
        configure_process_group(&mut cmd);
        Ok(cmd.spawn()?)
    })
}

/// Run a direct JS/TS entry file in `--watch` mode, restarting it cleanly on file changes.
pub fn cmd_run_file_watch(
    file: &Path,
    preloads: &[PathBuf],
    args: &[OsString],
    watch_paths: &[PathBuf],
) -> Result<()> {
    let exe = std::env::current_exe()?;
    let effective_paths: Vec<PathBuf> = if watch_paths.is_empty() {
        let default_dir = file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        vec![default_dir]
    } else {
        watch_paths.to_vec()
    };

    supervise_loop(&effective_paths, || {
        let mut cmd = Command::new(&exe);
        for preload in preloads {
            cmd.arg("--preload").arg(preload);
        }
        cmd.arg("run").arg(file);
        cmd.args(args);
        configure_process_group(&mut cmd);
        Ok(cmd.spawn()?)
    })
}
