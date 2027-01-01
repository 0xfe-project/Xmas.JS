//! `xmas:pty`: pseudo-terminal bridge (`src/host/pty.rs`, `js/pty.js`).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use tachyon::engine::api::core::{RuntimeError, Scope, Value};

use crate::driver::Driver;
use crate::host::exec::environment;
use crate::host::pending::{self, Payload};
use crate::host::pty::Pty;
use crate::modules::{bytes, throw};

const PRELUDE: &str = include_str!("../../js/pty.js");
const EOF: &str = "eof";

#[derive(Default)]
struct State {
    ptys: RefCell<BTreeMap<u64, Pty>>,
}

fn parse_signal(signal: Option<&str>) -> Result<Option<i32>, String> {
    let Some(name) = signal else {
        return Ok(None);
    };
    #[cfg(all(unix, feature = "libc"))]
    {
        let num = match name {
            "SIGHUP" => libc::SIGHUP,
            "SIGINT" => libc::SIGINT,
            "SIGQUIT" => libc::SIGQUIT,
            "SIGKILL" => libc::SIGKILL,
            "SIGTERM" => libc::SIGTERM,
            "SIGSTOP" => libc::SIGSTOP,
            "SIGCONT" => libc::SIGCONT,
            "SIGUSR1" => libc::SIGUSR1,
            "SIGUSR2" => libc::SIGUSR2,
            "SIGWINCH" => libc::SIGWINCH,
            _ => return Err(format!("unknown signal: {name}")),
        };
        Ok(Some(num))
    }
    #[cfg(not(all(unix, feature = "libc")))]
    {
        let _ = name;
        Ok(None)
    }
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
        let env_current = driver.host.env.clone();
        driver
            .context()
            .define_function(
                &global,
                "__pty_spawn",
                7,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      file: String,
                      args_json: String,
                      cwd: String,
                      env_json: String,
                      cols: f64,
                      rows: f64|
                      -> Result<Value, RuntimeError> {
                    let args: Vec<String> = serde_json::from_str(&args_json)
                        .map_err(|e| throw(scope, &format!("pty args: {e}")))?;
                    let env = environment(&env_json, &env_current).map_err(|e| throw(scope, &e))?;
                    let cwd = if cwd.is_empty() {
                        None
                    } else {
                        Some(cwd.as_str())
                    };
                    let cols = cols.clamp(1.0, u16::MAX as f64) as u16;
                    let rows = rows.clamp(1.0, u16::MAX as f64) as u16;
                    let pty = Pty::spawn(&file, &args, cwd, &env, cols, rows)
                        .map_err(|e| throw(scope, &e))?;
                    let pid = pty.pid;
                    state.ptys.borrow_mut().insert(id as u64, pty);
                    Ok(Value::Float(pid as f64))
                },
            )
            .map_err(|error| format!("__pty_spawn: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__pty_read",
                1,
                move |scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    let rx = state
                        .ptys
                        .borrow()
                        .get(&(id as u64))
                        .map(|p| p.output.clone())
                        .ok_or_else(|| throw(scope, "no such pty"))?;
                    pending::start(scope, &pending, async move {
                        match rx.recv().await {
                            Ok(chunk) => Ok(Payload::Bytes(chunk)),
                            Err(_) => Ok(Payload::Text(EOF.to_string())),
                        }
                    })
                },
            )
            .map_err(|error| format!("__pty_read: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__pty_wait",
                1,
                move |scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    let rx = state
                        .ptys
                        .borrow()
                        .get(&(id as u64))
                        .map(|p| p.exited.clone())
                        .ok_or_else(|| throw(scope, "no such pty"))?;
                    pending::start(scope, &pending, async move {
                        match rx.recv().await {
                            Ok(exit) => {
                                let code = exit
                                    .code
                                    .map_or_else(|| "null".to_string(), |c| c.to_string());
                                let signal = exit
                                    .signal
                                    .map_or_else(|| "null".to_string(), |s| s.to_string());
                                Ok(Payload::Text(format!(
                                    "{{\"code\":{code},\"signal\":{signal}}}"
                                )))
                            }
                            Err(_) => Err("the pty is gone".to_string()),
                        }
                    })
                },
            )
            .map_err(|error| format!("__pty_wait: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__pty_write",
                2,
                move |scope: &mut Scope<'_>, id: f64, data: Value| -> Result<Value, RuntimeError> {
                    let raw = bytes::take(scope, &data)?;
                    if let Some(pty) = state.ptys.borrow().get(&(id as u64)) {
                        pty.write(&raw).map_err(|e| throw(scope, &e))?;
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__pty_write: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__pty_resize",
                3,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      cols: f64,
                      rows: f64|
                      -> Result<Value, RuntimeError> {
                    let cols = cols.clamp(1.0, u16::MAX as f64) as u16;
                    let rows = rows.clamp(1.0, u16::MAX as f64) as u16;
                    if let Some(pty) = state.ptys.borrow().get(&(id as u64)) {
                        pty.resize(cols, rows).map_err(|e| throw(scope, &e))?;
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__pty_resize: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__pty_kill",
                2,
                move |scope: &mut Scope<'_>,
                      id: f64,
                      signal: Value|
                      -> Result<Value, RuntimeError> {
                    let sig = match signal {
                        Value::Undefined | Value::Null => None,
                        Value::Int(n) => Some(n),
                        Value::Float(n) => Some(n as i32),
                        Value::String(s) => {
                            parse_signal(Some(&s.to_utf8_lossy())).map_err(|e| throw(scope, &e))?
                        }
                        _ => return Err(throw(scope, "signal must be a string or number")),
                    };
                    if let Some(pty) = state.ptys.borrow().get(&(id as u64)) {
                        pty.kill(sig).map_err(|e| throw(scope, &e))?;
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__pty_kill: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__pty_close",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    if let Some(pty) = state.ptys.borrow().get(&(id as u64)) {
                        pty.close();
                    }
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__pty_close: {error}"))?;
    }

    {
        let state = Rc::clone(&state);
        driver
            .context()
            .define_function(
                &global,
                "__pty_free",
                1,
                move |_scope: &mut Scope<'_>, id: f64| -> Result<Value, RuntimeError> {
                    state.ptys.borrow_mut().remove(&(id as u64));
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__pty_free: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("pty prelude: {error}"))?;
    let module = driver
        .context()
        .eval("__pty_module")
        .map_err(|error| format!("__pty_module: {error}"))?;
    let exports = super::collect(driver, &module, &["spawn", "default"])?;
    super::define_name(driver, "xmas:pty", exports)
}
