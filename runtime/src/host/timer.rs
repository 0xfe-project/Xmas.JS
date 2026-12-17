//! Timer table. The event loop is its only executor.
//!
//! Due callbacks are taken out here, and then executed by the loop with the Context—because settling
//! a promise needs a &mut runtime entry point; not just any thread can do it whenever it wants.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use tachyon::engine::api::core::{Context, RuntimeError, Value};

/// What to do when due. The parameter is the realm held by the loop.
pub type TimerCallback = Box<dyn FnOnce(&mut Context) -> Result<(), String>>;

use std::pin::Pin;
use tokio::time::Sleep;

struct Entry {
    sleep: Pin<Box<Sleep>>,
    callback: TimerCallback,
    /// Whether this timer keeps the event loop alive (Node's ref/unref).
    refed: bool,
}

struct Table {
    next_id: u64,
    entries: HashMap<u64, Entry>,
    /// How many live entries are ref'd.
    refs: usize,
    /// Taken out by the running fire_due but not run yet: a callback in the same batch may still
    /// cancel one of these, and that has to stop it.
    firing: HashSet<u64>,
    cancelled: HashSet<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TimerId(u64);

#[derive(Clone)]
pub struct Timers(Rc<RefCell<Table>>);

impl Default for Timers {
    fn default() -> Self {
        Self::new()
    }
}

impl Timers {
    pub fn new() -> Self {
        Timers(Rc::new(RefCell::new(Table {
            next_id: 1,
            entries: HashMap::new(),
            refs: 0,
            firing: HashSet::new(),
            cancelled: HashSet::new(),
        })))
    }

    pub fn at(&self, when: Instant, callback: TimerCallback) -> TimerId {
        let mut table = self.0.borrow_mut();
        let id = table.next_id;
        table.next_id += 1;
        let _runtime = super::io_runtime().enter();
        let sleep = Box::pin(tokio::time::sleep_until(when.into()));
        table.entries.insert(
            id,
            Entry {
                sleep,
                callback,
                refed: true,
            },
        );
        table.refs += 1;
        TimerId(id)
    }

    pub fn after(&self, after: Duration, callback: TimerCallback) -> TimerId {
        self.at(Instant::now() + after, callback)
    }

    /// Take the timer out of the table. A cancelled timer neither fires nor holds a deadline, so
    /// the loop no longer waits for it.
    pub fn cancel(&self, id: TimerId) {
        let mut table = self.0.borrow_mut();
        if let Some(entry) = table.entries.remove(&id.0) {
            if entry.refed {
                table.refs -= 1;
            }
        } else if table.firing.contains(&id.0) {
            table.cancelled.insert(id.0);
        }
    }

    /// Whether the timer keeps the loop alive. Returns false if it is no longer in the table.
    pub fn set_ref(&self, id: TimerId, refed: bool) -> bool {
        let mut table = self.0.borrow_mut();
        let Some(entry) = table.entries.get_mut(&id.0) else {
            return false;
        };
        if entry.refed == refed {
            return true;
        }
        entry.refed = refed;
        if refed {
            table.refs += 1;
        } else {
            table.refs -= 1;
        }
        true
    }

    /// The earliest deadline among all timers, ref'd or not: the time the loop has to wake up
    /// to fire something, if it is awake at all.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.0
            .borrow()
            .entries
            .values()
            .map(|entry| entry.sleep.deadline().into_std())
            .min()
    }

    /// Each Sleep keeps its registration when another branch wins select!.
    /// Entry removal (cancel) drops that registration and its callback together.
    pub(crate) async fn wait(&self) {
        std::future::poll_fn(|cx| {
            for entry in self.0.borrow_mut().entries.values_mut() {
                if entry.sleep.as_mut().poll(cx).is_ready() {
                    return std::task::Poll::Ready(());
                }
            }
            std::task::Poll::Pending
        })
        .await
    }

    pub(crate) fn shutdown(&self) {
        // Timer callbacks may hold a clone of this table for interval rearming.
        let mut table = self.0.borrow_mut();
        table.entries.clear();
        table.refs = 0;
    }

    /// Whether any timer keeps the loop alive. Timers that were unref'd still fire while
    /// something else holds the loop open, but on their own they let it end.
    pub fn has_ref(&self) -> bool {
        self.0.borrow().refs > 0
    }

    pub fn len(&self) -> usize {
        self.0.borrow().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.borrow().entries.is_empty()
    }

    /// Settle all due ones and return how many actually ran.
    /// Move the due ones out first, then execute them; scheduling a new timer inside a callback won't run into borrow conflicts.
    pub fn fire_due(&self, now: Instant, context: &mut Context) -> Result<usize, String> {
        let due: Vec<(u64, TimerCallback)> = {
            let mut table = self.0.borrow_mut();
            let mut due = Vec::new();
            // A busy realm can reach the deadline without ever parking. Snapshot
            // all elapsed deadlines; Tokio makes no equal-deadline ordering promise.
            let mut elapsed: Vec<_> = table
                .entries
                .iter()
                .filter_map(|(&id, entry)| {
                    let when = entry.sleep.deadline().into_std();
                    (when <= now).then_some((when, id))
                })
                .collect();
            elapsed.sort_unstable();
            for (_, id) in elapsed {
                let entry = table.entries.remove(&id).expect("entry");
                if entry.refed {
                    table.refs -= 1;
                }
                table.firing.insert(id);
                due.push((id, entry.callback));
            }
            due
        };
        let mut count = 0;
        let mut outcome = Ok(());
        for (id, callback) in due {
            let cancelled = {
                let mut table = self.0.borrow_mut();
                table.firing.remove(&id);
                table.cancelled.remove(&id)
            };
            if cancelled || outcome.is_err() {
                continue;
            }
            count += 1;
            if let Err(error) = callback(context) {
                outcome = Err(error);
            }
        }
        outcome.map(|()| count)
    }

    /// Attach a promise to a timer. The foundation of setTimeout.
    pub fn promise_after(&self, after: Duration, capability: PromiseSlot) -> TimerId {
        self.after(
            after,
            Box::new(move |context: &mut Context| {
                capability
                    .resolve(context)
                    .map_err(|error| format!("timer resolve: {error}"))
            }),
        )
    }
}

/// The half-promise obtained outside the event loop can only be settled once.
pub struct PromiseSlot {
    capability: Option<tachyon::engine::api::core::PromiseCapability>,
}

impl PromiseSlot {
    pub fn new(capability: tachyon::engine::api::core::PromiseCapability) -> Self {
        PromiseSlot {
            capability: Some(capability),
        }
    }

    pub fn resolve(mut self, context: &mut Context) -> Result<(), String> {
        match self.capability.take() {
            Some(capability) => capability
                .resolve(context, Value::Undefined)
                .map_err(|error| format!("{error}")),
            None => Ok(()),
        }
    }
}

/// Convenience: given a number of milliseconds, create a promise from scope and attach a timer to it.
pub fn sleep(
    timers: &Timers,
    scope: &mut tachyon::engine::api::core::Scope<'_>,
    ms: f64,
) -> Result<Value, RuntimeError> {
    let capability = scope.new_promise()?;
    let promise = capability.promise.clone();
    let after = Duration::from_secs_f64(ms.max(0.0) / 1000.0);
    timers.promise_after(after, PromiseSlot::new(capability));
    Ok(Value::Object(promise))
}
