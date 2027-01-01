//! Worker: a module run in a realm of its own, on a thread of its own (see docs/worker.md).
//!
//! Every realm is single-threaded, and a server already runs one per thread, so a worker is the
//! same thing started from JS: a thread, a `Host`, a realm built by `entry::realm`, the module
//! evaluated, and the loop run until nothing keeps it alive. Messages cross as text (js/worker.js
//! writes and reads it) through two [`Mailbox`]es, one each way, which deliver on the receiving
//! realm's own loop:
//!
//! - the parent's Worker posts to the worker's inbox, which the worker's loop delivers to
//!   `onmessage`, and which keeps the worker alive until it is closed (`close()` in the worker,
//!   `terminate()` in the parent);
//! - the worker posts to its parent's mailbox, which keeps the parent alive while the worker runs
//!   (until `unref()`), and which hands the parent the worker's messages, its uncaught errors and
//!   its end.
//!
//! A post never waits for the other side, so a worker can post from inside a blocking FFI call (a
//! callback C makes while the call runs) and its parent receives it while the call is still running.
//!
//! `URL.createObjectURL` keeps a blob's bytes in a table for the whole process, because the thread
//! that starts a worker from the URL is not the one that made it.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use tachyon::engine::api::core::{
    CallableRef, Context, FromJs, JsString, RuntimeError, Scope, Value,
};

use crate::driver::Driver;
use crate::host::{CancelHandle, Host, Letter, Level, Mailbox, Pending};

const PRELUDE: &str = include_str!("../../js/worker.js");

/// A blob's type and bytes.
type Blob = (String, Vec<u8>);

/// The blobs `URL.createObjectURL` named, by URL.
static BLOBS: LazyLock<Mutex<HashMap<String, Blob>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_BLOB: AtomicU64 = AtomicU64::new(1);

fn blobs() -> std::sync::MutexGuard<'static, HashMap<String, Blob>> {
    BLOBS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Thread ids, as `node:worker_threads` numbers them: the main thread is 0, and every worker the
/// process starts, from any realm, gets the next one.
static NEXT_THREAD: AtomicU32 = AtomicU32::new(1);

/// What a worker's thread knows about itself before its realm is built, so the realm's
/// `node:worker_threads` can answer `isMainThread`, `threadId` and `workerData` from the start.
#[derive(Clone)]
pub(crate) struct Init {
    pub thread_id: u32,
    /// `workerData`, encoded as a message is (js/worker.js); empty when none was given.
    pub data: String,
    /// Started by `node:worker_threads`: the worker lives while its `parentPort` is listened to,
    /// not while it can still be sent something.
    pub node: bool,
}

thread_local! {
    static INIT: RefCell<Option<Init>> = const { RefCell::new(None) };
}

/// This thread's worker, when it is one.
pub(crate) fn this_thread() -> Option<Init> {
    INIT.with(|init| init.borrow().clone())
}

/// What a worker tells its parent.
enum ToParent {
    Message(String),
    Error(String),
    /// Its thread is done: 0, or 1 when its module failed or threw.
    Exit(i32),
}

/// What a parent tells its worker: a message, as text.
struct ToWorker(String);

/// The parent's side of one worker.
struct Running {
    inbox: Mailbox,
    listener: u64,
    /// The worker realm's interrupt, once its thread has built it: terminate stops running JS.
    cancel: Arc<Mutex<Option<CancelHandle>>>,
    terminated: Arc<AtomicBool>,
}

#[derive(Default)]
struct Workers {
    running: HashMap<u32, Running>,
}

fn text(value: Value) -> String {
    match value {
        Value::String(text) => text.to_utf8_lossy(),
        _ => String::new(),
    }
}

fn js_text(text: &str) -> Value {
    match JsString::try_from_utf8(text) {
        Ok(text) => Value::String(text),
        Err(_) => Value::Undefined,
    }
}

/// The module a worker runs: its name in the worker's module table, and its source.
fn source_of(href: &str) -> Result<(String, String), String> {
    if href.starts_with("blob:") {
        let found = blobs().get(href).cloned();
        let Some((kind, bytes)) = found else {
            return Err(format!(
                "Worker: {href} is not a blob URL this process made, or it was revoked"
            ));
        };
        let source =
            String::from_utf8(bytes).map_err(|_| format!("Worker: {href} is not UTF-8 text"))?;
        // The type is what says how to read it: a TypeScript blob is compiled as TypeScript.
        let name = if kind.contains("typescript") {
            format!("{href}.ts")
        } else {
            href.to_owned()
        };
        return Ok((name, source));
    }
    let path = match crate::paths::path_of_file_url(href) {
        Some(path) => std::path::PathBuf::from(path.into_owned()),
        None if href.contains("://") || href.starts_with("data:") => {
            return Err(format!(
                "Worker: {href}: only blob: URLs, file: URLs and paths can be started"
            ));
        }
        None => std::path::PathBuf::from(href),
    };
    let path =
        crate::paths::canonicalize(&path).map_err(|error| format!("Worker: {href}: {error}"))?;
    let source = crate::vfs::fs_read_to_string(&path)
        .map_err(|error| format!("Worker: {}: {error}", path.display()))?;
    Ok((crate::entry::specifier(&path)?, source))
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let context = driver.context();

    context
        .define_function(&global, "__blob_register", 2, |scope: &mut Scope<'_>| {
            let value = scope.arg(0);
            let bytes = super::bytes::take(scope, &value)?;
            let kind = text(scope.arg(1));
            let url = format!("blob:xmas/{}", NEXT_BLOB.fetch_add(1, Ordering::Relaxed));
            blobs().insert(url.clone(), (kind, bytes));
            Ok::<Value, RuntimeError>(js_text(&url))
        })
        .map_err(|error| format!("__blob_register: {error}"))?;

    context
        .define_function(&global, "__blob_revoke", 1, |scope: &mut Scope<'_>| {
            blobs().remove(&text(scope.arg(0)));
            Ok::<Value, RuntimeError>(Value::Undefined)
        })
        .map_err(|error| format!("__blob_revoke: {error}"))?;

    let workers: Rc<RefCell<Workers>> = Rc::default();
    let pending = driver.host.pending.clone();
    let console = driver.host.console.clone();

    {
        let workers = workers.clone();
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_start",
                5,
                move |scope: &mut Scope<'_>| {
                    let href = text(scope.arg(0));
                    let name = text(scope.arg(1));
                    let data = text(scope.arg(3));
                    let node = matches!(scope.arg(4), Value::Bool(true));
                    let receive = scope.arg(2);
                    let receive: CallableRef = FromJs::from_js(scope, receive).map_err(|_| {
                        super::throw(scope, "Worker: the receiver is not a function")
                    })?;
                    let (module, source) = match source_of(&href) {
                        Ok(found) => found,
                        Err(message) => return Err(super::throw(scope, &message)),
                    };
                    // The id is the thread id: unique in the process, so a worker can say which it is.
                    let id = NEXT_THREAD.fetch_add(1, Ordering::Relaxed);
                    let inbox = Mailbox::new();
                    let outbox = Mailbox::new();
                    let cancel = Arc::new(Mutex::new(None));
                    let terminated = Arc::new(AtomicBool::new(false));
                    let listener = {
                        let workers = workers.clone();
                        let pending_inner = pending.clone();
                        let console = console.clone();
                        pending.attach(
                            &outbox,
                            true,
                            Box::new(move |context: &mut Context, letter: Letter| {
                                let Ok(letter) = letter.downcast::<ToParent>() else {
                                    return;
                                };
                                let (kind, payload) = match *letter {
                                    ToParent::Message(text) => ("message", js_text(&text)),
                                    ToParent::Error(text) => ("error", js_text(&text)),
                                    ToParent::Exit(code) => {
                                        // Its thread is done: it keeps nothing alive any more.
                                        if let Some(running) =
                                            workers.borrow_mut().running.remove(&id)
                                        {
                                            running.inbox.close();
                                            pending_inner.detach(running.listener);
                                        }
                                        ("exit", Value::Int(code))
                                    }
                                };
                                if let Err(error) = context.call(
                                    &receive,
                                    Value::Undefined,
                                    &[js_text(kind), payload],
                                ) {
                                    console.line(
                                        Level::Error,
                                        &format!("Worker event handler threw: {error}"),
                                    );
                                }
                            }),
                        )
                    };
                    workers.borrow_mut().running.insert(
                        id,
                        Running {
                            inbox: inbox.clone(),
                            listener,
                            cancel: cancel.clone(),
                            terminated: terminated.clone(),
                        },
                    );
                    let spawned = std::thread::Builder::new()
                        .name(format!("xmas-worker-{id}"))
                        .spawn(move || {
                            let init = Init {
                                thread_id: id,
                                data,
                                node,
                            };
                            run(
                                module, source, name, init, inbox, outbox, cancel, terminated,
                            )
                        });
                    if let Err(error) = spawned {
                        if let Some(running) = workers.borrow_mut().running.remove(&id) {
                            pending.detach(running.listener);
                        }
                        return Err(super::throw(
                            scope,
                            &format!("Worker: could not start a thread: {error}"),
                        ));
                    }
                    Ok(Value::Float(f64::from(id)))
                },
            )
            .map_err(|error| format!("__worker_start: {error}"))?;
    }

    {
        let workers = workers.clone();
        driver
            .context()
            .define_function(&global, "__worker_post", 2, move |scope: &mut Scope<'_>| {
                let id = match scope.arg(0) {
                    Value::Int(number) => number as u32,
                    Value::Float(number) => number as u32,
                    _ => 0,
                };
                let message = text(scope.arg(1));
                // A worker that has ended or was terminated drops what it is sent, as on the web.
                if let Some(running) = workers.borrow().running.get(&id) {
                    running.inbox.post(Box::new(ToWorker(message)));
                }
                Ok::<Value, RuntimeError>(Value::Undefined)
            })
            .map_err(|error| format!("__worker_post: {error}"))?;
    }

    {
        let workers = workers.clone();
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_terminate",
                1,
                move |scope: &mut Scope<'_>| {
                    let id = match scope.arg(0) {
                        Value::Int(number) => number as u32,
                        Value::Float(number) => number as u32,
                        _ => 0,
                    };
                    let removed = workers.borrow_mut().running.remove(&id);
                    if let Some(running) = removed {
                        running.terminated.store(true, Ordering::SeqCst);
                        running.inbox.close();
                        if let Some(cancel) = running
                            .cancel
                            .lock()
                            .unwrap_or_else(|p| p.into_inner())
                            .as_ref()
                        {
                            cancel.cancel();
                        }
                        pending.detach(running.listener);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__worker_terminate: {error}"))?;
    }

    {
        let workers = workers.clone();
        let pending = pending.clone();
        driver
            .context()
            .define_function(&global, "__worker_ref", 2, move |scope: &mut Scope<'_>| {
                let id = match scope.arg(0) {
                    Value::Int(number) => number as u32,
                    Value::Float(number) => number as u32,
                    _ => 0,
                };
                let keep = matches!(scope.arg(1), Value::Bool(true));
                if let Some(running) = workers.borrow().running.get(&id) {
                    pending.keep_alive(running.listener, keep);
                }
                Ok::<Value, RuntimeError>(Value::Undefined)
            })
            .map_err(|error| format!("__worker_ref: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("worker prelude: {error}"))?;
    Ok(())
}

/// A worker's thread: build the realm, run the module, run the loop, say how it ended.
#[allow(clippy::too_many_arguments)]
fn run(
    module: String,
    source: String,
    name: String,
    init: Init,
    inbox: Mailbox,
    outbox: Mailbox,
    cancel: Arc<Mutex<Option<CancelHandle>>>,
    terminated: Arc<AtomicBool>,
) {
    let node = init.node;
    INIT.with(|slot| *slot.borrow_mut() = Some(init));
    let outcome = (|| -> Result<(), String> {
        let mut driver = crate::entry::realm(Host::new(), "")?;
        *cancel.lock().unwrap_or_else(|p| p.into_inner()) = Some(driver.host.clock.cancel_handle());
        if terminated.load(Ordering::SeqCst) {
            return Ok(());
        }
        scope(&mut driver, &inbox, &outbox, node)?;
        driver.eval(&format!("__worker_scope({});", super::quote(&name)))?;
        crate::entry::evaluate_named(&mut driver, &module, &source)?;
        driver.run_until_idle_blocking()?;
        let rejected = driver.take_rejections();
        if rejected.is_empty() {
            Ok(())
        } else {
            Err(rejected.join("\n"))
        }
    })();
    let mut code = 0;
    if let Err(message) = outcome
        && !terminated.load(Ordering::SeqCst)
    {
        eprintln!("worker: {message}");
        outbox.post(Box::new(ToParent::Error(message)));
        code = 1;
    }
    outbox.post(Box::new(ToParent::Exit(code)));
}

/// The host side of a worker's global scope.
fn scope(driver: &mut Driver, inbox: &Mailbox, outbox: &Mailbox, node: bool) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let pending: Pending = driver.host.pending.clone();
    let console = driver.host.console.clone();
    // The inbox's listener. A web worker is kept alive by it until close(); a node:worker_threads
    // one only while its parentPort has a 'message' listener (__worker_self_ref).
    let listener: Rc<Cell<Option<u64>>> = Rc::default();
    let wanted = Rc::new(Cell::new(!node));

    {
        let pending = pending.clone();
        let listener = listener.clone();
        let wanted = wanted.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_self_ref",
                1,
                move |scope: &mut Scope<'_>| {
                    let keep = matches!(scope.arg(0), Value::Bool(true));
                    wanted.set(keep);
                    if let Some(id) = listener.get() {
                        pending.keep_alive(id, keep);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__worker_self_ref: {error}"))?;
    }

    {
        let outbox = outbox.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_self_post",
                1,
                move |scope: &mut Scope<'_>| {
                    outbox.post(Box::new(ToParent::Message(text(scope.arg(0)))));
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__worker_self_post: {error}"))?;
    }
    {
        let outbox = outbox.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_self_error",
                1,
                move |scope: &mut Scope<'_>| {
                    outbox.post(Box::new(ToParent::Error(text(scope.arg(0)))));
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__worker_self_error: {error}"))?;
    }
    {
        let inbox = inbox.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_self_close",
                0,
                move |_: &mut Scope<'_>| {
                    inbox.close();
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__worker_self_close: {error}"))?;
    }
    {
        let inbox = inbox.clone();
        driver
            .context()
            .define_function(
                &global,
                "__worker_self_listen",
                1,
                move |scope: &mut Scope<'_>| {
                    let receive = scope.arg(0);
                    let receive: CallableRef = FromJs::from_js(scope, receive).map_err(|_| {
                        super::throw(scope, "the worker's receiver is not a function")
                    })?;
                    let console = console.clone();
                    let id = pending.attach(
                        &inbox,
                        wanted.get(),
                        Box::new(move |context: &mut Context, letter: Letter| {
                            let Ok(letter) = letter.downcast::<ToWorker>() else {
                                return;
                            };
                            if let Err(error) =
                                context.call(&receive, Value::Undefined, &[js_text(&letter.0)])
                            {
                                console.line(
                                    Level::Error,
                                    &format!("worker message handler threw: {error}"),
                                );
                            }
                        }),
                    );
                    listener.set(Some(id));
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__worker_self_listen: {error}"))?;
    }
    Ok(())
}
