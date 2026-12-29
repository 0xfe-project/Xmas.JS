pub mod cjs;
pub mod pack;
#[cfg(feature = "compile")]
pub mod bundle;
#[cfg(feature = "compile")]
pub mod bundle_assets;
pub mod compile;
pub mod compile_cache;
pub mod deps;
pub mod driver;
pub mod entry;
pub mod host;
pub mod meta;
pub mod modules;
pub mod package;
pub mod paths;
pub mod vfs;
pub mod remote;
pub mod resolve;
#[cfg(feature = "compile")]
pub mod stubs;
pub mod testkit;
pub mod testrun;

/// Unified Xmas.JS runtime host shared by both interpreter mode (`xmas run`) and
/// linkerless AOT mode (`xmas-stub`).
///
/// Initializes the Tachyon `Runtime`, installs all `xmas:*` / `node:*` built-in
/// modules, wires the host `ModuleLoader`, and drives the `tokio::task::LocalSet`
/// event loop + Tachyon microtask queue.
pub struct XmasRuntime {
    driver: driver::Driver,
}

impl XmasRuntime {
    /// Creates a new Xmas.JS runtime with all enabled built-in modules and the host `ModuleLoader`.
    pub fn new() -> Result<Self, String> {
        let driver = entry::realm(host::Host::new(), "")?;
        Ok(Self { driver })
    }

    /// Borrows the underlying `Driver`.
    pub fn driver(&self) -> &driver::Driver {
        &self.driver
    }

    /// Mutably borrows the underlying `Driver`.
    pub fn driver_mut(&mut self) -> &mut driver::Driver {
        &mut self.driver
    }

    /// Borrows the underlying Tachyon `Runtime`.
    pub fn tachyon_runtime(&self) -> &tachyon::engine::api::core::Runtime {
        self.driver.runtime()
    }

    /// Executes a linkerless `Tachyon Image v1` byte buffer inside this initialized
    /// runtime and drains the `tokio::task::LocalSet` event loop until idle.
    pub fn run_aot_image(&mut self, image: &[u8]) -> Result<i32, String> {
        let (rc, _mapped) = tachyon_abi::run_image_with_runtime(image, self.driver.runtime())?;
        self.driver.run_until_idle_blocking()?;
        Ok(rc)
    }

    /// Loads the embedded `Tachyon Image v1` from the current executable's EOF
    /// trailer (`TACHEND1`), runs it inside this initialized runtime, and drains
    /// the event loop until idle.
    pub fn run_embedded_aot_image(&mut self) -> Result<i32, String> {
        let (rc, _mapped) = tachyon_abi::load_and_run_image_with_runtime(self.driver.runtime())?;
        self.driver.run_until_idle_blocking()?;
        Ok(rc)
    }
}

/// Rolldown owns its runtime. Keep its synchronous entry off an embedding runtime.
#[cfg(feature = "compile")]
pub fn run_bundle(options: &bundle::Options) -> Result<bundle::Output, String> {
    if tokio::runtime::Handle::try_current().is_err() {
        return bundle::bundle(options);
    }
    std::thread::scope(|scope| {
        scope.spawn(|| bundle::bundle(options)).join()
            .map_err(|_| "bundle worker panicked".to_owned())?
    })
}
