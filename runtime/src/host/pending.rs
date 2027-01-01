//! The return channel for host async work: things like fs, crypto where 'JS gets a promise and the work happens elsewhere'.
//!
//! The shape is fixed in three steps: the host function creates a capability, parks a settlement closure to get a Job, and hands the work off to
//! crate::host::io_runtime().spawn; when it is done, Job::finish puts the result into the channel; each event-loop slice first
//! drains the channel once, and runs the settlement closure on the thread holding the realm (resolve needs &mut Js).
//!
//! Job only holds a Sender (Send + Clone), not an Rc, so the future can be handed to the global executor.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use tachyon::engine::api::core::Context;

/// The thing brought back by finished work.
#[derive(Debug)]
pub enum Payload {
    /// Raw bytes (reading files, calculating digests), which go out as an ArrayBuffer.
    Bytes(Vec<u8>),
    /// Data that is already text (JSON, paths), which goes out as a JS string and no longer goes through base64.
    Text(String),
}

impl From<Vec<u8>> for Payload {
    fn from(bytes: Vec<u8>) -> Self {
        Payload::Bytes(bytes)
    }
}

pub type Reply = Result<Payload, String>;

/// How to settle a result into a JS value after getting it. Runs on the thread that holds the realm.
pub type Settle = Box<dyn FnOnce(&mut Context, Reply)>;

#[derive(Clone)]
pub struct Pending {
    inner: Rc<Inner>,
}

struct Slot {
    settle: Settle,
    keep_alive: bool,
}

struct Inner {
    next_id: Cell<u64>,
    slots: RefCell<BTreeMap<u64, Slot>>,
    sender: tokio::sync::mpsc::UnboundedSender<(u64, Reply)>,
    receiver: RefCell<tokio::sync::mpsc::UnboundedReceiver<(u64, Reply)>>,
    /// Woken whenever a job finishes, so the event loop waits for the next result instead of
    /// asking again every millisecond.
    wake: tokio::sync::mpsc::UnboundedSender<()>,
    woken: RefCell<tokio::sync::mpsc::UnboundedReceiver<()>>,
    /// Letters posted to this realm's mailboxes, from any thread, in the order they were posted.
    letters: tokio::sync::mpsc::UnboundedSender<(u64, Letter)>,
    inbox: RefCell<tokio::sync::mpsc::UnboundedReceiver<(u64, Letter)>>,
    next_listener: Cell<u64>,
    listeners: RefCell<BTreeMap<u64, Listener>>,
}

/// What a mailbox carries: anything that can cross a thread. Its listener knows what it is.
pub type Letter = Box<dyn Any + Send>;

/// What a listener does with a letter, on the realm's thread.
pub type Deliver = Box<dyn FnMut(&mut Context, Letter)>;

struct Listener {
    /// Taken out while it runs, so a listener that attaches or detaches others does not find the
    /// table borrowed.
    deliver: Option<Deliver>,
    /// Whether this listener keeps the event loop alive: a Worker that is running does, a
    /// threadsafe JSCallback does not.
    keep_alive: bool,
    mailbox: Mailbox,
}

/// The sending end of a realm's mailbox: `Send` and `Clone`, so any thread can post to the realm.
///
/// A mailbox can be made before the realm it delivers to exists (a Worker's inbox is made by its
/// parent, before the worker's thread has built its realm). Letters posted before then wait in the
/// mailbox and go to the realm in order when it is attached.
#[derive(Clone)]
pub struct Mailbox {
    shared: Arc<Mutex<MailboxState>>,
}

#[derive(Default)]
struct MailboxState {
    target: Option<Target>,
    early: VecDeque<Letter>,
    closed: bool,
}

struct Target {
    id: u64,
    letters: tokio::sync::mpsc::UnboundedSender<(u64, Letter)>,
    wake: tokio::sync::mpsc::UnboundedSender<()>,
}

impl Default for Mailbox {
    fn default() -> Self {
        Self::new()
    }
}

impl Mailbox {
    pub fn new() -> Self {
        Mailbox {
            shared: Arc::new(Mutex::new(MailboxState::default())),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, MailboxState> {
        // A thread that panicked while holding the lock left the queue as it was; it is still usable.
        self.shared
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Posts a letter; false once the mailbox is closed. Never blocks beyond the lock.
    pub fn post(&self, letter: Letter) -> bool {
        let mut state = self.state();
        if state.closed {
            return false;
        }
        match &state.target {
            Some(target) => {
                let _ = target.letters.send((target.id, letter));
                let _ = target.wake.send(());
            }
            None => state.early.push_back(letter),
        }
        true
    }

    /// Stops the mailbox: later letters are dropped, and its listener goes away (and with it, what
    /// it kept alive) the next time the realm's loop turns.
    pub fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.early.clear();
        if let Some(target) = &state.target {
            let _ = target.wake.send(());
        }
    }

    pub fn is_closed(&self) -> bool {
        self.state().closed
    }
}

impl Default for Pending {
    fn default() -> Self {
        Self::new()
    }
}

impl Pending {
    pub fn new() -> Self {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        let (wake, woken) = tokio::sync::mpsc::unbounded_channel();
        let (letters, inbox) = tokio::sync::mpsc::unbounded_channel();
        Pending {
            inner: Rc::new(Inner {
                next_id: Cell::new(0),
                slots: RefCell::new(BTreeMap::new()),
                sender,
                receiver: RefCell::new(receiver),
                wake,
                woken: RefCell::new(woken),
                letters,
                inbox: RefCell::new(inbox),
                next_listener: Cell::new(1),
                listeners: RefCell::new(BTreeMap::new()),
            }),
        }
    }

    /// Attach a settlement closure, returning the end that can send the result back.
    pub fn park(&self, settle: Settle) -> Job {
        self.park_with_keep_alive(true, settle)
    }

    /// Attach a settlement closure whose event-loop ref state can be toggled via `set_job_keep_alive`.
    pub fn park_with_keep_alive(&self, keep_alive: bool, settle: Settle) -> Job {
        let id = self.inner.next_id.get();
        self.inner.next_id.set(id + 1);
        self.inner
            .slots
            .borrow_mut()
            .insert(id, Slot { settle, keep_alive });
        Job {
            id,
            sender: self.inner.sender.clone(),
            wake: self.inner.wake.clone(),
        }
    }

    /// Whether a parked job still keeps the event loop alive (`ChildProcess.unref()` / `ref()`).
    pub fn set_job_keep_alive(&self, id: u64, keep_alive: bool) {
        if let Some(slot) = self.inner.slots.borrow_mut().get_mut(&id) {
            slot.keep_alive = keep_alive;
        }
    }

    /// Settle all results that have already come back, and return how many were settled.
    pub fn drain(&self, context: &mut Context) -> Result<usize, String> {
        let mut settled = 0;
        while let Ok((id, reply)) = self.inner.receiver.borrow_mut().try_recv() {
            let slot = self.inner.slots.borrow_mut().remove(&id);
            match slot {
                Some(slot) => {
                    (slot.settle)(context, reply);
                    settled += 1;
                }
                None => return Err(format!("Settlement ID {id} has no corresponding closure")),
            }
        }
        settled += self.deliver(context);
        Ok(settled)
    }

    /// Attaches a mailbox to this realm: its letters, earlier ones first, go to `deliver` on this
    /// thread, in the order they were posted across every mailbox of the realm. Returns the
    /// listener's id, for [`Pending::detach`] and [`Pending::keep_alive`].
    pub fn attach(&self, mailbox: &Mailbox, keep_alive: bool, deliver: Deliver) -> u64 {
        let id = self.inner.next_listener.get();
        self.inner.next_listener.set(id + 1);
        self.inner.listeners.borrow_mut().insert(
            id,
            Listener {
                deliver: Some(deliver),
                keep_alive,
                mailbox: mailbox.clone(),
            },
        );
        let mut state = mailbox.state();
        for letter in state.early.drain(..) {
            let _ = self.inner.letters.send((id, letter));
        }
        state.target = Some(Target {
            id,
            letters: self.inner.letters.clone(),
            wake: self.inner.wake.clone(),
        });
        let _ = self.inner.wake.send(());
        id
    }

    /// Stops delivering to a listener. Letters already posted to it are dropped.
    pub fn detach(&self, id: u64) {
        self.inner.listeners.borrow_mut().remove(&id);
    }

    /// Whether a listener keeps the loop alive (a Worker's `ref()` and `unref()`).
    pub fn keep_alive(&self, id: u64, keep: bool) {
        if let Some(listener) = self.inner.listeners.borrow_mut().get_mut(&id) {
            listener.keep_alive = keep;
        }
    }

    /// Delivers the letters that have arrived, and lets go of listeners whose mailbox closed.
    fn deliver(&self, context: &mut Context) -> usize {
        let mut delivered = 0;
        while let Ok((id, letter)) = self.inner.inbox.borrow_mut().try_recv() {
            let deliver = {
                let mut listeners = self.inner.listeners.borrow_mut();
                match listeners.get_mut(&id) {
                    Some(listener) if !listener.mailbox.is_closed() => listener.deliver.take(),
                    _ => None,
                }
            };
            let Some(mut deliver) = deliver else { continue };
            deliver(context, letter);
            delivered += 1;
            if let Some(listener) = self.inner.listeners.borrow_mut().get_mut(&id)
                && listener.deliver.is_none()
            {
                listener.deliver = Some(deliver);
            }
        }
        let closed: Vec<u64> = self
            .inner
            .listeners
            .borrow()
            .iter()
            .filter(|(_, listener)| listener.mailbox.is_closed())
            .map(|(id, _)| *id)
            .collect();
        for id in closed {
            self.detach(id);
            delivered += 1;
        }
        delivered
    }

    /// Wake the loop without a result: a connection that just handed work to JS uses this, so the
    /// realm gets a slice to run the handler's microtasks even when no host job is in flight.
    pub fn notify(&self) {
        let _ = self.inner.wake.send(());
    }

    /// The wake end on its own, for a thread that is not the realm's: a signal arriving uses it.
    pub fn waker(&self) -> tokio::sync::mpsc::UnboundedSender<()> {
        self.inner.wake.clone()
    }

    /// Wait until any job finishes. Used by the event loop instead of polling on a timer.
    pub async fn wait(&self) {
        let _ = std::future::poll_fn(|cx| self.inner.woken.borrow_mut().poll_recv(cx)).await;
    }

    /// The same, for the blocking loop. Waiting on a channel that has a message already
    /// queued returns immediately, so a result that landed during the last slice is not missed.
    pub fn wait_blocking(&self) {
        futures_lite::future::block_on(self.wait());
    }

    /// How many things are still not done (started but the result has not come back, or it has come back but has not been settled).
    pub fn outstanding(&self) -> usize {
        self.inner
            .slots
            .borrow()
            .values()
            .filter(|slot| slot.keep_alive)
            .count()
            + self
                .inner
                .listeners
                .borrow()
                .values()
                .filter(|listener| listener.keep_alive && !listener.mailbox.is_closed())
                .count()
    }
}

/// Hand a Future to Tokio and give JS a promise for it.
///
/// Works are settled on the thread holding the realm, because resolving needs
/// a mutable engine; the future itself only has to be Send.
pub fn start<F>(
    scope: &mut tachyon::engine::api::core::Scope<'_>,
    pending: &Pending,
    work: F,
) -> Result<tachyon::engine::api::core::Value, tachyon::engine::api::core::RuntimeError>
where
    F: std::future::Future<Output = Reply> + Send + 'static,
{
    let (_, value) = start_handle(scope, pending, true, work)?;
    Ok(value)
}

/// Like [`start`], returning `(job_id, promise)` so the caller can toggle `set_job_keep_alive`.
pub fn start_handle<F>(
    scope: &mut tachyon::engine::api::core::Scope<'_>,
    pending: &Pending,
    keep_alive: bool,
    work: F,
) -> Result<(u64, tachyon::engine::api::core::Value), tachyon::engine::api::core::RuntimeError>
where
    F: std::future::Future<Output = Reply> + Send + 'static,
{
    use tachyon::engine::api::core::{Js, JsString, NativeErrorKind, Value};
    let capability = scope.new_promise()?;
    let promise = capability.promise.clone();
    let job = pending.park_with_keep_alive(
        keep_alive,
        Box::new(move |context: &mut Context, reply: Reply| {
            let value = match reply {
                Ok(Payload::Bytes(bytes)) => {
                    crate::modules::bytes::give(context, &bytes).unwrap_or(Value::Undefined)
                }
                Ok(Payload::Text(text)) => match JsString::try_from_utf8(&text) {
                    Ok(text) => Value::String(text),
                    Err(_) => Value::Undefined,
                },
                Err(message) => match context.new_native_error(NativeErrorKind::Internal, &message)
                {
                    Ok(value) => value,
                    Err(_) => Value::Undefined,
                },
            };
            let _ = capability.resolve(context, value);
        }),
    );
    let id = job.id;
    crate::host::io_runtime().spawn(async move { job.finish(work.await) });
    Ok((id, Value::Object(promise)))
}

/// A round-trip ticket for one piece of work. It cannot be cloned out, so one piece of work is settled only once.
pub struct Job {
    id: u64,
    sender: tokio::sync::mpsc::UnboundedSender<(u64, Reply)>,
    wake: tokio::sync::mpsc::UnboundedSender<()>,
}

impl Job {
    pub fn finish(self, reply: Reply) {
        // channel is unbounded, so send only fails when 'the receiving end is gone';
        // At that point the realm no longer wants this result; just drop it.
        let _ = self.sender.send((self.id, reply));
        // One wake-up per finished job. The channel is unbounded, so this never blocks and
        // never loses a wake-up; extra ones just make the next wait return at once.
        let _ = self.wake.send(());
    }
}
