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
