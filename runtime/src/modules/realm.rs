//! xmas:realm: a source string as a module, evaluated on demand.
//!
//! The engine compiles a module from a name and a source, so running a string is that plus a way
//! to ask for it by name again. `__realm_load` is the compile-and-register half; the half that
//! runs it is a dynamic `import` of the name it answers (js/realm.js). That import is the engine's
//! own evaluation, which is why top-level `await` needs nothing from this layer: the promise the
//! import answers with settles when the module has finished, however long that takes.
//!
//! A run number goes into the name. Both this table and the engine's own record of a module key on
//! the name, and a record that already exists is handed back as it is -- so a second evaluation
//! under the same name would answer with the first run rather than running again.
//!
//! The run number sits before the extension (`esm.js` becomes `esm#1.js`), so the name still says
//! which language to compile: the compiler picks TypeScript or JavaScript by the last dot. A
//! relative import inside the source resolves against the name's own directory, which the run
//! number does not disturb.
//!
//! Killing has to stop code that is already running -- a `while` loop the model wrote -- and JS
//! gets no turn to do anything while that loop runs. So the flag lives here, in Rust, and the
//! interrupt the engine checks reads it: `kill()` calls `__realm_kill`, which sets the flag, the
//! loop unwinds with an ordinary throw on its next statement, and the driver is usable again
//! because the interrupt was only ever `some killed realm is running` rather than a latch.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tachyon::engine::api::core::{JsString, RuntimeError, Scope, Value};

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/realm.js");

pub(crate) fn text(body: &str) -> Result<Value, RuntimeError> {
    let body =
        JsString::try_from_utf8(body).map_err(|error| RuntimeError::Internal(error.to_string()))?;
    Ok(Value::String(body))
}

/// `esm.js`, realm 2 and run 3 become `esm#r2-3.js`: one run of one realm, still named as what
/// it is.
///
/// The realm goes into the name because the module table belongs to the driver, not to a realm: two
/// realms evaluating `esm.js` are two modules, and a name that says only which run it was would
/// make the second realm answer with the first one's module -- a record that already exists is
/// handed back as it is.
fn counted(name: &str, realm: usize, run: u64) -> String {
    match name.rfind('.') {
        // A dot at 0 is a dotfile, not an extension: `.env` must not become `#1.env`.
        Some(dot) if dot > 0 => format!("{}#r{realm}-{run}{}", &name[..dot], &name[dot..]),
        _ => format!("{name}#r{realm}-{run}"),
    }
}

#[derive(Clone)]
struct RunningEval {
    realm: usize,
    token: u64,
    module_name: String,
    deadline: Option<Instant>,
    timeout_ms: Option<u64>,
    turn_timeout_ms: Option<u64>,
}

/// RAII guard scoping `Realms` timeout checks and single-turn deadline to one `run_pending_job()`.
pub struct JobGuard {
    realms: Realms,
}

impl JobGuard {
    /// Whether the single-turn deadline armed for this job has elapsed.
    pub fn turn_expired(&self) -> bool {
        self.realms
            .turn_deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= deadline)
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        self.realms.in_job.set(false);
        self.realms.turn_deadline.set(None);
    }
}

/// Check whether a stack line names `module_name` inside `({module_name}:` or `({module_name})`.
fn line_has_module(line: &str, module_name: &str) -> bool {
    if module_name.is_empty() {
        return false;
    }
    let mut search = line;
    while let Some(idx) = search.find('(') {
        let after = &search[idx + 1..];
        if let Some(tail) = after.strip_prefix(module_name)
            && (tail.starts_with(':') || tail.starts_with(')'))
        {
            return true;
        }
        search = after;
    }
    false
}

/// The realms of one driver, and which of them is running right now.
///
/// The engine's interrupt asks one question -- should this run stop -- and this is the answer: the
/// realm that entered is killed. A run that is not from a realm (a plain `eval`) is never
/// interrupted, so a killed realm cannot poison the rest of the driver.
#[derive(Clone, Default)]
pub struct Realms {
    /// One switch per realm. `Arc<AtomicBool>` rather than a plain flag because the one caller a
    /// JS-level `kill()` cannot serve is the interesting one: something outside this thread
    /// stopping a run that is already spinning.
    killed: Rc<RefCell<Vec<Arc<AtomicBool>>>>,
    /// The realms with an evaluation in progress, once per evaluation.
    ///
    /// A list rather than one slot: evaluations of different realms interleave (a test file starts
    /// several and awaits them together), and one of them finishing must not make the interrupt
    /// stop watching the others.
    running: Rc<RefCell<Vec<RunningEval>>>,
    next_token: Rc<Cell<u64>>,
    in_job: Rc<Cell<bool>>,
    turn_deadline: Rc<Cell<Option<Instant>>>,
}

/// A realm's kill switch, in a form another thread can hold.
///
/// This is how an embedder stops an agent: it keeps the handle, and calls `kill` from whatever
/// thread the stop comes in on. It works while the realm's code is running, which a JS call to
/// `realm.kill()` cannot, because JS does not get a turn then.
#[derive(Clone)]
pub struct KillSwitch(Arc<AtomicBool>);

impl KillSwitch {
    pub fn kill(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn killed(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

impl Realms {
    fn alive(&self, id: usize) -> bool {
        self.killed
            .borrow()
            .get(id)
            .is_none_or(|switch| !switch.load(Ordering::Relaxed))
    }

    fn kill(&self, id: usize) {
        if let Some(switch) = self.killed.borrow().get(id) {
            switch.store(true, Ordering::Relaxed);
        }
        // JS-triggered kill() rejects waiting promises synchronously, so drop its running slots
        // here; cross-thread KillSwitch::kill() intentionally keeps them so driver.slice() sees
        // has_killed_running() and unwinds the spinning script.
        self.running.borrow_mut().retain(|entry| entry.realm != id);
    }

    fn add(&self) -> usize {
        let mut killed = self.killed.borrow_mut();
        killed.push(Arc::new(AtomicBool::new(false)));
        killed.len() - 1
    }

    /// The switch for realm `id`, for an embedder that has to kill it from another thread.
    pub fn switch(&self, id: usize) -> Option<KillSwitch> {
        self.killed
            .borrow()
            .get(id)
            .map(|s| KillSwitch(Arc::clone(s)))
    }

    /// Scope timeout checks and the single-turn deadline to one `run_pending_job()`.
    pub fn enter_job(&self) -> JobGuard {
        let min_turn_ms = self
            .running
            .borrow()
            .iter()
            .filter(|entry| self.alive(entry.realm))
            .filter_map(|entry| entry.turn_timeout_ms)
            .min();
        self.turn_deadline
            .set(min_turn_ms.and_then(|ms| Instant::now().checked_add(Duration::from_millis(ms))));
        self.in_job.set(true);
        JobGuard {
            realms: self.clone(),
        }
    }

    /// Whether an evaluation in progress belongs to a realm that was killed under it or exceeded
    /// its per-evaluation timeout (timeout checks only fire while executing a pending job).
    pub fn interrupted(&self) -> bool {
        if self.has_killed_running() {
            return true;
        }
        if !self.in_job.get() {
            return false;
        }
        let turn_deadline = self.turn_deadline.get();
        let has_deadline = {
            let running = self.running.borrow();
            running.iter().any(|entry| entry.deadline.is_some())
        };
        if turn_deadline.is_none() && !has_deadline {
            return false;
        }
        let now = Instant::now();
        if turn_deadline.is_some_and(|d| now >= d) {
            return true;
        }
        self.running
            .borrow()
            .iter()
            .any(|entry| entry.deadline.is_some_and(|d| now >= d))
    }

    /// Whether any alive evaluation has an expired wall-clock `timeoutMs` deadline.
    pub fn has_expired_deadline(&self) -> bool {
        let running = self.running.borrow();
        if !running.iter().any(|entry| entry.deadline.is_some()) {
            return false;
        }
        let now = Instant::now();
        running
            .iter()
            .any(|entry| self.alive(entry.realm) && entry.deadline.is_some_and(|d| now >= d))
    }

    /// Whether an evaluation in progress belongs to a killed realm.
    pub fn has_killed_running(&self) -> bool {
        self.running
            .borrow()
            .iter()
            .any(|entry| !self.alive(entry.realm))
    }

    /// Remove and return evaluations whose `timeoutMs` deadline has expired (`(realm, token, ms)`).
    pub fn take_timed_out(&self) -> Vec<(usize, u64, u64)> {
        let now = Instant::now();
        let mut running = self.running.borrow_mut();
        let mut expired = Vec::new();
        let mut idx = 0;
        while idx < running.len() {
            if self.alive(running[idx].realm) && running[idx].deadline.is_some_and(|d| now >= d) {
                let entry = running.remove(idx);
                expired.push((entry.realm, entry.token, entry.timeout_ms.unwrap_or(0)));
            } else {
                idx += 1;
            }
        }
        expired
    }

    /// Remove and return the evaluation responsible for a `turnTimeoutMs` interrupt.
    pub fn take_turn_timed_out(&self, stack: Option<&str>) -> Option<(usize, u64, u64)> {
        let mut running = self.running.borrow_mut();
        let mut matched_idx = None;

        if let Some(stack) = stack {
            // Pass 1: exact module name match, innermost frame first.
            for line in stack.lines() {
                if let Some(idx) = running.iter().position(|entry| {
                    self.alive(entry.realm)
                        && entry.turn_timeout_ms.is_some()
                        && line_has_module(line, &entry.module_name)
                }) {
                    matched_idx = Some(idx);
                    break;
                }
            }
            // Pass 2: `#r{realm}-` tag match, innermost frame first.
            if matched_idx.is_none() {
                for line in stack.lines() {
                    let mut best: Option<(usize, u64)> = None;
                    for (idx, entry) in running.iter().enumerate() {
                        if !self.alive(entry.realm) {
                            continue;
                        }
                        let Some(ms) = entry.turn_timeout_ms else {
                            continue;
                        };
                        let tag = format!("#r{}-", entry.realm);
                        if line.contains(&tag) && best.is_none_or(|(_, best_ms)| ms < best_ms) {
                            best = Some((idx, ms));
                        }
                    }
                    if let Some((idx, _)) = best {
                        matched_idx = Some(idx);
                        break;
                    }
                }
            }
        }

        // Pass 3: fallback to alive entry with the smallest turn_timeout_ms.
        if matched_idx.is_none() {
            matched_idx = running
                .iter()
                .enumerate()
                .filter_map(|(idx, entry)| {
                    self.alive(entry.realm)
                        .then_some(entry.turn_timeout_ms)
                        .flatten()
                        .map(|ms| (idx, ms))
                })
                .min_by_key(|&(_, ms)| ms)
                .map(|(idx, _)| idx);
        }

        matched_idx.map(|idx| {
            let entry = running.remove(idx);
            (entry.realm, entry.token, entry.turn_timeout_ms.unwrap_or(0))
        })
    }

    /// What the interrupt is looking at, for a test that has to see why it did not fire.
    pub fn watching(&self) -> Vec<usize> {
        self.running
            .borrow()
            .iter()
            .map(|entry| entry.realm)
            .collect()
    }

    /// An evaluation of realm `id` starts. Returns a token identifying this evaluation.
    ///
    /// Said before the `import` that starts it, because the interrupt has to answer during that
    /// import and JS gets no turn then.
    fn begin(
        &self,
        id: usize,
        timeout_ms: Option<u64>,
        turn_timeout_ms: Option<u64>,
        module_name: String,
    ) -> u64 {
        let token = self.next_token.get().max(1);
        self.next_token.set(token + 1);
        let timeout_ms = timeout_ms.filter(|ms| *ms > 0);
        let turn_timeout_ms = turn_timeout_ms.filter(|ms| *ms > 0);
        let deadline =
            timeout_ms.and_then(|ms| Instant::now().checked_add(Duration::from_millis(ms)));
        self.running.borrow_mut().push(RunningEval {
            realm: id,
            token,
            module_name,
            deadline,
            timeout_ms,
            turn_timeout_ms,
        });
        if self.in_job.get()
            && let Some(ms) = turn_timeout_ms
            && let Some(new_deadline) = Instant::now().checked_add(Duration::from_millis(ms))
        {
            let next = match self.turn_deadline.get() {
                Some(existing) => existing.min(new_deadline),
                None => new_deadline,
            };
            self.turn_deadline.set(Some(next));
        }
        token
    }

    /// One evaluation of realm `id` is over: it settled. The others keep being watched.
    fn finish(&self, id: usize, token: u64) {
        let mut running = self.running.borrow_mut();
        if let Some(at) = running.iter().position(|entry| {
            if token != 0 {
                entry.token == token
            } else {
                entry.realm == id
            }
        }) {
            running.remove(at);
        }
    }

    /// Stops watching every evaluation of a killed or timed-out realm. Called once the interrupt
    /// stopped a run: it has to stop answering then, or the driver would refuse every loop after
    /// it. Live evaluations whose deadlines have not expired go on being watched.
    pub fn end(&self) {
        let now = Instant::now();
        self.running
            .borrow_mut()
            .retain(|entry| self.alive(entry.realm) && entry.deadline.is_none_or(|d| now < d));
    }
}

/// An object's own string keys and their values, as a module definition takes them.
pub(crate) fn entries(
    scope: &mut Scope<'_>,
    object: &Value,
) -> Result<Vec<(String, Value)>, String> {
    let Value::Object(object) = object else {
        return Err("provide: exports must be an object".into());
    };
    let keys = scope
        .own_property_keys(object)
        .map_err(|error| format!("provide: {error}"))?;
    let mut exports = Vec::with_capacity(keys.len());
    for key in keys {
        // A symbol cannot name an export; a module's names are strings.
        let Some(name) = key.to_js_string() else {
            continue;
        };
        let name = name.to_string();
        let value = scope
            .get_property(object, &key)
            .map_err(|error| format!("provide: {name}: {error}"))?;
        exports.push((name, value));
    }
    Ok(exports)
}

/// Rejects whatever was waiting on an evaluation of a killed realm the interrupt stopped.
///
/// The module's evaluation was thrown out of, so no `import` answer is coming and whoever awaited
/// `evaluate` would wait forever. Only killed realms: an evaluation of a live realm that happened
/// to be in flight at the same time is left to finish. Returns whether anything was waiting.
pub fn abandon(driver: &mut Driver, reason: &str) -> bool {
    let call = format!(
        "globalThis.__realm_module.abandon(new Error({}))",
        super::quote(reason)
    );
    matches!(driver.context().eval(&call), Ok(Value::Bool(true)))
}

/// Rejects a single evaluation whose `timeoutMs` deadline expired, leaving its realm alive.
pub fn abandon_timeout(driver: &mut Driver, id: usize, token: u64, ms: u64) -> bool {
    let call = format!("globalThis.__realm_module.abandonTimeout({id}, {token}, {ms})");
    matches!(driver.context().eval(&call), Ok(Value::Bool(true)))
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    // The table the host already holds, not a new one: the engine's interrupt was handed a clone of
    // it when the runtime was built (Host::engine), and a kill has to land where that clone reads.
    // A fresh table here would leave the interrupt watching one no realm is ever added to, so
    // `kill()` -- from JS or from another thread -- would never stop code that is running.
    let realms = driver.host.realms.clone();
    let counter = Rc::new(Cell::new(0u64));

    {
        let realms = realms.clone();
        driver
            .context()
            .define_function(&global, "__realm_add", 0, move |_: &mut Scope<'_>| {
                Ok::<Value, RuntimeError>(Value::Float(realms.add() as f64))
            })
            .map_err(|error| format!("__realm_add: {error}"))?;
    }

    // __realm_provide(id, specifier, exports): realm `id`'s own module `specifier`.
    //
    // The values are filed under a name of their own (`host:x#r2-7`), and only realm `id`'s modules
    // are told that `specifier` means it. Another realm providing the same specifier files its
    // values under another name, so neither can answer an import of the other's -- and a second
    // provide in the same realm is a new name too, so the engine's record of the first one is never
    // handed back for it.
    {
        let modules = driver.host.modules.clone();
        let counter = counter.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_provide",
                3,
                move |scope: &mut Scope<'_>, id: f64, specifier: String, exports: Value| {
                    if specifier.is_empty() {
                        return Err(super::throw(scope, "provide: a module needs a name"));
                    }
                    let list = match entries(scope, &exports) {
                        Ok(list) => list,
                        Err(reason) => return Err(super::throw(scope, &reason)),
                    };
                    let realm = id.max(0.0) as usize;
                    counter.set(counter.get() + 1);
                    let name = counted(&specifier, realm, counter.get());
                    modules.provide_in(realm, &specifier, &name, list);
                    Ok(Value::Undefined)
                },
            )
            .map_err(|error| format!("__realm_provide: {error}"))?;
    }

    // __realm_named(id, name) -> what `name` means to realm `id`: its own provide if it has one,
    // the name as it stands otherwise. A linker answering named('host:x') means this realm's.
    {
        let modules = driver.host.modules.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_named",
                2,
                move |_: &mut Scope<'_>, id: f64, name: String| {
                    let scoped = modules.scoped(id.max(0.0) as usize, &name);
                    text(scoped.as_deref().unwrap_or(&name))
                },
            )
            .map_err(|error| format!("__realm_named: {error}"))?;
    }

    // __realm_release(id): forget everything the module table holds for realm `id`. A killed or
    // collected realm's sources, provided values and aliases would otherwise stay for as long as
    // the driver does.
    {
        let modules = driver.host.modules.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_release",
                1,
                move |_: &mut Scope<'_>, id: f64| {
                    if id >= 0.0 {
                        modules.release(id as usize);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__realm_release: {error}"))?;
    }

    {
        let realms = realms.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_kill",
                1,
                move |_: &mut Scope<'_>, id: f64| {
                    if id >= 0.0 {
                        realms.kill(id as usize);
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__realm_kill: {error}"))?;
    }

    {
        let realms = realms.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_alive",
                1,
                move |_: &mut Scope<'_>, id: f64| {
                    Ok::<Value, RuntimeError>(Value::Bool(id >= 0.0 && realms.alive(id as usize)))
                },
            )
            .map_err(|error| format!("__realm_alive: {error}"))?;
    }

    {
        let realms = realms.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_begin",
                4,
                move |_: &mut Scope<'_>,
                      id: f64,
                      timeout_ms: f64,
                      turn_timeout_ms: f64,
                      module_name: String| {
                    let token = if id >= 0.0 {
                        let ms = (timeout_ms.is_finite() && timeout_ms > 0.0)
                            .then_some(timeout_ms as u64);
                        let turn_ms = (turn_timeout_ms.is_finite() && turn_timeout_ms > 0.0)
                            .then_some(turn_timeout_ms as u64);
                        realms.begin(id as usize, ms, turn_ms, module_name)
                    } else {
                        0
                    };
                    Ok::<Value, RuntimeError>(Value::Float(token as f64))
                },
            )
            .map_err(|error| format!("__realm_begin: {error}"))?;
    }

    {
        let realms = realms.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_end",
                2,
                move |_: &mut Scope<'_>, id: f64, token: f64| {
                    if id >= 0.0 {
                        let tok = if token.is_finite() && token > 0.0 {
                            token as u64
                        } else {
                            0
                        };
                        realms.finish(id as usize, tok);
                    } else {
                        realms.end();
                    }
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__realm_end: {error}"))?;
    }

    // __realm_load(id, name, source) -> the name the module was filed under.
    //
    // The loader answers a name already in the table before it tries resolution against the disk, so
    // what is registered here is imported as this name and is never looked for as a file.
    {
        let modules = driver.host.modules.clone();
        let counter = counter.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_load",
                3,
                move |scope: &mut Scope<'_>, id: f64, name: String, source: String| {
                    if name.is_empty() {
                        return Err(super::throw(scope, "evaluate: a module needs a name"));
                    }
                    counter.set(counter.get() + 1);
                    let realm = id.max(0.0) as usize;
                    let specifier = counted(&name, realm, counter.get());
                    match modules.load(&specifier, &specifier, &source) {
                        Ok(_) => {
                            modules.own(&specifier, realm);
                            text(&specifier)
                        }
                        Err(reason) => Err(super::throw(scope, &reason)),
                    }
                },
            )
            .map_err(|error| format!("__realm_load: {error}"))?;
    }

    // __realm_compile(id, identifier, source) -> the name the module was filed under.
    //
    // The difference from __realm_load is the second argument: the identifier is the path the source
    // claims, so the compiler picks TypeScript or JavaScript by its extension and a relative import
    // inside it resolves against its directory. A module a linker answered with is compiled here
    // rather than registered under whatever the import wrote.
    {
        let modules = driver.host.modules.clone();
        let counter = counter.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_compile",
                3,
                move |scope: &mut Scope<'_>, id: f64, identifier: String, source: String| {
                    if identifier.is_empty() {
                        return Err(super::throw(
                            scope,
                            "evaluate: a module needs an identifier",
                        ));
                    }
                    counter.set(counter.get() + 1);
                    let realm = id.max(0.0) as usize;
                    let name = counted(&identifier, realm, counter.get());
                    match modules.load(&name, &identifier, &source) {
                        Ok(_) => {
                            modules.own(&name, realm);
                            text(&name)
                        }
                        Err(reason) => Err(super::throw(scope, &reason)),
                    }
                },
            )
            .map_err(|error| format!("__realm_compile: {error}"))?;
    }

    // __realm_parses(id, identifier, source) -> the reason it will not compile, or undefined.
    //
    // Compiling is how a caller finds out, but that answer arrives as an exception, and a caller
    // with a second reading of a snippet to try wants to ask again rather than catch. Nothing is
    // registered either, so a probe leaves no module behind to be confused with a real one.
    {
        let modules = driver.host.modules.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_parses",
                3,
                move |scope: &mut Scope<'_>, _id: f64, identifier: String, source: String| {
                    if identifier.is_empty() {
                        return Err(super::throw(scope, "parses: a module needs an identifier"));
                    }
                    match modules.check(&identifier, &source) {
                        Ok(()) => Ok(Value::Undefined),
                        Err(reason) => text(&reason),
                    }
                },
            )
            .map_err(|error| format!("__realm_parses: {error}"))?;
    }

    // __realm_values(id, identifier, exports) -> the name the values were filed under.
    //
    // Values, not source: the loader answers an import of this name with them and compiles nothing.
    // This is how a linker hands over a module that is not a file -- a host module, a provider, a
    // namespace the caller made up.
    {
        let modules = driver.host.modules.clone();
        let counter = counter.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_values",
                3,
                move |scope: &mut Scope<'_>, id: f64, identifier: String, exports: Value| {
                    if identifier.is_empty() {
                        return Err(super::throw(
                            scope,
                            "evaluate: a module needs an identifier",
                        ));
                    }
                    let list = match entries(scope, &exports) {
                        Ok(list) => list,
                        Err(reason) => return Err(super::throw(scope, &reason)),
                    };
                    counter.set(counter.get() + 1);
                    let realm = id.max(0.0) as usize;
                    let name = counted(&identifier, realm, counter.get());
                    modules.provide(&name, list);
                    modules.own(&name, realm);
                    text(&name)
                },
            )
            .map_err(|error| format!("__realm_values: {error}"))?;
    }

    // __realm_alias(referrer, specifier, name): the linker's decision, in the table the loader reads
    // first. Nothing else has to know it: the engine asks for the specifier as written and is
    // answered with the module the linker chose.
    {
        let modules = driver.host.modules.clone();
        driver
            .context()
            .define_function(
                &global,
                "__realm_alias",
                3,
                move |_: &mut Scope<'_>, referrer: String, specifier: String, name: String| {
                    modules.alias(&referrer, &specifier, &name);
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__realm_alias: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("realm prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__realm_module")
        .map_err(|error| format!("__realm_module: {error}"))?;
    let names = ["createRealm", "Realm", "default"];
    let exports = super::collect(driver, &module, &names)?;
    super::define_name(driver, "xmas:realm", exports)
}
