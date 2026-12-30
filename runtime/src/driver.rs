//! Event loop: the job queue and timers alternate, one slice is 200µs.
//!
//! The numbers come from docs/event-loop.md: the poll overhead for a 200µs slice is about 0.17%,
//! Check the clock once every 32 jobs; pushing it lower only costs more poll and saves no time.
//!
//! When idle, wait for timers with Tokio Sleep, so the reactor is also running and the host's IO futures don't starve.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use tachyon::engine::api::core::{
    Context, HeapLimits, ObjectRef, PromiseCapability, PromiseSnapshot, Runtime, RuntimeError,
    RuntimeOptions, Scope, Value,
};

use crate::host::server::State as ServerState;
use crate::host::{Host, Level, PromiseSlot, sleep};

pub const SLICE: Duration = Duration::from_micros(200);
const CLOCK_EVERY: u64 = 32;

/// The heap limit per realm when nothing asks for a different one.
///
/// The engine's own default is unlimited (usize::MAX). A memory bomb in one realm can drag down the
/// entire process, so there is a number here. It has to be big enough for real programs, not just
/// for scripts: eta's module graph holds several bundled dependencies, and 64MB ran out while it
/// was still being evaluated. Node's default is around 2GB on a 64-bit machine; this is smaller on
/// purpose, because the JS heap is only one of a process's costs, and it can be raised three ways:
///
///   xmas --max-old-space-size=2048 script.mjs   (Node's flag, in megabytes)
///   XMAS_MAX_HEAP_MB=2048 xmas script.mjs       (the same number, from the environment)
///   XMAS_MAX_HEAP_BYTES=n                       (bytes, for a caller that has them)
pub const DEFAULT_HEAP: usize = 512 * 1024 * 1024;

/// The heap cap this process was asked for: the flag, then the environment, then the default.
///
/// The flag is read out of argv rather than parsed by clap because it is a runtime number, not a
/// subcommand: an entry of the form 'xmas script.mjs --max-old-space-size=2048' keeps the flag and
/// the script's own arguments separate without either parser having to know about the other.
pub fn heap_from_env() -> usize {
    let mut args = std::env::args();
    while let Some(arg) = args.next() {
        if let Some(value) = arg.strip_prefix("--max-old-space-size=") {
            if let Some(bytes) = megabytes(value) {
                return bytes;
            }
        } else if arg == "--max-old-space-size"
            && let Some(bytes) = args.next().as_deref().and_then(megabytes)
        {
            return bytes;
        }
    }
    if let Ok(text) = std::env::var("XMAS_MAX_HEAP_BYTES")
        && let Some(bytes) = text.trim().parse::<usize>().ok().filter(|bytes| *bytes > 0)
    {
        return bytes;
    }
    if let Ok(text) = std::env::var("XMAS_MAX_HEAP_MB")
        && let Some(bytes) = megabytes(text.trim())
    {
        return bytes;
    }
    DEFAULT_HEAP
}

/// A megabyte count as bytes, refusing zero and nonsense rather than capping a realm at nothing.
fn megabytes(text: &str) -> Option<usize> {
    let megabytes = text.parse::<f64>().ok().filter(|value| *value > 0.0)?;
    let bytes = megabytes * 1024.0 * 1024.0;
    if bytes.is_finite() && bytes < usize::MAX as f64 {
        Some(bytes as usize)
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Slice {
    pub jobs: u64,
    pub timers: usize,
    /// Host async work (fs, etc.) settled during this slice.
    pub settled: usize,
    /// The realm's own async work (sockets, accept loops) that ran or was answered in this slice.
    pub woken: usize,
}

pub struct Driver {
    pub host: Host,
    /// The realm side of the HTTP server: where a request waits for its answer. Empty until the
    /// server module installs itself.
    pub server: Rc<ServerState>,
    pub notice_us: f64,
    /// The heap cap this realm was built with, so process.memoryUsage can report it.
    pub heap_cap: usize,
    /// Heap bytes as of the last loop turn. The engine refuses to be re-entered
    /// from a host callback, so process.memoryUsage reads this instead of asking
    /// mid-call; it is stale by at most one turn of the loop.
    heap_used: Rc<Cell<usize>>,
    runtime: Runtime,
    context: Context,
}

impl Drop for Driver {
    fn drop(&mut self) {
        self.host.bridge.shutdown();
        self.host.timers.shutdown();
    }
}

impl Driver {
    pub fn new(host: Host) -> Result<Self, String> {
        Self::with_heap(host, heap_from_env())
    }

    pub fn with_heap(host: Host, max_bytes: usize) -> Result<Self, String> {
        let options = RuntimeOptions {
            heap: HeapLimits { max_bytes },
            ..RuntimeOptions::default()
        };
        let runtime = Runtime::with_host(host.engine(), options);
        // Unhandled rejections are tracked from the start: a module's evaluation is a promise, so a
        // throw at the top level of an entry arrives as one, and without tracking it vanishes.
        runtime
            .set_track_rejections(true)
            .map_err(|error| format!("track rejections: {error}"))?;
        let context = runtime.context();
        let mut driver = Driver {
            host,
            server: Rc::new(ServerState::default()),
            notice_us: 0.0,
            heap_cap: max_bytes,
            heap_used: Rc::new(Cell::new(0)),
            runtime,
            context,
        };
        driver.install_globals()?;
        driver.refresh_heap();
        Ok(driver)
    }

    fn install_globals(&mut self) -> Result<(), String> {
        let global = self
            .context
            .global_object()
            .map_err(|error| format!("global: {error}"))?;

        let timers = self.host.timers.clone();
        self.context
            .define_function(
                &global,
                "__sleep",
                1,
                move |scope: &mut Scope<'_>, ms: f64| sleep(&timers, scope, ms),
            )
            .map_err(|error| format!("sleep: {error}"))?;

        let clock = self.host.clock.clone();
        self.context
            .define_function(&global, "__now_us", 0, move |_: &mut Scope<'_>| {
                Ok::<Value, RuntimeError>(Value::Float(clock.elapsed_us()))
            })
            .map_err(|error| format!("now: {error}"))?;

        let console = self.host.console.clone();
        self.context
            .define_function(
                &global,
                "__log",
                1,
                move |_: &mut Scope<'_>, text: String| {
                    console.line(Level::Log, &text);
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("log: {error}"))?;

        Ok(())
    }

    /// Attach a setTimeout-style promise to a host timer; both tests and modules/timers use it.
    pub fn sleep_ms(&mut self, scope: &mut Scope<'_>, ms: f64) -> Result<Value, RuntimeError> {
        sleep(&self.host.timers, scope, ms)
    }

    pub fn promise_timer(&self, after: Duration, capability: PromiseCapability) {
        self.host
            .timers
            .promise_after(after, PromiseSlot::new(capability));
    }

    pub fn context(&mut self) -> &mut Context {
        &mut self.context
    }

    pub fn context_ref(&self) -> &Context {
        &self.context
    }

    pub fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    /// The promise's state and result; if it isn't a promise, it's None.
    pub fn promise(&self, promise: &ObjectRef) -> Result<Option<PromiseSnapshot>, String> {
        self.runtime
            .promise_snapshot(promise)
            .map_err(|error| format!("{error}"))
    }

    /// Wait for one thing: the next timer to fire, or wait at most 1ms and check the reactor again.
    /// 1ms is the polling granularity in tests; production services wait directly on their own accept/IO futures,
    /// and don't go through this function.
    pub async fn wait_ready(&mut self) -> Result<(), String> {
        let ceiling = Duration::from_millis(1);
        let wait = match self.host.timers.next_deadline() {
            Some(when) => when.saturating_duration_since(Instant::now()).min(ceiling),
            None => ceiling,
        };
        let delay = {
            let _runtime = crate::host::io_runtime().enter();
            tokio::time::sleep(wait)
        };
        delay.await;
        Ok(())
    }

    pub fn eval(&mut self, source: &str) -> Result<Value, String> {
        match self.context.eval(source) {
            Ok(value) => Ok(value),
            Err(error) => Err(self.render(error)),
        }
    }

    /// Translate engine errors into human-readable words: for a thrown exception, read its own message,
    /// otherwise it is always "JavaScript exception", and tests can't reveal anything.
    pub fn render(&mut self, error: RuntimeError) -> String {
        match error {
            RuntimeError::Exception(value) => self.render_exception(&value),
            other => format!("{other}"),
        }
    }

    fn render_exception(&mut self, value: &Value) -> String {
        self.render_exception_chain(value, 0)
    }

    fn render_exception_chain(&mut self, value: &Value, depth: usize) -> String {
        use tachyon::engine::api::core::{JsString, PropertyKey};
        let Value::Object(object) = value else {
            return match value {
                Value::String(text) => text.to_utf8_lossy(),
                Value::Int(int) => int.to_string(),
                Value::Float(float) => float.to_string(),
                Value::Bool(flag) => flag.to_string(),
                Value::Null => "null".to_string(),
                Value::Undefined => "undefined".to_string(),
                other => format!("{other:?}"),
            };
        };
        let read = |context: &mut Context, name: &str| -> Option<String> {
            let key = PropertyKey::from_js_string(JsString::try_from_utf8(name).ok()?);
            match context.get_property(object, &key).ok()? {
                Value::String(text) => Some(text.to_utf8_lossy()),
                _ => None,
            }
        };
        let name = read(&mut self.context, "name").unwrap_or_else(|| "Error".to_string());
        let message = read(&mut self.context, "message").unwrap_or_default();
        let head = if message.is_empty() {
            name
        } else {
            format!("{name}: {message}")
        };
        // The engine's stack carries the frames and not the message, so the message is what has to
        // come first; a stack that already says it is left alone.
        let mut rendered = match read(&mut self.context, "stack") {
            Some(stack) if stack.contains(&message) && !message.is_empty() => stack,
            Some(stack) if stack.is_empty() => head,
            Some(stack) => format!("{head}\n{stack}"),
            None => head,
        };
        if depth < 8
            && let Ok(cause_key) = JsString::try_from_utf8("cause")
        {
            let key = PropertyKey::from_js_string(cause_key);
            if let Ok(cause) = self.context.get_property(object, &key)
                && !matches!(cause, Value::Undefined)
            {
                let cause_text = self.render_exception_chain(&cause, depth + 1);
                rendered.push_str("\nCaused by: ");
                rendered.push_str(&cause_text);
            }
        }
        rendered
    }

    /// Take pending unhandled rejections and hand each to `process.emit('unhandledRejection', ...)`
    /// if a listener is registered. Returns `(unhandled, dispatched)` where `unhandled` contains
    /// rendered strings for rejections without a listener and `dispatched` is true if any listener ran.
    pub fn dispatch_rejections(&mut self) -> Result<(Vec<String>, bool), String> {
        let rejections = self
            .runtime
            .take_unhandled_rejections()
            .map_err(|error| format!("{error}"))?;
        if rejections.is_empty() {
            return Ok((Vec::new(), false));
        }
        let callable = self
            .context
            .eval("globalThis.__process_unhandled_rejection")
            .ok()
            .and_then(|value| match value {
                Value::Object(object) => self.context.as_callable(&object).ok().flatten(),
                _ => None,
            });
        let mut unhandled = Vec::new();
        let mut dispatched = false;
        for (promise, reason) in rejections {
            let handled = if let Some(callable) = &callable {
                match self.context.call(
                    callable,
                    Value::Undefined,
                    &[reason.clone(), Value::Object(promise)],
                ) {
                    Ok(Value::Bool(true)) => {
                        dispatched = true;
                        true
                    }
                    Ok(_) => false,
                    Err(error) => return Err(self.render(error)),
                }
            } else {
                false
            };
            if !handled {
                unhandled.push(self.render_exception(&reason));
            }
        }
        Ok((unhandled, dispatched))
    }

    /// The unhandled rejections recorded since the last call, rendered as messages.
    ///
    /// A rejection has no throw site to report, so what comes back is the reason alone.
    pub fn take_rejections(&mut self) -> Vec<String> {
        let reasons = match self.runtime.take_unhandled_rejections() {
            Ok(rejections) => rejections
                .into_iter()
                .map(|(_, reason)| reason)
                .collect::<Vec<_>>(),
            Err(error) => return vec![format!("{error}")],
        };
        reasons
            .into_iter()
            .map(|reason| self.render(RuntimeError::Exception(reason)))
            .collect()
    }

    /// A version without evaluation wrapping; tests need to check what is thrown themselves.
    pub fn eval_raw(&mut self, source: &str) -> Result<Value, RuntimeError> {
        self.context.eval(source)
    }

    pub fn eval_number(&mut self, source: &str) -> Result<f64, String> {
        match self.eval(source)? {
            Value::Float(value) => Ok(value),
            Value::Int(value) => Ok(value as f64),
            Value::Undefined => Ok(f64::NAN),
            other => Err(format!("expected number, got {other:?}")),
        }
    }

    /// Run within a deadline; remove the deadline once done.
    /// If this time is exceeded, the script is stopped by interrupt, and the realm remains usable.
    pub fn timed<T>(&mut self, within: Duration, body: impl FnOnce(&mut Self) -> T) -> T {
        self.host.clock.set_deadline_in(within);
        let outcome = body(self);
        self.host.clock.clear_deadline();
        outcome
    }

    /// Run one slice: jobs within the budget, plus timers that are due.
    /// Read the engine's heap report and keep it for process.memoryUsage. Only
    /// called while the realm is not entered: between turns of the loop.
    pub fn refresh_heap(&mut self) {
        if let Ok(report) = self.runtime.memory_report() {
            self.heap_used.set(report.reserved_bytes());
        }
    }

    /// A handle to the heap reading above, for the process module.
    pub fn heap_used(&self) -> Rc<Cell<usize>> {
        self.heap_used.clone()
    }

    pub fn slice(&mut self) -> Result<Slice, String> {
        self.refresh_heap();
        let started = Instant::now();
        let mut jobs = 0u64;
        while started.elapsed() < SLICE {
            // Reap already-expired wall-clock timeoutMs evaluations before entering the next job
            // so an expired awaiting realm never interrupts an unrelated pending job.
            if !self.host.clock.stop_requested() && self.host.realms.has_expired_deadline() {
                let timed_out = self.host.realms.take_timed_out();
                for (id, token, ms) in timed_out {
                    crate::modules::realm::abandon_timeout(self, id, token, ms);
                }
            }
            // A job that throws carries its own message, so it is rendered rather than printed: the
            // engine's own word for "a JavaScript exception" says nothing about what it was.
            let waiting = self.runtime.is_job_pending();
            let waiting = match waiting {
                Ok(waiting) => waiting,
                Err(error) => return Err(self.render(error)),
            };
            if !waiting {
                break;
            }
            let job_guard = self.host.realms.enter_job();
            let outcome = self.runtime.run_pending_job();
            let turn_expired = job_guard.turn_expired();
            drop(job_guard);
            let outcome = match outcome {
                Ok(outcome) => outcome,
                Err(error) => {
                    // Capture the interrupt stack before render() or abandon_timeout() re-enters
                    // the runtime and clears last_interrupt_stack.
                    let is_interrupted = matches!(error, RuntimeError::Interrupted);
                    let interrupt_stack = if is_interrupted {
                        self.runtime.take_interrupt_stack()
                    } else {
                        None
                    };
                    let message = self.render(error);
                    // A killed realm tears down the slice so embedders (and kill_stops_a_running_loop)
                    // observe the interruption; a per-evaluation timeoutMs/turnTimeoutMs rejects
                    // only that evaluation's promise and lets the event loop keep running cleanly.
                    if self.host.realms.has_killed_running() {
                        self.host.realms.end();
                        crate::modules::realm::abandon(self, "the realm was killed while this ran");
                        return Err(message);
                    }
                    if is_interrupted && !self.host.clock.stop_requested() {
                        let timed_out = self.host.realms.take_timed_out();
                        if !timed_out.is_empty() {
                            for (id, token, ms) in timed_out {
                                crate::modules::realm::abandon_timeout(self, id, token, ms);
                            }
                            continue;
                        }
                        if turn_expired
                            && let Some((id, token, ms)) = self
                                .host
                                .realms
                                .take_turn_timed_out(interrupt_stack.as_deref())
                        {
                            crate::modules::realm::abandon_timeout(self, id, token, ms);
                            continue;
                        }
                    }
                    if self.host.realms.interrupted() {
                        self.host.realms.end();
                        crate::modules::realm::abandon(self, "the realm was killed while this ran");
                    }
                    return Err(message);
                }
            };
            if !outcome.executed() {
                break;
            }
            jobs += 1;
            if jobs.is_multiple_of(CLOCK_EVERY) && started.elapsed() >= SLICE {
                break;
            }
        }

        let now = Instant::now();
        if let Some(when) = self.host.timers.next_deadline()
            && when <= now
        {
            let late = now.saturating_duration_since(when).as_micros() as f64;
            self.notice_us = self.notice_us.max(late);
        }
        // Results coming back from host async work must be settled on this thread (resolve needs &mut Js)
        let settled = self.host.pending.drain(&mut self.context)?;
        // Signals that arrived are emitted on process here, on the thread that owns the realm.
        let settled = settled + self.host.signals.deliver(&mut self.context)?;
        let timers = self.host.timers.fire_due(now, &mut self.context)?;
        // The realm's own sockets: run their futures, then let the realm answer what they posted.
        // Last, so a handler that answers immediately is already waiting when its connection next
        // wakes; the connection is a future like any other and does not need the engine.
        let woken = self.host.bridge.tick(&mut self.context)?;
        Ok(Slice {
            jobs,
            timers,
            settled,
            woken,
        })
    }

    /// Run until there is no work left. In a real service this alternates with the socket; in the probe it just waits for timers.
    pub async fn run_until_idle(&mut self) -> Result<(), String> {
        loop {
            let slice = self.slice()?;
            let pending = self
                .runtime
                .is_job_pending()
                .map_err(|error| format!("{error}"))?;
            if pending || slice.jobs > 0 || slice.timers > 0 || slice.settled > 0 || slice.woken > 0
            {
                continue;
            }
            if !self.wait_for_work().await {
                return Ok(());
            }
        }
    }

    /// An unref'd timer can wake an active loop but cannot keep it alive alone.
    pub(crate) async fn wait_for_work(&self) -> bool {
        if !self.host.bridge.has_work()
            && !self.host.timers.has_ref()
            && self.host.pending.outstanding() == 0
        {
            return false;
        }
        wait(&self.host.timers, &self.host.pending, &self.host.bridge).await;
        true
    }

    pub fn run_until_idle_blocking(&mut self) -> Result<(), String> {
        crate::host::block_on(self.run_until_idle())
    }

    /// How many host async jobs have not landed yet.
    pub fn outstanding_io(&self) -> usize {
        self.host.pending.outstanding()
    }

    /// Keep the realm turning while a server serves on this thread: run jobs, fire timers, settle
    /// host results, and sleep when there is nothing to do.
    ///
    /// One of these runs per worker thread. A request that handed work to JS calls
    /// Pending::notify, so the slice that runs the handler's microtasks happens right away instead
    /// of on the next timer.
    pub async fn pump(realm: Rc<RefCell<Driver>>) {
        loop {
            let busy = {
                let mut driver = realm.borrow_mut();
                match driver.slice() {
                    Ok(slice) => {
                        // Nothing awaits a stray rejection, so say it here rather than keep it.
                        for rejection in driver.take_rejections() {
                            eprintln!("unhandled rejection: {rejection}");
                        }
                        slice.jobs > 0 || slice.timers > 0 || slice.settled > 0 || slice.woken > 0
                    }
                    Err(error) => {
                        eprintln!("realm: {error}");
                        false
                    }
                }
            };
            if busy {
                continue;
            }

            let (timers, pending, bridge) = {
                let driver = realm.borrow();
                (
                    driver.host.timers.clone(),
                    driver.host.pending.clone(),
                    driver.host.bridge.clone(),
                )
            };
            wait(&timers, &pending, &bridge).await;
        }
    }

    pub fn pending_jobs(&self) -> Result<bool, String> {
        self.runtime
            .is_job_pending()
            .map_err(|error| format!("{error}"))
    }
}

/// No JS values cross threads. A caller may poll us from an executor other
/// than Tokio; enter the shared reactor only for the duration of each poll.
async fn wait(
    timers: &crate::host::Timers,
    pending: &crate::host::Pending,
    bridge: &crate::host::Bridge,
) {
    let mut wake = std::pin::pin!(async {
        tokio::select! {
            _ = timers.wait() => {},
            _ = bridge.wait(pending) => {},
        }
    });
    std::future::poll_fn(|cx| {
        let _runtime = crate::host::io_runtime().enter();
        wake.as_mut().poll(cx)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_a_realm_releases_local_tasks_even_when_they_hold_the_bridge() {
        let driver = Driver::new(Host::capture()).unwrap();
        let bridge = driver.host.bridge.clone();
        let keep = bridge.clone();
        let marker = Rc::new(());
        let weak = Rc::downgrade(&marker);
        bridge.spawn(async move {
            std::future::pending::<()>().await;
            drop((keep, marker));
        });
        assert!(bridge.has_work());
        drop(driver);
        assert!(!bridge.has_work());
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn equal_deadlines_preserve_order_and_allow_same_batch_cancellation() {
        let mut driver = Driver::new(Host::capture()).unwrap();
        let timers = driver.host.timers.clone();
        let when = Instant::now();
        let target = Rc::new(Cell::new(None));
        let trace = Rc::new(RefCell::new(Vec::new()));
        for index in 0..3 {
            let seen = trace.clone();
            let table = timers.clone();
            let cancel = target.clone();
            let id = timers.at(
                when,
                Box::new(move |_| {
                    seen.borrow_mut().push(index);
                    if index == 0 {
                        table.cancel(cancel.get().unwrap());
                    }
                    Ok(())
                }),
            );
            target.set(Some(id));
        }
        driver.run_until_idle_blocking().unwrap();
        assert_eq!(*trace.borrow(), [0, 1]);
        assert!(!timers.has_ref());
    }
}
