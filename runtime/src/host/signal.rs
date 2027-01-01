//! Process signals: what `process.on('SIGTERM', ...)` stands on.
//!
//! A signal belongs to the process, a listener to a realm. The process-wide half lives in a static
//! registry: for each signal, the realms that want it. The first realm to watch a signal installs a
//! handler for it; the last one to stop watching puts back whatever was there before (the default
//! action, almost always). While nobody watches a signal, it does what it would have done without
//! this runtime: SIGTERM still ends the process with 143.
//!
//! The handler itself does the one thing that is safe inside a signal handler: it writes the
//! signal's number into a pipe. A thread reads the other end and hands the number to every realm
//! watching it, as an entry in the realm's inbox plus a wake-up of its loop (the same wake channel
//! a finished host job uses). The loop then emits the event on the JS thread, see Driver::slice.
//!
//! Watching a signal does not keep a loop alive -- in Node a signal listener does not either --
//! so a program with nothing else to do still exits normally.
//!
//! On windows, a console control handler stands in for the signal handler: Ctrl+C is SIGINT and
//! Ctrl+Break is SIGBREAK. The other names can be listened to and are simply never delivered.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use tachyon::engine::api::core::{CallableRef, Context, JsString, Value};

/// One realm's end: the signals that arrived and have not been emitted yet, and how to wake its loop.
struct Inbox {
    id: u64,
    queue: Mutex<Vec<i32>>,
    #[cfg_attr(not(any(all(unix, feature = "libc"), windows)), allow(dead_code))]
    wake: tokio::sync::mpsc::UnboundedSender<()>,
}

impl Inbox {
    #[cfg_attr(not(any(all(unix, feature = "libc"), windows)), allow(dead_code))]
    fn deliver(&self, signal: i32) {
        if let Ok(mut queue) = self.queue.lock() {
            queue.push(signal);
        }
        let _ = self.wake.send(());
    }
}

/// The process-wide half: for each signal number, the inboxes that watch it.
#[derive(Default)]
struct Registry {
    watchers: BTreeMap<i32, Vec<Arc<Inbox>>>,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

fn lock() -> std::sync::MutexGuard<'static, Registry> {
    // A panic while the lock was held leaves nothing half-written that matters: the lists are
    // only pushed to and filtered.
    registry()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Hand a signal that arrived to every realm that watches it. Returns false when nobody does; the
/// old action is back in place by then, so raising the signal again does what it would have done.
#[cfg_attr(not(any(all(unix, feature = "libc"), windows)), allow(dead_code))]
fn dispatch(signal: i32) -> bool {
    let registry = lock();
    match registry.watchers.get(&signal) {
        Some(inboxes) if !inboxes.is_empty() => {
            for inbox in inboxes {
                inbox.deliver(signal);
            }
            true
        }
        _ => {
            platform::restore(signal);
            false
        }
    }
}

/// A realm's signals: the ones it watches and the inbox they arrive in. Dropping it (the realm
/// going away) stops watching all of them.
#[derive(Clone)]
pub struct Signals(Rc<Inner>);

struct Inner {
    inbox: Arc<Inbox>,
    watched: RefCell<BTreeSet<i32>>,
    /// The JS function that emits one signal on process: (name, number).
    emit: RefCell<Option<CallableRef>>,
    /// Number to name, for this platform.
    names: BTreeMap<i32, &'static str>,
}

impl Signals {
    pub fn new(wake: tokio::sync::mpsc::UnboundedSender<()>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Signals(Rc::new(Inner {
            inbox: Arc::new(Inbox {
                id: NEXT.fetch_add(1, Ordering::Relaxed),
                queue: Mutex::new(Vec::new()),
                wake,
            }),
            watched: RefCell::new(BTreeSet::new()),
            emit: RefCell::new(None),
            names: table()
                .iter()
                .map(|(name, number)| (*number, *name))
                .collect(),
        }))
    }

    /// Where an arrived signal goes on the JS side.
    pub fn set_emit(&self, emit: CallableRef) {
        *self.0.emit.borrow_mut() = Some(emit);
    }

    /// Start delivering `signal` to this realm. The first watcher in the process installs the handler.
    pub fn watch(&self, signal: i32) -> Result<(), String> {
        if self.0.watched.borrow().contains(&signal) {
            return Ok(());
        }
        {
            let mut registry = lock();
            let first = registry.watchers.get(&signal).is_none_or(Vec::is_empty);
            if first {
                platform::install(signal)?;
            }
            registry
                .watchers
                .entry(signal)
                .or_default()
                .push(Arc::clone(&self.0.inbox));
        }
        self.0.watched.borrow_mut().insert(signal);
        Ok(())
    }

    /// Stop delivering `signal` here. The last watcher in the process restores the old action.
    pub fn unwatch(&self, signal: i32) {
        if self.0.watched.borrow_mut().remove(&signal) {
            unwatch(self.0.inbox.id, signal);
        }
    }

    /// Emit every signal that arrived since the last call. Returns how many were emitted.
    pub fn deliver(&self, context: &mut Context) -> Result<usize, String> {
        let arrived: Vec<i32> = match self.0.inbox.queue.lock() {
            Ok(mut queue) if !queue.is_empty() => std::mem::take(&mut *queue),
            _ => return Ok(0),
        };
        let emit = self.0.emit.borrow().clone();
        let Some(emit) = emit else {
            return Ok(0);
        };
        let mut count = 0;
        for signal in arrived {
            // Stopped watching between the signal arriving and now: Node drops it too.
            if !self.0.watched.borrow().contains(&signal) {
                continue;
            }
            let Some(name) = self.0.names.get(&signal) else {
                continue;
            };
            let name = JsString::try_from_utf8(name).map_err(|error| error.to_string())?;
            context
                .call(
                    &emit,
                    Value::Undefined,
                    &[Value::String(name), Value::Float(signal as f64)],
                )
                .map_err(|error| format!("signal listener: {error}"))?;
            count += 1;
        }
        Ok(count)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        for signal in self.watched.borrow().iter() {
            unwatch(self.inbox.id, *signal);
        }
    }
}

fn unwatch(id: u64, signal: i32) {
    let mut registry = lock();
    let Some(list) = registry.watchers.get_mut(&signal) else {
        return;
    };
    list.retain(|inbox| inbox.id != id);
    if list.is_empty() {
        registry.watchers.remove(&signal);
        platform::restore(signal);
    }
}

/// The signals this platform names, as `process.on` sees them. Watching one is up to `watch`,
/// which refuses SIGKILL and SIGSTOP the way Node does.
pub fn table() -> &'static [(&'static str, i32)] {
    platform::TABLE
}

/// `process.kill(pid, signal)`: send a signal to any process by pid. Signal 0 sends nothing and
/// only asks whether the process is there, which is what a liveness check wants. The error is the
/// errno's name (`ESRCH`: no such process; `EPERM`: it exists but is not ours to signal), which the
/// prelude turns into the error Node throws.
pub fn send(pid: i32, signal: i32) -> Result<(), &'static str> {
    platform::send(pid, signal)
}

/// The JSON object the process prelude reads: name to number.
pub fn table_json() -> String {
    let mut out = String::from("{");
    for (index, (name, number)) in table().iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        out.push_str(&format!("\"{name}\":{number}"));
    }
    out.push('}');
    out
}

#[cfg(all(unix, feature = "libc"))]
mod platform {
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::sync::{Mutex, OnceLock};

    pub fn send(pid: i32, signal: i32) -> Result<(), &'static str> {
        if unsafe { libc::kill(pid as libc::pid_t, signal) } == 0 {
            return Ok(());
        }
        Err(match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::ESRCH) => "ESRCH",
            Some(libc::EPERM) => "EPERM",
            Some(libc::EINVAL) => "EINVAL",
            _ => "EIO",
        })
    }

    pub const TABLE: &[(&str, i32)] = &[
        ("SIGHUP", libc::SIGHUP),
        ("SIGINT", libc::SIGINT),
        ("SIGQUIT", libc::SIGQUIT),
        ("SIGILL", libc::SIGILL),
        ("SIGTRAP", libc::SIGTRAP),
        ("SIGABRT", libc::SIGABRT),
        ("SIGBUS", libc::SIGBUS),
        ("SIGFPE", libc::SIGFPE),
        ("SIGKILL", libc::SIGKILL),
        ("SIGUSR1", libc::SIGUSR1),
        ("SIGSEGV", libc::SIGSEGV),
        ("SIGUSR2", libc::SIGUSR2),
        ("SIGPIPE", libc::SIGPIPE),
        ("SIGALRM", libc::SIGALRM),
        ("SIGTERM", libc::SIGTERM),
        ("SIGCHLD", libc::SIGCHLD),
        ("SIGCONT", libc::SIGCONT),
        ("SIGSTOP", libc::SIGSTOP),
        ("SIGTSTP", libc::SIGTSTP),
        ("SIGTTIN", libc::SIGTTIN),
        ("SIGTTOU", libc::SIGTTOU),
        ("SIGURG", libc::SIGURG),
        ("SIGXCPU", libc::SIGXCPU),
        ("SIGXFSZ", libc::SIGXFSZ),
        ("SIGVTALRM", libc::SIGVTALRM),
        ("SIGPROF", libc::SIGPROF),
        ("SIGWINCH", libc::SIGWINCH),
        ("SIGIO", libc::SIGIO),
        ("SIGSYS", libc::SIGSYS),
    ];

    /// The write end of the self-pipe; -1 until the first handler is installed.
    static WRITE_FD: AtomicI32 = AtomicI32::new(-1);

    /// What each watched signal did before it was watched, so that is what comes back.
    fn previous() -> &'static Mutex<BTreeMap<i32, libc::sigaction>> {
        static PREVIOUS: OnceLock<Mutex<BTreeMap<i32, libc::sigaction>>> = OnceLock::new();
        PREVIOUS.get_or_init(|| Mutex::new(BTreeMap::new()))
    }

    /// The handler: one byte into the pipe, errno as it was. Nothing here allocates or locks.
    extern "C" fn on_signal(signal: libc::c_int) {
        let fd = WRITE_FD.load(Ordering::Relaxed);
        if fd < 0 {
            return;
        }
        let saved = errno::get();
        let byte = signal as u8;
        // A full pipe means a burst of signals the reader has not caught up with: the ones already
        // queued are delivered, and dropping more of the same is what a kernel does with pending
        // signals too.
        unsafe {
            libc::write(fd, (&byte as *const u8).cast(), 1);
        }
        errno::set(saved);
    }

    /// Make the pipe and start the thread that reads it, once per process.
    fn pipe() -> Result<(), String> {
        static STARTED: OnceLock<Result<(), String>> = OnceLock::new();
        STARTED
            .get_or_init(|| {
                let mut fds = [0 as libc::c_int; 2];
                if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
                    return Err(format!("signal pipe: {}", std::io::Error::last_os_error()));
                }
                let [read, write] = fds;
                unsafe {
                    // Neither end belongs to a child process, and the handler must never block.
                    libc::fcntl(read, libc::F_SETFD, libc::FD_CLOEXEC);
                    libc::fcntl(write, libc::F_SETFD, libc::FD_CLOEXEC);
                    let flags = libc::fcntl(write, libc::F_GETFL);
                    libc::fcntl(write, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
                WRITE_FD.store(write, Ordering::Relaxed);
                std::thread::Builder::new()
                    .name("xmas-signals".into())
                    .spawn(move || read_loop(read))
                    .map_err(|error| format!("signal thread: {error}"))?;
                Ok(())
            })
            .clone()
    }

    fn read_loop(fd: libc::c_int) {
        let mut buffer = [0u8; 64];
        loop {
            let read = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            if read < 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return;
            }
            if read == 0 {
                return;
            }
            for &byte in &buffer[..read as usize] {
                let signal = byte as i32;
                if !super::dispatch(signal) {
                    // The last listener went away after the signal was caught but before it was
                    // read: nobody handles it, so it does what it would have done unwatched.
                    unsafe {
                        libc::raise(signal);
                    }
                }
            }
        }
    }

    pub fn install(signal: i32) -> Result<(), String> {
        if signal == libc::SIGKILL || signal == libc::SIGSTOP {
            return Err("EINVAL".into());
        }
        pipe()?;
        unsafe {
            let mut action: libc::sigaction = std::mem::zeroed();
            action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            libc::sigemptyset(&mut action.sa_mask);
            let mut old: libc::sigaction = std::mem::zeroed();
            if libc::sigaction(signal, &action, &mut old) != 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            previous()
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .insert(signal, old);
        }
        Ok(())
    }

    pub fn restore(signal: i32) {
        let old = previous()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&signal);
        unsafe {
            match old {
                Some(old) => {
                    libc::sigaction(signal, &old, std::ptr::null_mut());
                }
                None => {
                    libc::signal(signal, libc::SIG_DFL);
                }
            }
        }
    }

    /// errno, read and put back around the handler's write.
    mod errno {
        #[cfg(any(target_os = "linux", target_os = "android", target_os = "emscripten"))]
        unsafe fn location() -> *mut libc::c_int {
            unsafe { libc::__errno_location() }
        }
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "dragonfly"
        ))]
        unsafe fn location() -> *mut libc::c_int {
            unsafe { libc::__error() }
        }
        #[cfg(any(target_os = "openbsd", target_os = "netbsd"))]
        unsafe fn location() -> *mut libc::c_int {
            unsafe { libc::__errno() }
        }

        pub fn get() -> libc::c_int {
            unsafe { *location() }
        }

        pub fn set(value: libc::c_int) {
            unsafe { *location() = value }
        }
    }
}

#[cfg(windows)]
mod platform {
    use windows_sys::Win32::Foundation::{BOOL, FALSE, TRUE};
    use windows_sys::Win32::System::Console::{
        CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler,
    };

    const SIGINT: i32 = 2;
    const SIGBREAK: i32 = 21;

    /// Node's numbers on windows. Only SIGINT and SIGBREAK are ever delivered.
    pub const TABLE: &[(&str, i32)] = &[
        ("SIGHUP", 1),
        ("SIGINT", SIGINT),
        ("SIGILL", 4),
        ("SIGFPE", 8),
        ("SIGKILL", 9),
        ("SIGSEGV", 11),
        ("SIGTERM", 15),
        ("SIGBREAK", SIGBREAK),
        ("SIGABRT", 22),
        ("SIGWINCH", 28),
    ];

    /// Runs on a thread the system starts for the event, so it may lock and allocate. TRUE tells
    /// the system the event was handled; FALSE lets the next handler (the default: exit) have it.
    unsafe extern "system" fn on_control(event: u32) -> BOOL {
        let signal = match event {
            CTRL_C_EVENT => SIGINT,
            CTRL_BREAK_EVENT => SIGBREAK,
            _ => return FALSE,
        };
        if super::dispatch(signal) { TRUE } else { FALSE }
    }

    pub fn install(signal: i32) -> Result<(), String> {
        const SIGKILL: i32 = 9;
        if signal == SIGKILL {
            return Err("EINVAL".into());
        }
        if signal == SIGINT || signal == SIGBREAK {
            // One handler serves both; adding it twice would call it twice.
            static ONCE: std::sync::Once = std::sync::Once::new();
            ONCE.call_once(|| unsafe {
                SetConsoleCtrlHandler(Some(on_control), TRUE);
            });
        }
        Ok(())
    }

    /// Nothing to undo: with no watcher left, the handler answers FALSE and the default runs.
    pub fn restore(_signal: i32) {}

    /// Windows has no signals. As in Node: 0 asks whether the process is running, SIGINT, SIGQUIT,
    /// SIGKILL and SIGTERM end it, and anything else is ENOSYS.
    pub fn send(pid: i32, signal: i32) -> Result<(), &'static str> {
        use windows_sys::Win32::Foundation::{
            CloseHandle, ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, GetLastError, STILL_ACTIVE,
        };
        use windows_sys::Win32::System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            TerminateProcess,
        };
        let access = match signal {
            0 => PROCESS_QUERY_LIMITED_INFORMATION,
            2 | 3 | 9 | 15 => PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
            _ => return Err("ENOSYS"),
        };
        if pid <= 0 {
            return Err("ESRCH");
        }
        let handle = unsafe { OpenProcess(access, FALSE, pid as u32) };
        if handle.is_null() {
            return Err(match unsafe { GetLastError() } {
                ERROR_INVALID_PARAMETER => "ESRCH",
                ERROR_ACCESS_DENIED => "EPERM",
                _ => "EIO",
            });
        }
        // A process that has exited stays openable while anyone holds a handle to it.
        let mut code = 0u32;
        let answer = if unsafe { GetExitCodeProcess(handle, &mut code) } == FALSE {
            Err("EIO")
        } else if code != STILL_ACTIVE as u32 {
            Err("ESRCH")
        } else if signal == 0 {
            Ok(())
        } else if unsafe { TerminateProcess(handle, 1) } == FALSE {
            Err("EPERM")
        } else {
            Ok(())
        };
        unsafe { CloseHandle(handle) };
        answer
    }
}

#[cfg(not(any(all(unix, feature = "libc"), windows)))]
mod platform {
    pub const TABLE: &[(&str, i32)] = &[
        ("SIGHUP", 1),
        ("SIGINT", 2),
        ("SIGQUIT", 3),
        ("SIGILL", 4),
        ("SIGABRT", 6),
        ("SIGFPE", 8),
        ("SIGKILL", 9),
        ("SIGSEGV", 11),
        ("SIGTERM", 15),
    ];
    pub fn install(_signal: i32) -> Result<(), String> {
        Ok(())
    }
    pub fn restore(_signal: i32) {}
    pub fn send(_pid: i32, _signal: i32) -> Result<(), &'static str> {
        Err("ENOSYS")
    }
}
