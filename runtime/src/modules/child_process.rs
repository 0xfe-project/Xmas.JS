//! node:child_process: spawn, exec, execFile, and the blocking versions of each.
//!
//! The process itself is `host/exec.rs`, the same file `$` runs on; what differs is the shape the
//! caller sees. Node hands back a ChildProcess with a Readable and a Writable on it and events,
//! so `js/child_process.js` builds those out of the same read/write/wait promises and this file
//! is the bridge.
//!
//! One deliberate gap, in docs/child-process.md: `stdio` is not configurable, because a child's third stream would have to be
//! a socket this host passes through by hand.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use tachyon::engine::api::core::{RuntimeError, Scope, Value};

use crate::driver::Driver;
use crate::host::exec::{self, Recipe, Running, Stdin, StdioConfig, StreamMode};
use crate::host::pending::{self, Payload};
use crate::modules::buffer::base64_encode;
use crate::modules::{bytes, throw};

const PRELUDE: &str = include_str!("../../js/child_process.js");

/// What a read resolves with when the pipe has closed.
const EOF: &str = "eof";

/// A signal as the name Node takes ('SIGTERM', 'TERM'), a number, or nothing (which means SIGTERM).
#[cfg(all(unix, feature = "libc"))]
fn signal_number(text: &str) -> Option<i32> {
    if text.is_empty() {
        return Some(libc::SIGTERM);
    }
    if let Ok(number) = text.parse::<i32>() {
        return Some(number);
    }
    let upper = text.to_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    Some(match name {
        "HUP" => libc::SIGHUP,
        "INT" => libc::SIGINT,
        "QUIT" => libc::SIGQUIT,
        "ILL" => libc::SIGILL,
        "TRAP" => libc::SIGTRAP,
        "ABRT" => libc::SIGABRT,
        "BUS" => libc::SIGBUS,
        "FPE" => libc::SIGFPE,
        "KILL" => libc::SIGKILL,
        "USR1" => libc::SIGUSR1,
        "SEGV" => libc::SIGSEGV,
        "USR2" => libc::SIGUSR2,
        "PIPE" => libc::SIGPIPE,
        "ALRM" => libc::SIGALRM,
        "TERM" => libc::SIGTERM,
        "CHLD" => libc::SIGCHLD,
        "CONT" => libc::SIGCONT,
        "STOP" => libc::SIGSTOP,
        "TSTP" => libc::SIGTSTP,
        "TTIN" => libc::SIGTTIN,
        "TTOU" => libc::SIGTTOU,
        _ => return None,
    })
}

/// Windows has no signals, but Node still takes the names it lists in `os.constants.signals` there
/// (each of them ends the child) and refuses any other.
#[cfg(not(all(unix, feature = "libc")))]
fn signal_number(text: &str) -> Option<i32> {
    if text.is_empty() {
        return Some(15);
    }
    if let Ok(number) = text.parse::<i32>() {
        return Some(number);
    }
    let upper = text.to_uppercase();
    let name = upper.strip_prefix("SIG").unwrap_or(&upper);
    Some(match name {
        "HUP" => 1,
        "INT" => 2,
        "ILL" => 4,
        "FPE" => 8,
        "KILL" => 9,
        "SEGV" => 11,
        "TERM" => 15,
        "ABRT" => 22,
        _ => return None,
    })
}

struct ChildEntry {
    running: Running,
    unrefed: bool,
    jobs: Vec<u64>,
}

#[derive(Default)]
struct State {
    children: RefCell<BTreeMap<u64, ChildEntry>>,
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let pending = driver.host.pending.clone();
    let state = Rc::new(State::default());

    {
        let state = Rc::clone(&state);
        let current = driver.host.env.clone();
        driver
            .context()
            .define_function(
                &global,
                "__cp_spawn",
                7,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      program: String,
                      arguments: String,
                      cwd: String,
                      env: String,
                      flags: u32,
                      stdio: String|
                      -> Result<Value, RuntimeError> {
                    let arguments = match parse_arguments(&arguments) {
                        Ok(arguments) => arguments,
                        Err(message) => return Err(throw(scope, &message)),
                    };
                    let env = match exec::environment(&env, &current) {
                        Ok(env) => env,
                        Err(message) => return Err(throw(scope, &message)),
                    };
                    let through_shell = (flags & 1) != 0;
                    let options = exec::SpawnOptions {
                        detached: (flags & 2) != 0,
                        windows_hide: (flags & 4) != 0,
                        windows_verbatim_arguments: (flags & 8) != 0,
                    };
                    let cwd = if cwd.is_empty() {
                        None
                    } else {
                        Some(cwd.as_str())
                    };
                    let recipe = if through_shell {
                        Recipe::Shell(&program)
                    } else {
                        Recipe::Argv(&program, &arguments)
                    };
                    let stdio = parse_stdio(&stdio);
                    match exec::spawn_with_options(recipe, cwd, &env, stdio, options) {
                        Ok(running) => {
                            // The pid goes back as the call's answer: Node's `child.pid` is set by
                            // the time spawn() returns, and callers use it on the next line.
                            let pid = running.pid;
                            state.children.borrow_mut().insert(
                                id as u64,
                                ChildEntry {
                                    running,
                                    unrefed: false,
                                    jobs: Vec::new(),
                                },
                            );
                            Ok(Value::Float(f64::from(pid)))
                        }
                        Err(message) => Err(throw(scope, &message)),
                    }
                },
            )
            .map_err(|error| format!("__cp_spawn: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__cp_read",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      which: String|
                      -> Result<Value, RuntimeError> {
                    let entry = state.children.borrow().get(&(id as u64)).map(|entry| {
                        let stream = if which == "stderr" {
                            entry.running.stderr.clone()
                        } else {
                            entry.running.stdout.clone()
                        };
                        (stream, !entry.unrefed)
                    });
                    let (reading, keep_alive) = match entry {
                        Some(pair) => pair,
                        None => return Err(throw(scope, "no such child")),
                    };
                    let (job_id, promise) =
                        pending::start_handle(scope, &pending, keep_alive, async move {
                            match reading.recv().await {
                                Ok(bytes) => Ok(Payload::Bytes(bytes)),
                                Err(_) => Ok(Payload::Text(EOF.to_string())),
                            }
                        })?;
                    if let Some(entry) = state.children.borrow_mut().get_mut(&(id as u64)) {
                        entry.jobs.push(job_id);
                    }
                    Ok(promise)
                },
            )
            .map_err(|error| format!("__cp_read: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__cp_write",
                2,
                move |scope: &mut Scope<'_>, id: f64, data: Value| -> Result<Value, RuntimeError> {
                    let data = bytes::take(scope, &data)?;
                    let writing = state
                        .children
                        .borrow()
                        .get(&(id as u64))
                        .and_then(|entry| entry.running.stdin.clone());
                    let writing = match writing {
                        Some(writing) => writing,
                        None => return Err(throw(scope, "the child's input is closed")),
                    };
                    pending::start(scope, &pending, async move {
                        match writing.send(data).await {
                            Ok(()) => Ok(Payload::Text("ok".to_string())),
                            Err(_) => Err("the child is gone".to_string()),
                        }
                    })
                },
            )
            .map_err(|error| format!("__cp_write: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__cp_end",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    if let Some(entry) = state.children.borrow_mut().get_mut(&(id as u64)) {
                        // Dropping the sender is how the pipe is closed.
                        entry.running.stdin = None;
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__cp_end: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__cp_wait",
                1,
                move |scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    let entry = state
                        .children
                        .borrow()
                        .get(&(id as u64))
                        .map(|entry| (entry.running.status.clone(), !entry.unrefed));
                    let (status, keep_alive) = match entry {
                        Some(pair) => pair,
                        None => return Err(throw(scope, "no such child")),
                    };
                    let (job_id, promise) =
                        pending::start_handle(scope, &pending, keep_alive, async move {
                            match status.recv().await {
                                Ok(text) => Ok(Payload::Text(text)),
                                Err(_) => Err("the child is gone".to_string()),
                            }
                        })?;
                    if let Some(entry) = state.children.borrow_mut().get_mut(&(id as u64)) {
                        entry.jobs.push(job_id);
                    }
                    Ok(promise)
                },
            )
            .map_err(|error| format!("__cp_wait: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__cp_kill",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      signal: String|
                      -> Result<Value, RuntimeError> {
                    let number = match signal_number(&signal) {
                        Some(number) => number,
                        None => {
                            return Err(throw(scope, &format!("Unknown signal: {signal}")));
                        }
                    };
                    match state.children.borrow().get(&(id as u64)) {
                        Some(entry) => match entry.running.signal(number) {
                            Ok(sent) => Ok(Value::Bool(sent)),
                            Err(message) => Err(throw(scope, &message)),
                        },
                        None => Ok(Value::Bool(false)),
                    }
                },
            )
            .map_err(|error| format!("__cp_kill: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__cp_close",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    state.children.borrow_mut().remove(&(id as u64));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__cp_close: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__cp_unref",
                2,
                move |_scope: &mut Scope<'_>,
                      id: f64,
                      unrefed: bool|
                      -> Result<Value, RuntimeError> {
                    if let Some(entry) = state.children.borrow_mut().get_mut(&(id as u64)) {
                        entry.unrefed = unrefed;
                        for &job_id in &entry.jobs {
                            pending.set_job_keep_alive(job_id, !unrefed);
                        }
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__cp_unref: {error}"))?;
    }

    {
        let current = driver.host.env.clone();
        driver
            .context()
            .define_function(
                &global,
                "__cp_capture",
                6,
                move |scope: &mut Scope<'_>,
                      program: String,
                      arguments: String,
                      cwd: String,
                      env: String,
                      flags: u32,
                      max_buffer: f64|
                      -> Result<Value, RuntimeError> {
                    let arguments = match parse_arguments(&arguments) {
                        Ok(arguments) => arguments,
                        Err(message) => return Err(throw(scope, &message)),
                    };
                    let env = match exec::environment(&env, &current) {
                        Ok(env) => env,
                        Err(message) => return Err(throw(scope, &message)),
                    };
                    let through_shell = (flags & 1) != 0;
                    let options = exec::SpawnOptions {
                        detached: false,
                        windows_hide: false,
                        windows_verbatim_arguments: (flags & 8) != 0,
                    };
                    let cwd = if cwd.is_empty() {
                        None
                    } else {
                        Some(cwd.as_str())
                    };
                    let recipe = if through_shell {
                        Recipe::Shell(&program)
                    } else {
                        Recipe::Argv(&program, &arguments)
                    };
                    // This is what "synchronous" means: the realm thread waits, and nothing else in
                    // this process does.
                    let captured =
                        match exec::capture_with_options(recipe, cwd, &env, None, options) {
                            Ok(captured) => captured,
                            Err(message) => return Err(throw(scope, &message)),
                        };
                    let limit = if max_buffer > 0.0 {
                        max_buffer as usize
                    } else {
                        usize::MAX
                    };
                    if captured.stdout.len() > limit || captured.stderr.len() > limit {
                        return Ok(Value::String(
                            tachyon::engine::api::core::JsString::try_from_utf8(
                                "{\"overflow\":true}",
                            )
                            .expect("constant"),
                        ));
                    }
                    let report = format!(
                        "{{\"pid\":{},\"stdout\":\"{}\",\"stderr\":\"{}\",\"status\":{}}}",
                        captured.pid,
                        base64_encode(&captured.stdout),
                        base64_encode(&captured.stderr),
                        captured.status
                    );
                    let value = match tachyon::engine::api::core::JsString::try_from_utf8(&report) {
                        Ok(value) => value,
                        Err(_) => return Err(throw(scope, "the output could not be read")),
                    };
                    Ok(Value::String(value))
                },
            )
            .map_err(|error| format!("__cp_capture: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("child_process prelude: {error}"))?;
    let module = driver
        .context()
        .eval("__child_process_module")
        .map_err(|error| format!("__child_process_module: {error}"))?;
    let exports = super::collect(
        driver,
        &module,
        &[
            "spawn",
            "exec",
            "execFile",
            "spawnSync",
            "execSync",
            "execFileSync",
            "ChildProcess",
            "default",
        ],
    )?;
    super::define_name(driver, "child_process", exports.clone())?;
    super::define_name(driver, "node:child_process", exports)
}

/// Parse JS `"in,out,err"` (or single `"pipe"`/`"inherit"`/`"ignore"`) into per-descriptor config.
fn parse_stdio(text: &str) -> StdioConfig {
    let mut parts = text.split(',');
    let first = parts.next().unwrap_or("pipe");
    let second = parts.next();
    let third = parts.next();
    let (in_s, out_s, err_s) = match (second, third) {
        (Some(o), Some(e)) => (first, o, e),
        _ => (first, first, first),
    };
    let stream_mode = |s: &str| match s {
        "inherit" => StreamMode::Inherit,
        "ignore" => StreamMode::Ignore,
        _ => StreamMode::Pipe,
    };
    StdioConfig {
        stdin: match in_s {
            "inherit" => Stdin::Inherit,
            "ignore" => Stdin::Null,
            _ => Stdin::Pipe,
        },
        stdout: stream_mode(out_s),
        stderr: stream_mode(err_s),
    }
}

/// The arguments array JS sends, as the strings the host will pass to the program.
fn parse_arguments(json: &str) -> Result<Vec<String>, String> {
    if json.is_empty() {
        return Ok(Vec::new());
    }
    let value: serde_json::Value =
        serde_json::from_str(json).map_err(|error| format!("arguments: {error}"))?;
    let items = match value.as_array() {
        Some(items) => items,
        None => return Err("arguments: expected an array".to_string()),
    };
    let mut arguments = Vec::with_capacity(items.len());
    for item in items {
        match item.as_str() {
            Some(item) => arguments.push(item.to_string()),
            None => arguments.push(item.to_string()),
        }
    }
    Ok(arguments)
}
