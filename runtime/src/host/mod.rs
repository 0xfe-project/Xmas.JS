//! Host capabilities: fs, net, timer, console, env, module.
//!
//! The engine layer and modules only go through here; they no longer touch tokio, and business code no longer calls std::fs directly.
//! Everything is single-threaded (Rc), just like a tachyon realm: one thread, one world.
//! No trait objects: to swap implementations, replace the whole Host; swapping in a fake one in tests follows the same path.

pub mod bridge;
pub mod clock;
pub mod console;
pub mod env;
pub mod exec;
pub mod fs;
pub mod http;
pub mod modules;
pub mod net;
pub mod pending;
pub mod pty;
pub mod server;
pub mod signal;
pub mod timer;
pub mod tls;
pub mod websocket;

pub use bridge::Bridge;
pub use clock::{CancelHandle, Clock};
pub use console::{Console, Level};
pub use env::Env;
pub use fs::{DirItem, Fs, Meta};
pub use modules::{Loader, Module, Modules};
pub use net::Net;
pub use pending::{Deliver, Job, Letter, Mailbox, Payload, Pending, Reply, Settle};
pub use server::Server;
pub use signal::Signals;
pub use timer::{PromiseSlot, TimerCallback, TimerId, Timers, sleep};

use tachyon::engine::api::core::{Host as EngineHostTrait, Stream};

/// A set of host capabilities. One per thread in the whole process, tied to the realm.
pub struct Host {
    pub clock: Clock,
    pub console: Console,
    pub env: Env,
    pub fs: Fs,
    pub net: Net,
    pub timers: Timers,
    pub modules: Modules,
    /// The return channel for host async work; fs and future crypto go through it.
    pub pending: Pending,
    /// Which realms exist and which of them is being evaluated; the interrupt reads it.
    pub realms: crate::modules::realm::Realms,
    /// The realm's own async work (connections, accept loops) and the events it posts for the
    /// loop to answer. Realm-thread-local, like everything else here.
    pub bridge: Bridge,
    /// The process signals this realm listens to, and the ones that arrived for it.
    pub signals: Signals,
}

impl Default for Host {
    fn default() -> Self {
        Self::new()
    }
}

impl Host {
    pub fn new() -> Self {
        Self::with_console(Console::stdout())
    }

    /// console is captured into memory; tests and benchmarks use this.
    pub fn capture() -> Self {
        Self::with_console(Console::capture())
    }

    pub fn with_console(console: Console) -> Self {
        let pending = Pending::new();
        Host {
            clock: Clock::new(),
            console,
            env: Env::snapshot(),
            fs: Fs,
            net: Net,
            timers: Timers::new(),
            modules: Modules::new(),
            signals: Signals::new(pending.waker()),
            pending,
            realms: crate::modules::realm::Realms::default(),
            bridge: Bridge::new(),
        }
    }

    /// The side given to the engine.
    pub fn engine(&self) -> Engine {
        Engine {
            clock: self.clock.clone(),
            console: self.console.clone(),
            realms: self.realms.clone(),
        }
    }
}

/// The host as seen by the engine: only interrupt and write are overridden; everything else uses the default implementation.
pub struct Engine {
    clock: Clock,
    console: Console,
    realms: crate::modules::realm::Realms,
}

impl EngineHostTrait for Engine {
    /// A timeout, an external stop request, or a realm killed under its own run. The last one is
    /// what makes `realm.kill()` stop a loop that is already spinning: the flag is in Rust, so it
    /// is set whatever JS is doing.
    fn interrupt(&mut self) -> bool {
        self.realms.interrupted() || self.clock.stop_requested()
    }

    /// The engine's own output (such as qjs's print) goes to our console, and tests can intercept it.
    fn write(&mut self, stream: Stream, text: &[u8]) {
        self.console.raw(stream, text);
    }
}

/// Shared I/O workers. Realm values never enter these Send tasks.
pub(crate) fn io_runtime() -> &'static tokio::runtime::Runtime {
    static IO: std::sync::LazyLock<tokio::runtime::Runtime> = std::sync::LazyLock::new(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("start Tokio I/O workers")
    });
    &IO
}

/// Poll a local future while shared workers drive I/O. Unlike Runtime::block_on,
/// this does not start a nested runtime inside an embedding application's runtime.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    let _entered = io_runtime().enter();
    futures_lite::future::block_on(future)
}

pub(crate) async fn unblock<F, T>(work: F) -> T
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    io_runtime()
        .spawn_blocking(work)
        .await
        .expect("blocking host task failed")
}
