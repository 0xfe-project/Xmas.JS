pub mod bundle;
pub mod cjs;
pub mod compile;
pub mod compile_cache;
pub mod deps;
pub mod driver;
pub mod entry;
pub mod hmr;
pub mod host;
pub mod meta;
pub mod modules;
pub mod pack;
pub mod package;
pub mod paths;
pub mod remote;
pub mod resolve;
pub mod testkit;
pub mod testrun;
pub mod vfs;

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

    /// Creates a runtime for a standalone compiled executable (`xmas-stub`) with
    /// `process.argv` laid out as `[execPath, entry, ...userArgs]` so `process.argv.slice(2)`
    /// matches `xmas run` / Node / Bun.
    pub fn new_standalone() -> Result<Self, String> {
        let host = host::Host::new();
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| std::env::args().next().unwrap_or_else(|| "xmas".to_owned()));
        let mut argv = Vec::new();
        argv.push(exe.clone());
        argv.push(format!("{exe}.xmasfs/<aot-entry>"));
        argv.extend(std::env::args().skip(1));
        host.env.set_args(argv);
        let driver = entry::realm(host, "")?;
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
    /// trailer (`TACHEND1`), mounts any companion embedded VFS (`XMASPK3`) placed
    /// immediately before the image, wires 3-tier dynamic `import()` aliases,
    /// runs the image inside this initialized runtime, and drains the event loop.
    pub fn run_embedded_aot_image(&mut self) -> Result<i32, String> {
        self.mount_embedded_aot_vfs()?;
        let (rc, _mapped) = tachyon_abi::load_and_run_image_with_runtime(self.driver.runtime())?;
        self.driver.run_until_idle_blocking()?;
        if rc != 0 {
            return Ok(rc);
        }
        let exit_code = self
            .driver
            .eval_number("typeof globalThis.__process_finish === 'function' ? globalThis.__process_finish() : 0")
            .unwrap_or(0.0);
        if exit_code.is_finite() {
            Ok(exit_code as i32)
        } else {
            Ok(0)
        }
    }

    fn mount_embedded_aot_vfs(&mut self) -> Result<(), String> {
        use std::io::{Read, Seek, SeekFrom};
        let Ok(exe) = std::env::current_exe() else {
            return Ok(());
        };
        let Ok(mut f) = std::fs::File::open(&exe) else {
            return Ok(());
        };
        let Ok(meta) = f.metadata() else {
            return Ok(());
        };
        let size = meta.len();
        if size < 16 {
            return Ok(());
        }
        let mut trailer = [0u8; 16];
        if f.seek(SeekFrom::Start(size - 16)).is_err() || f.read_exact(&mut trailer).is_err() {
            return Ok(());
        }
        if &trailer[8..16] != b"TACHEND1" {
            return Ok(());
        }
        let img_len = u64::from_le_bytes(trailer[0..8].try_into().unwrap());
        let Some(img_start) = (size - 16).checked_sub(img_len) else {
            return Ok(());
        };
        let Ok(Some((pack::Kind::Current, vfs_start, _vfs_len))) =
            pack::read_trailer_before(&exe, img_start)
        else {
            return Ok(());
        };
        compile_cache::disable();
        let vfs = pack::mount(&exe, vfs_start)?;
        let root = vfs.root();
        let entry_path = vfs.entry();
        let entry_spec = paths::specifier(&entry_path);
        let modules = self.driver.host.modules.clone();
        modules.set_main(&entry_spec);
        modules.alias("<aot-entry>", "__xmas_entry__", &entry_spec);

        let manifest_path = root.join(".xmas-aot-manifest.json");
        if let Ok(text) = vfs::fs_read_to_string(&manifest_path) {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(aliases) = json.get("aliases").and_then(|v| v.as_object()) {
                    for (ref_rel, map_val) in aliases {
                        let referrer = if ref_rel == "<aot-entry>" {
                            "<aot-entry>".to_owned()
                        } else {
                            paths::specifier(&root.join(ref_rel))
                        };
                        if let Some(map) = map_val.as_object() {
                            for (spec, tgt_val) in map {
                                if let Some(tgt_rel) = tgt_val.as_str() {
                                    let target = paths::specifier(&root.join(tgt_rel));
                                    modules.alias(&referrer, spec, &target);
                                }
                            }
                        }
                    }
                }
                if let Some(chunks) = json.get("dynamic_chunks").and_then(|v| v.as_object()) {
                    for (spec, tgt_val) in chunks {
                        if let Some(tgt_rel) = tgt_val.as_str() {
                            let target = paths::specifier(&root.join(tgt_rel));
                            modules.alias("<aot-entry>", spec, &target);
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
