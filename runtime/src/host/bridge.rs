//! The realm's own async work, on the realm's thread.
//!
//! node:net, node:http and node:readline own connections: an accept loop, and one future per
//! connection. Those futures must run where the realm is, because the handler they call is a JS
//! function, and the realm is an Rc over a single-threaded engine: it cannot be moved, and it
//! cannot be entered from another thread.
//!
//! The problem is the engine handle. `driver.slice` holds the Context; a connection future does
//! not. So the rule is: a future never calls JS itself. It posts an Event and yields, and the loop
//! drains the queue with the engine in hand. Everything here is realm-thread-local: the executor,
//! the queue and the dispatcher are Rc's, so nothing on this path is Send and nothing crosses a
//! thread.
//!
//! The same executor also carries the socket I/O, so a request costs no thread hop: the slice that
//! runs the handler is the slice that was going to run anyway.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::rc::Rc;

use tachyon::engine::api::core::{CallableRef, Context, RuntimeError, Value};
use tokio::sync::Notify;
use tokio::task::LocalSet;

use crate::host::Pending;

/// How many times one slice may run the executor before it hands the thread back. A future that
/// keeps re-waking itself must not be able to hold the loop: the slice has a deadline for jobs, and
/// this is the same idea for sockets.
const TICKS: usize = 64;

/// Something a future needs the realm for. Plain data only: no engine values, no Rc's.
pub enum Event {
    /// One HTTP request: everything a handler reads off `req` before it answers.
    Request(Request),
    /// One request for a server xmas:server's serve() bound itself (outside `xmas serve`).
    Serve(Request),
}

/// A parsed request, on its way to the JS handler.
pub struct Request {
    /// Which server accepted it: a realm may listen on several ports.
    pub server: u64,
    /// The id the answer comes back under.
    pub request: u64,
    pub method: String,
    /// Path and query, as the client wrote them.
    pub url: String,
    /// Headers as a NUL-joined name/value list: how every other boundary here carries pairs.
    pub headers: String,
    pub body: Vec<u8>,
    /// The peer's address, or empty when the transport does not name one.
    pub peer: String,
    /// TLS SNI hostname from the handshake, if this connection arrived over HTTPS with one.
    pub servername: Option<String>,
}

impl Request {
    /// The arguments `__http_dispatch` (and `__serve_dispatch_on`) is called with, built where the engine can be reached.
    fn arguments(self, context: &mut Context) -> Result<Vec<Value>, RuntimeError> {
        use tachyon::engine::api::core::IntoJs;
        Ok(vec![
            (self.server as f64).into_js(context)?,
            (self.request as f64).into_js(context)?,
            self.method.into_js(context)?,
            self.url.into_js(context)?,
            self.headers.into_js(context)?,
            crate::modules::bytes::give(context, &self.body)?,
            self.peer.into_js(context)?,
            self.servername.unwrap_or_default().into_js(context)?,
        ])
    }
}

/// Handed out by clone: the loop holds one, and every future that needs to post or spawn holds
/// another. Same thread, same realm, so an Rc is the right shape.
#[derive(Clone)]
pub struct Bridge {
    inner: Rc<Inner>,
}

struct Inner {
    // Taken on Driver drop: a local task may itself hold a Bridge clone.
    executor: RefCell<Option<Rc<LocalSet>>>,
    ready: Rc<Notify>,
    /// What the futures are waiting for the realm to do.
    queue: RefCell<VecDeque<Event>>,
    /// The realm's request dispatcher, installed with node:http.
    http: RefCell<Option<CallableRef>>,
    /// The dispatcher for servers xmas:server's serve() bound on its own, installed with it.
    serve: RefCell<Option<CallableRef>>,
    /// How many futures are alive. The idle wait uses it: a realm with a listening server is not
    /// idle, even when no job is queued.
    live: Rc<Cell<usize>>,
}

impl Default for Bridge {
    fn default() -> Self {
        Self::new()
    }
}

impl Bridge {
    pub fn new() -> Self {
        Bridge {
            inner: Rc::new(Inner {
                executor: RefCell::new(Some(Rc::new(LocalSet::new()))),
                ready: Rc::new(Notify::new()),
                queue: RefCell::new(VecDeque::new()),
                http: RefCell::new(None),
                serve: RefCell::new(None),
                live: Rc::new(Cell::new(0)),
            }),
        }
    }

    /// Run a future on this realm's thread until it finishes. Counted, so the loop knows whether
    /// anything is still listening.
    pub fn spawn<F>(&self, future: F)
    where
        F: Future<Output = ()> + 'static,
    {
        struct Live(Rc<Cell<usize>>, Rc<Notify>);
        impl Drop for Live {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
                self.1.notify_one();
            }
        }
        let executor = self.inner.executor.borrow().clone();
        let Some(executor) = executor.as_ref() else {
            return;
        };
        let live = self.inner.live.clone();
        live.set(live.get() + 1);
        // Construct the guard before spawning so even a never-polled task releases its slot.
        let guard = Live(live, self.inner.ready.clone());
        executor.spawn_local(async move {
            let _guard = guard;
            future.await;
        });
    }

    pub(crate) fn shutdown(&self) {
        let executor = self.inner.executor.take();
        drop(executor);
        self.inner.queue.borrow_mut().clear();
        self.inner.http.take();
        self.inner.serve.take();
    }

    /// Hand something to the realm. Called from a future, on the realm's thread.
    pub fn post(&self, event: Event) {
        self.inner.queue.borrow_mut().push_back(event);
        self.inner.ready.notify_one();
    }

    pub fn set_http(&self, dispatch: CallableRef) {
        *self.inner.http.borrow_mut() = Some(dispatch);
    }

    pub fn set_serve(&self, dispatch: CallableRef) {
        *self.inner.serve.borrow_mut() = Some(dispatch);
    }

    /// True while any future spawned here is still running: a listening server, an open
    /// connection, a read waiting for bytes.
    pub fn has_work(&self) -> bool {
        self.inner.live.get() > 0
    }

    /// Run the futures, then let the realm answer whatever they posted. Returns how much happened,
    /// which is what the loop uses to tell "nothing to do" from "still busy".
    pub fn tick(&self, context: &mut Context) -> Result<usize, String> {
        let mut busy = 0usize;
        for _ in 0..TICKS {
            if self.has_work() {
                let _runtime = super::io_runtime().enter();
                let executor = self.inner.executor.borrow().clone();
                if let Some(executor) = executor.as_ref() {
                    // Poll one bounded Tokio batch. The idle wait installs a real waker
                    // and polls again before parking, so a stale noop cannot lose work.
                    let mut run = std::pin::pin!(executor.run_until(std::future::pending::<()>()));
                    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
                    let _ = run.as_mut().poll(&mut cx);
                }
            }
            let events: Vec<Event> = {
                let mut queue = self.inner.queue.borrow_mut();
                if queue.is_empty() {
                    break;
                }
                queue.drain(..).collect()
            };
            for event in events {
                self.dispatch(context, event)?;
                busy += 1;
            }
        }
        Ok(busy)
    }

    /// Wait for whichever comes first: a future of this realm becoming runnable, or host work
    /// landing. Used by the idle loop, which owns no engine while it waits.
    pub async fn wait(&self, pending: &Pending) {
        // A losing branch consumes neither a message nor a notification. Dropping
        // run_until does not drop the tasks owned by the realm's LocalSet.
        let executor = self.inner.executor.borrow().clone();
        if let Some(executor) = executor.as_ref() {
            executor
                .run_until(async {
                    tokio::select! {
                        _ = self.inner.ready.notified() => {},
                        _ = pending.wait() => {},
                    }
                })
                .await;
        }
    }

    fn dispatch(&self, context: &mut Context, event: Event) -> Result<(), String> {
        let (dispatch, request, which) = match event {
            Event::Request(request) => (self.inner.http.borrow().clone(), request, "http"),
            Event::Serve(request) => (self.inner.serve.borrow().clone(), request, "serve"),
        };
        let Some(dispatch) = dispatch else {
            // Nothing to hand it to: the module was torn down under a live connection.
            return Ok(());
        };
        let args = request
            .arguments(context)
            .map_err(|error| format!("request arguments: {error}"))?;
        context
            .call(&dispatch, Value::Undefined, &args)
            .map_err(|error| format!("the {which} dispatcher failed: {error}"))?;
        Ok(())
    }
}
