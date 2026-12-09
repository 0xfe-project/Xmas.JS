//! Serve a module as an app.
//!
//! Every worker builds its own realm, installs the modules, evaluates the entry on it and resolves
//! the fetch handler from what the entry exported. This is where "app.fetch" and serve() meet: the
//! entry either exports a fetch handler or calls serve() from xmas:server, and either way a request
//! ends up in the same place.
//!
//! Imports inside the entry and inside everything it reaches are resolved against the file that
//! wrote them (crate::resolve) and loaded from disk once per realm. See docs/modules.md.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use quickjs_oxide::engine::api::core::Value;

use crate::driver::Driver;
use crate::host::{Host, Loader};
use crate::host::Server;
use crate::modules::server::serve;

/// Serve the module at path on addr, with one realm per worker.
pub fn serve_app(addr: &str, workers: usize, entry: &Path) -> Result<Server, String> {
    let path = entry.to_path_buf();
    crate::compile_cache::set_entry(&path);
    let addr = addr.to_owned();

    let listen = addr.clone();
    serve(&addr, workers, move |_index| {
        let mut driver = build(&listen)?;
        let namespace = evaluate_file(&mut driver, &path)?;
        resolve_handler(&mut driver, namespace)?;
        Ok(Rc::new(RefCell::new(driver)))
    })
}

/// Run the module at path as a program: evaluate it, then keep the realm alive until nothing is
/// pending (timers, I/O). `process.argv` is the real command line, so `xmas main.ts --port 1`
/// sees [xmas, main.ts, --port, 1].
pub fn run_file(path: &Path) -> Result<(), String> {
    run_file_with_preloads(path, &[], None)
}

/// Run the module at `path` after evaluating `preloads` in order. When `script_args` is given,
/// `process.argv` is set to `[execPath, ...script_args]` so launcher flags such as `--preload` are
/// excluded from the target program's arguments.
pub fn run_file_with_preloads(
    path: &Path,
    preloads: &[PathBuf],
    script_args: Option<&[String]>,
) -> Result<(), String> {
    let _ = run_file_with_preloads_exit(path, preloads, script_args)?;
    Ok(())
}

/// Like [`run_file_with_preloads`], returning the `process.exitCode` (0 when unset).
pub fn run_file_with_preloads_exit(
    path: &Path,
    preloads: &[PathBuf],
    script_args: Option<&[String]>,
) -> Result<i32, String> {
    // The compile cache lives by the entry, not by whichever preload happens to load first.
    crate::compile_cache::set_entry(&crate::paths::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()));
    let host = Host::new();
    if let Some(args) = script_args {
        let exe = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| std::env::args().next().unwrap_or_else(|| "xmas".to_string()));
        let mut argv = Vec::with_capacity(1 + args.len());
        argv.push(exe);
        argv.extend_from_slice(args);
        host.env.set_args(argv);
    }
    let mut driver = realm(host, "")?;
    for preload in preloads {
        let preload_path = crate::paths::canonicalize(preload)
            .map_err(|error| format!("--preload {}: {error}", preload.display()))?;
        evaluate_file(&mut driver, &preload_path)?;
    }
    let path = crate::paths::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))?;
    evaluate_file(&mut driver, &path)?;
    finish_driver(&mut driver)
}

/// Evaluate an inline script string (`xmas -e "..." [args...]`) rooted at the current working
/// directory, with `process.argv` set to `[execPath, ...script_args]`.
pub fn run_eval(code: &str, script_args: &[String]) -> Result<(), String> {
    run_eval_with_preloads(code, &[], script_args)
}

pub fn run_eval_with_preloads(
    code: &str,
    preloads: &[PathBuf],
    script_args: &[String],
) -> Result<(), String> {
    let _ = run_eval_with_preloads_exit(code, preloads, script_args)?;
    Ok(())
}

/// Like [`run_eval_with_preloads`], returning the `process.exitCode` (0 when unset).
pub fn run_eval_with_preloads_exit(
    code: &str,
    preloads: &[PathBuf],
    script_args: &[String],
) -> Result<i32, String> {
    let host = Host::new();
    let exe = std::env::current_exe()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|_| std::env::args().next().unwrap_or_else(|| "xmas".to_string()));
    let mut argv = Vec::with_capacity(1 + script_args.len());
    argv.push(exe);
    argv.extend_from_slice(script_args);
    host.env.set_args(argv);

    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let cwd = crate::paths::canonicalize(&cwd).unwrap_or(cwd);
    let virtual_path = cwd.join("[eval].ts");
    crate::compile_cache::set_entry(&virtual_path);
    let name = crate::paths::specifier(&virtual_path);

    let mut driver = realm(host, "")?;
    for preload in preloads {
        let preload_path = crate::paths::canonicalize(preload)
            .map_err(|error| format!("--preload {}: {error}", preload.display()))?;
        evaluate_file(&mut driver, &preload_path)?;
    }
    evaluate_named(&mut driver, &name, code)?;
    finish_driver(&mut driver)
}

/// Run `source` as the program's entry module under the name `path`, which need not exist: a
/// single-file executable runs its bundle from memory this way (crate::pack). `import.meta.url`,
/// `import.meta.filename` and the module's name in a stack trace are `path`; relative imports, if
/// the bundle has any left, resolve against its directory. `process.argv` is
/// `[execPath, ...script_args]`.
pub fn run_source_exit(path: &Path, source: &str, script_args: &[String]) -> Result<i32, String> {
    let name = crate::paths::specifier(path);
    let host = Host::new();
    let exe = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| std::env::args().next().unwrap_or_else(|| "xmas".to_string()));
    let mut argv = Vec::with_capacity(1 + script_args.len());
    argv.push(exe);
    argv.extend_from_slice(script_args);
    host.env.set_args(argv);
    let mut driver = realm(host, "")?;
    evaluate_named(&mut driver, &name, source)?;
    finish_driver(&mut driver)
}

fn finish_driver(driver: &mut Driver) -> Result<i32, String> {
    use std::time::Instant;
    loop {
        let slice = driver.slice()?;
        let pending = driver
            .runtime()
            .is_job_pending()
            .map_err(|error| format!("{error}"))?;
        if pending || slice.jobs > 0 || slice.timers > 0 || slice.settled > 0 || slice.woken > 0 {
            continue;
        }
        let (rejected, dispatched) = driver.dispatch_rejections()?;
        if !rejected.is_empty() {
            return Err(rejected.join("\n"));
        }
        if dispatched {
            continue;
        }
        let deadline = driver.host.timers.next_deadline();
        let until = |when: Option<Instant>| async move {
            match when {
                Some(when) => {
                    let wait = when.saturating_duration_since(Instant::now());
                    if !wait.is_zero() {
                        smol::Timer::after(wait).await;
                    }
                }
                None => std::future::pending::<()>().await,
            }
        };
        if driver.host.bridge.has_work() {
            let bridge = &driver.host.bridge;
            let host_pending = &driver.host.pending;
            smol::block_on(futures_lite::future::or(
                bridge.wait(host_pending),
                until(deadline),
            ));
        } else if driver.host.timers.has_ref() {
            if let Some(when) = deadline {
                let wait = when.saturating_duration_since(Instant::now());
                if !wait.is_zero() {
                    let host_pending = driver.host.pending.clone();
                    smol::block_on(futures_lite::future::or(
                        async move {
                            smol::Timer::after(wait).await;
                        },
                        async move { host_pending.wait().await },
                    ));
                }
            }
        } else if driver.host.pending.outstanding() > 0 {
            match deadline {
                None => driver.host.pending.wait_blocking(),
                Some(_) => {
                    let host_pending = driver.host.pending.clone();
                    smol::block_on(futures_lite::future::or(
                        async move { host_pending.wait().await },
                        until(deadline),
                    ));
                }
            }
        } else {
            break;
        }
    }
    let code = driver.eval_number(
        "typeof globalThis.__process_finish === 'function' ? globalThis.__process_finish() : 0",
    )?;
    if code.is_finite() {
        Ok(code as i32)
    } else {
        Ok(0)
    }
}

/// One realm, with the modules installed and nothing else.
fn build(addr: &str) -> Result<Driver, String> {
    realm(Host::new(), addr)
}

/// One realm, with the modules installed, the loader in place and the address recorded.
///
/// Public so a test or an example can boot a realm from a module the way a worker does, instead of
/// evaluating a script that has no imports.
pub fn realm(host: Host, addr: &str) -> Result<Driver, String> {
    let mut driver = Driver::new(host).map_err(|error| format!("build realm: {error}"))?;
    let modules = driver.host.modules.clone();
    // The environment the realm was built with, which is what `import.meta.env` answers from. The
    // snapshot is taken once at startup and made into one frozen object here, so every module
    // sees the same object -- and no module's text has the environment written into it.
    let env = modules.set_env(driver.host.env.all());
    let env = driver
        .eval(&env)
        .map_err(|error| format!("import.meta.env: {error}"))?;
    modules.set_env_object(env);
    driver
        .runtime()
        .set_module_loader(Loader::new(modules))
        .map_err(|error| format!("install loader: {error}"))?;
    crate::modules::install(&mut driver)?;
    // Where this realm is reachable, so an entry that calls serve({ port }) can be told when it
    // asked for a different one than the listener actually has.
    let quoted = format!(
        "globalThis.__serve_addr = '{}';",
        addr.replace('\\', "\\\\").replace('\'', "\\'")
    );
    driver.eval(&quoted)?;
    install_resolve(&mut driver)?;
    Ok(driver)
}

/// `globalThis.__xmas_resolve(url, specifier)`: [`resolve_meta`] as a global.
///
/// `import.meta.resolve` itself is a function on each module's `import.meta` now
/// (crate::host::modules::resolver); this name stays for code that was compiled when the call was
/// spelled this way.
fn install_resolve(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    driver
        .context()
        .define_function(
            &global,
            "__xmas_resolve",
            2,
            |_scope: &mut quickjs_oxide::engine::api::core::Scope<'_>,
             referrer: String,
             specifier: String|
             -> Result<String, quickjs_oxide::engine::api::core::RuntimeError> {
                resolve_meta(&referrer, &specifier)
                    .map_err(quickjs_oxide::engine::api::core::RuntimeError::Internal)
            },
        )
        .map_err(|error| format!("install import.meta.resolve: {error}"))?;
    Ok(())
}

/// `import.meta.resolve(specifier)` in the module at `referrer` (its URL, as `import.meta.url`
/// says it).
///
/// The answer is the same kind of name the loader uses: a `file://` URL for a file, the URL
/// itself for a remote module. That is what `import.meta.url` says too, so resolving 'x' against
/// a module and reading its url agree.
pub fn resolve_meta(referrer: &str, specifier: &str) -> Result<String, String> {
    // Resolution works in paths, so a file: URL comes back to a path first. A remote referrer is
    // left alone -- resolve already joins URLs.
    let referrer = match crate::paths::path_of_file_url(referrer) {
        Some(path) if !crate::resolve::is_remote(referrer) => path.into_owned(),
        _ => referrer.to_owned(),
    };
    crate::resolve::resolve(&referrer, specifier)
        .map(|found| crate::meta::url_of(&found))
        .map_err(|reason| format!("import.meta.resolve: {reason}"))
}

/// Read, compile and run the module at a path, and hand back its namespace.
///
/// This is the real loader: imports inside it are resolved against the file that wrote them, and a
/// bare specifier nobody installed asks the package manager for the package. Exported so that a test
/// (and a future `xmas <file>`) runs a module the way the server runs its entry.
pub fn evaluate_file(driver: &mut Driver, path: &Path) -> Result<Value, String> {
    let source =
        crate::vfs::fs_read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
    evaluate(driver, path, &source)
}

/// Compile the entry, run it, and hand back its namespace.
///
/// execute_module's return value cannot be read for exported names, so a bootstrap module imports
/// the namespace onto the global object and the entry is evaluated as part of that import.
fn evaluate(driver: &mut Driver, path: &Path, source: &str) -> Result<Value, String> {
    evaluate_named(driver, &specifier(path)?, source)
}

/// Compile and run a module under an explicit name, and hand back its namespace.
///
/// The realm has to have a loader, because that is what resolves the module's imports: see "realm".
pub fn evaluate_named(driver: &mut Driver, name: &str, source: &str) -> Result<Value, String> {
    // Before anything is compiled: a module's `import.meta.main` is worked out when it is loaded,
    // once.
    driver.host.modules.set_main(name);
    // Compiling the entry into this realm's table is the point: the bootstrap's import then reads it
    // from there, so the file is read and compiled once.
    // The compiler's own message already starts with the path and the position.
    driver.host.modules.load(name, name, source)?;
    let context = driver.context();
    // Compiling the entry here would put its record in the engine's module table without its
    // requests resolved — the engine resolves a module's imports when it creates the record, and a
    // record that already exists is handed back as it is. So the entry is compiled once, by the
    // bootstrap's import below, which is the path that resolves what it imports.
    let quoted = serde_json::to_string(name).map_err(|error| error.to_string())?;
    let bootstrap = format!("import * as ns from {quoted}; globalThis.__xmas_entry = ns;");
    let bytecode = context
        .compile_module_with_filename(&bootstrap, "xmas:entry")
        .map_err(|error| format!("xmas:entry: {error}"))?;
    // A failed import linking is thrown, and a thrown value carries its own message; the engine's own
    // Display for one is only "JavaScript exception", which says nothing about which import failed.
    let executed = context.execute_module(&bytecode);
    if let Err(error) = executed {
        return Err(format!("{name}: {}", driver.render(error)));
    }

    // Module evaluation is promise-driven, so a throw at the top level of the entry arrives as a
    // rejected promise rather than an error above. Drain the jobs it queued and report it here:
    // otherwise the entry merely looks handler-less and the reason it failed is lost.
    driver.slice()?;
    let (mut rejections, _dispatched) = driver.dispatch_rejections()?;
    if !rejections.is_empty() {
        let reason = rejections.remove(0);
        return Err(format!(
            "{name}: the entry threw while it was evaluated: {reason}"
        ));
    }

    driver.eval("globalThis.__xmas_entry")
}

/// Hand the namespace to the server prelude, which resolves the handler out of it.
pub fn resolve_handler(driver: &mut Driver, namespace: Value) -> Result<(), String> {
    let resolve = driver
        .context()
        .eval("__serve_entry")
        .map_err(|error| format!("__serve_entry: {error}"))?;
    let Value::Object(object) = &resolve else {
        return Err("__serve_entry is not a function".into());
    };
    let callable = driver
        .context()
        .as_callable(object)
        .map_err(|error| format!("__serve_entry: {error}"))?
        .ok_or("__serve_entry is not a function")?;
    let called = driver.context().call(&callable, Value::Undefined, &[namespace]);
    match called {
        Ok(_) => Ok(()),
        // What a handler-less entry says is the useful part, so keep the engine's rendering of it.
        Err(error) => Err(driver.render(error)),
    }
}

/// The entry's own path, as the module specifier it is registered under. Forward slashes only: a
/// specifier is a string in JS, and a backslash there is an escape.
pub(crate) fn specifier(path: &Path) -> Result<String, String> {
    let absolute = crate::paths::canonicalize(path)
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let text = crate::paths::specifier(&absolute);
    if text.contains('\'') {
        return Err(format!("the entry path must not contain a quote: {text}"));
    }
    Ok(text)
}
