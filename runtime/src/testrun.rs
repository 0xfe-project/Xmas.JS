//! `xmas test`: find the test files, and run each in a realm of its own.
//!
//! A realm per file keeps one file's globals, mocks and module state out of the next. The
//! framework itself is js/test.js (see modules::testing); this side loads a file, starts the run
//! it collected and reads the summary the framework leaves behind.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::host::Host;

const WORKER_RESULT_PREFIX: &str = "__XMAS_TEST_RESULT_JSON__:";

#[derive(Clone, Debug)]
pub struct Options {
    pub timeout_ms: u64,
    pub bail: bool,
    pub name_pattern: Option<String>,
    /// Modules loaded into every file's realm before the file itself, in order (`--preload`, as in
    /// `bun test`): a fixture, a global hook, a polyfill. `run` takes relative paths from its root;
    /// `run_file` from the current directory.
    pub preload: Vec<PathBuf>,
    /// Number of worker subprocesses to use (`0` selects automatically up to 4; `1` runs inline).
    pub concurrency: usize,
    /// Binary path used to spawn isolated test-file workers when running multiple files in parallel.
    pub parallel_exe: Option<PathBuf>,
    /// Internal single-file worker mode (invoked by the parent runner with an exact file path).
    pub worker: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            timeout_ms: 5000,
            bail: false,
            name_pattern: None,
            preload: Vec::new(),
            concurrency: 0,
            parallel_exe: None,
            worker: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FileResult {
    pub pass: u64,
    pub fail: u64,
    pub skip: u64,
    pub todo: u64,
    pub expects: u64,
    /// The file could not be loaded, or the run never finished.
    pub error: Option<String>,
}

const SUFFIXES: [&str; 8] = ["ts", "tsx", "js", "jsx", "mjs", "mts", "cjs", "cts"];

fn is_test_file(name: &str) -> bool {
    let Some((stem, extension)) = name.rsplit_once('.') else { return false };
    SUFFIXES.contains(&extension)
        && ["test", "spec"].iter().any(|word| {
            stem.ends_with(&format!(".{word}")) || stem.ends_with(&format!("_{word}"))
        })
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if name.starts_with('.') || name == "node_modules" || name == "target" {
                continue;
            }
            walk(&path, out);
        } else if is_test_file(&name) {
            out.push(path);
        }
    }
}

/// The test files under root. Filters are substrings of the path; a filter that names a file is
/// taken as that file, whatever it is called.
pub fn find_tests(root: &Path, filters: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk(root, &mut found);
    found.sort();
    if filters.is_empty() {
        return found;
    }
    let mut chosen: Vec<PathBuf> = found
        .into_iter()
        .filter(|path| {
            let shown = path.strip_prefix(root).unwrap_or(path).to_string_lossy().into_owned();
            filters.iter().any(|filter| shown.contains(filter.trim_start_matches("./")))
        })
        .collect();
    for filter in filters {
        let direct = root.join(filter);
        if direct.is_file() && !chosen.contains(&direct) {
            chosen.push(direct);
        }
    }
    chosen
}

/// Run one file. Everything it prints goes to host's console.
pub fn run_file(path: &Path, options: &Options, host: Host) -> FileResult {
    match try_run(path, options, host) {
        Ok(result) => result,
        Err(error) => FileResult { error: Some(error), ..FileResult::default() },
    }
}

fn try_run(path: &Path, options: &Options, host: Host) -> Result<FileResult, String> {
    let absolute = crate::paths::canonicalize(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let mut driver = crate::entry::realm(host, "")?;
    crate::modules::testing::install(&mut driver)?;
    driver.eval("__xmas_test_globals()")?;
    for preload in &options.preload {
        let preload = std::fs::canonicalize(preload)
            .map_err(|error| format!("--preload {}: {error}", preload.display()))?;
        load(&mut driver, &preload, options)?;
    }
    load(&mut driver, &absolute, options)?;
    let settings = serde_json::json!({
        "timeout": options.timeout_ms,
        "bail": options.bail,
        "pattern": options.name_pattern,
    });
    let quoted = serde_json::to_string(&settings.to_string()).map_err(|error| error.to_string())?;
    driver.eval(&format!("__xmas_test_start({quoted})"))?;
    turn_until(&mut driver, |driver| {
        let value = driver.eval("globalThis.__xmas_test_result")?;
        Ok(crate::testkit::text_of(&value).is_some())
    })?;
    let value = driver.eval("globalThis.__xmas_test_result")?;
    let Some(text) = crate::testkit::text_of(&value) else {
        return Err("the tests did not finish: something never settled".into());
    };
    let summary: serde_json::Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    if let Some(error) = summary.get("error").and_then(|e| e.as_str()) {
        return Err(error.to_string());
    }
    let count = |key: &str| summary.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
    Ok(FileResult {
        pass: count("pass"),
        fail: count("fail"),
        skip: count("skip"),
        todo: count("todo"),
        expects: count("expects"),
        error: None,
    })
}

/// Evaluate one module into the file's realm and wait for its body to finish, top-level await
/// included: the test file itself, or a module `--preload` names ahead of it.
fn load(driver: &mut crate::driver::Driver, path: &Path, options: &Options) -> Result<(), String> {
    // Each module run here sets it once its own evaluation has settled; a preload's must not read
    // as the next module's.
    driver.eval("globalThis.__xmas_entry = undefined")?;
    crate::entry::evaluate_file(driver, path)?;
    // evaluate_file turns the loop once. A file with a top-level await -- a realm evaluated at the
    // top, a fixture read from disk -- is still part-way through its body then, and the tests it
    // declares after the await do not exist yet: starting the run here would run none of them, and
    // leave the rest of the body running under a run that has already reported.
    //
    // Bounded by the per-test timeout: no test is running yet to carry one, and a top-level await on
    // something that never comes while an interval keeps the loop busy would otherwise hold the run
    // for good.
    let loading = std::time::Instant::now() + std::time::Duration::from_millis(options.timeout_ms);
    let loaded = turn_until(driver, |driver| {
        if entry_loaded(driver)? {
            return Ok(true);
        }
        if std::time::Instant::now() >= loading {
            return Err(format!(
                "{}: the file did not finish loading within {}ms: its top-level await is still waiting",
                path.display(),
                options.timeout_ms
            ));
        }
        Ok(false)
    })?;
    if !loaded {
        return Err(format!(
            "{}: the file never finished loading: its top-level await never settled",
            path.display()
        ));
    }
    Ok(())
}

/// Find and run the tests under root, printing a report. True when nothing failed.
pub fn run(root: &Path, filters: &[String], options: &Options) -> bool {
    if options.worker && filters.len() == 1 {
        let candidate = Path::new(&filters[0]);
        let path = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            root.join(candidate)
        };
        let result = run_file(&path, options, Host::new());
        let json = serde_json::json!({
            "pass": result.pass,
            "fail": result.fail,
            "skip": result.skip,
            "todo": result.todo,
            "expects": result.expects,
            "error": result.error,
        });
        println!("{WORKER_RESULT_PREFIX}{json}");
        return result.fail == 0 && result.error.is_none();
    }

    let files = find_tests(root, filters);
    if files.is_empty() {
        eprintln!("xmas test: no test files found");
        return false;
    }
    // Taken from root once: a test file that changes directory must not move the next one's preload.
    let mut options = options.clone();
    for preload in &mut options.preload {
        let path = root.join(&*preload);
        if !path.is_file() {
            eprintln!("xmas test: --preload {}: no such file", preload.display());
            return false;
        }
        *preload = path;
    }
    let options = &options;
    let started = Instant::now();
    let workers = if options.concurrency == 0 {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2)
            .clamp(1, 4)
    } else {
        options.concurrency
    };

    let (total, broken) = if workers > 1 && files.len() > 1 && !options.worker {
        if let Some(exe) = options.parallel_exe.as_deref() {
            run_parallel(root, &files, options, exe, workers.min(files.len()))
        } else {
            run_serial(root, &files, options)
        }
    } else {
        run_serial(root, &files, options)
    };
    println!();
    println!(" {} pass", total.pass);
    if total.skip > 0 { println!(" {} skip", total.skip); }
    if total.todo > 0 { println!(" {} todo", total.todo); }
    println!(" {} fail", total.fail + broken);
    println!(" {} expect() calls", total.expects);
    println!(
        "Ran {} tests across {} files. [{:.2}s]",
        total.pass + total.fail + total.skip + total.todo,
        files.len(),
        started.elapsed().as_secs_f64()
    );
    total.fail == 0 && broken == 0
}

fn run_serial(root: &Path, files: &[PathBuf], options: &Options) -> (FileResult, u64) {
    let mut total = FileResult::default();
    let mut broken = 0u64;
    for path in files {
        println!("\n{}:", path.strip_prefix(root).unwrap_or(path).display());
        let result = run_file(path, options, Host::new());
        if let Some(error) = &result.error {
            println!("error: {error}");
            broken += 1;
        }
        total.pass += result.pass;
        total.fail += result.fail;
        total.skip += result.skip;
        total.todo += result.todo;
        total.expects += result.expects;
        if options.bail && (result.fail > 0 || result.error.is_some()) {
            break;
        }
    }
    (total, broken)
}

#[cfg(windows)]
fn clear_stdio_inheritance() {
    use std::ffi::c_void;

    const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
    const STD_OUTPUT_HANDLE: u32 = 0xFFFF_FFF5;
    const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4;
    const HANDLE_FLAG_INHERIT: u32 = 0x0000_0001;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn SetHandleInformation(object: *mut c_void, mask: u32, flags: u32) -> i32;
    }

    let invalid = std::ptr::without_provenance_mut::<c_void>(usize::MAX);
    for std_handle in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        let handle = unsafe { GetStdHandle(std_handle) };
        if !handle.is_null() && handle != invalid {
            unsafe {
                SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
}

fn run_parallel(
    root: &Path,
    files: &[PathBuf],
    options: &Options,
    exe: &Path,
    workers: usize,
) -> (FileResult, u64) {
    #[cfg(windows)]
    clear_stdio_inheritance();

    let next = AtomicUsize::new(0);
    let bail_hit = AtomicBool::new(false);
    let out_lock = Mutex::new(());
    let totals = Mutex::new((FileResult::default(), 0u64));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if options.bail && bail_hit.load(Ordering::Acquire) {
                    break;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = files.get(index) else {
                    break;
                };
                let (stdout, stderr, result) = run_worker(root, path, options, exe);
                if options.bail && (result.fail > 0 || result.error.is_some()) {
                    bail_hit.store(true, Ordering::Release);
                }
                {
                    let _guard = out_lock.lock().unwrap_or_else(|e| e.into_inner());
                    println!("\n{}:", path.strip_prefix(root).unwrap_or(path).display());
                    if !stdout.is_empty() {
                        print!("{stdout}");
                        if !stdout.ends_with('\n') {
                            println!();
                        }
                    }
                    if !stderr.is_empty() {
                        eprint!("{stderr}");
                        if !stderr.ends_with('\n') {
                            eprintln!();
                        }
                    }
                    if let Some(error) = &result.error {
                        println!("error: {error}");
                    }
                }
                {
                    let mut acc = totals.lock().unwrap_or_else(|e| e.into_inner());
                    if result.error.is_some() {
                        acc.1 += 1;
                    }
                    acc.0.pass += result.pass;
                    acc.0.fail += result.fail;
                    acc.0.skip += result.skip;
                    acc.0.todo += result.todo;
                    acc.0.expects += result.expects;
                }
            });
        }
    });

    totals.into_inner().unwrap_or_else(|e| e.into_inner())
}

fn run_worker(root: &Path, path: &Path, options: &Options, exe: &Path) -> (String, String, FileResult) {
    let mut cmd = Command::new(exe);
    cmd.current_dir(root);
    for preload in &options.preload {
        cmd.arg("--preload").arg(preload);
    }
    cmd.arg("test")
        .arg("--worker")
        .arg("--timeout")
        .arg(options.timeout_ms.to_string());
    if options.bail {
        cmd.arg("--bail");
    }
    if let Some(pattern) = &options.name_pattern {
        cmd.arg("--test-name-pattern").arg(pattern);
    }
    let rel = path.strip_prefix(root).unwrap_or(path);
    cmd.arg(rel)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            return (
                String::new(),
                String::new(),
                FileResult {
                    error: Some(format!("failed to start test worker: {error}")),
                    ..FileResult::default()
                },
            );
        }
    };

    const PIPE_DRAIN_GRACE: Duration = Duration::from_millis(500);
    let stdout_buf = Arc::new(Mutex::new(Vec::new()));
    let stderr_buf = Arc::new(Mutex::new(Vec::new()));
    let done = Arc::new((Mutex::new(0u8), Condvar::new()));

    fn spawn_pipe_reader(
        reader: Option<impl Read + Send + 'static>,
        dest: Arc<Mutex<Vec<u8>>>,
        done: Arc<(Mutex<u8>, Condvar)>,
    ) {
        std::thread::spawn(move || {
            if let Some(mut reader) = reader {
                let mut chunk = [0u8; 8192];
                loop {
                    match reader.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            dest.lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .extend_from_slice(&chunk[..n]);
                        }
                    }
                }
            }
            let (lock, cv) = &*done;
            let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
            *count += 1;
            cv.notify_all();
        });
    }

    spawn_pipe_reader(child.stdout.take(), Arc::clone(&stdout_buf), Arc::clone(&done));
    spawn_pipe_reader(child.stderr.take(), Arc::clone(&stderr_buf), Arc::clone(&done));

    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => {
            return (
                String::new(),
                String::new(),
                FileResult {
                    error: Some(format!("failed to wait on test worker: {error}")),
                    ..FileResult::default()
                },
            );
        }
    };

    // Wait briefly for pipe EOF after the worker exits, but do not block forever if a grandchild
    // process kept stdout or stderr handles open.
    {
        let (lock, cv) = &*done;
        let mut count = lock.lock().unwrap_or_else(|e| e.into_inner());
        let deadline = Instant::now() + PIPE_DRAIN_GRACE;
        while *count < 2 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let (next, res) = cv
                .wait_timeout(count, left)
                .unwrap_or_else(|e| e.into_inner());
            count = next;
            if res.timed_out() {
                break;
            }
        }
    }

    let stdout_bytes = stdout_buf.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let stderr_bytes = stderr_buf.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let raw_stdout = String::from_utf8_lossy(&stdout_bytes);
    let stderr = String::from_utf8_lossy(&stderr_bytes).into_owned();
    let (kept, parsed) = if let Some(pos) = raw_stdout.rfind(WORKER_RESULT_PREFIX) {
        let payload = raw_stdout[pos + WORKER_RESULT_PREFIX.len()..].trim();
        let parsed = serde_json::from_str::<serde_json::Value>(payload).ok().map(|value| {
            let count = |key: &str| value.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
            FileResult {
                pass: count("pass"),
                fail: count("fail"),
                skip: count("skip"),
                todo: count("todo"),
                expects: count("expects"),
                error: value.get("error").and_then(|v| v.as_str()).map(str::to_owned),
            }
        });
        (raw_stdout[..pos].to_owned(), parsed)
    } else {
        (raw_stdout.into_owned(), None)
    };

    let result = parsed.unwrap_or_else(|| FileResult {
        error: Some(format!(
            "test worker exited with {status} without a summary"
        )),
        ..FileResult::default()
    });
    (kept, stderr, result)
}

/// Whether the test file's own evaluation has finished. The entry's bootstrap sets
/// `__xmas_entry` once the import of the file has settled, top-level await included; a body that
/// threw arrives as a rejection nothing handles, and is the file's error.
fn entry_loaded(driver: &mut crate::driver::Driver) -> Result<bool, String> {
    let mut rejections = driver.take_rejections();
    if !rejections.is_empty() {
        return Err(format!("the file threw while it was evaluated: {}", rejections.remove(0)));
    }
    let value = driver.eval("globalThis.__xmas_entry !== undefined")?;
    Ok(matches!(value, quickjs_oxide::engine::api::core::Value::Bool(true)))
}

/// Turn the realm until `done` says so, answering true; false once there is nothing left that
/// could make it true.
///
/// Not until the realm is idle: a timer the test file left running (an interval nobody cleared, a
/// long timeout) would hold every file for as long as it is pending.
///
/// "Nothing left" counts every source of progress the driver has: jobs, timers, host work in
/// flight, and the realm's own sockets. The last one is what an in-process server (and a fetch of
/// it) lives on; leaving it out reads a realm that is still answering a request as one that has
/// stopped.
fn turn_until(
    driver: &mut crate::driver::Driver,
    mut done: impl FnMut(&mut crate::driver::Driver) -> Result<bool, String>,
) -> Result<bool, String> {
    use std::time::{Duration, Instant};
    loop {
        let slice = driver.slice()?;
        if done(driver)? {
            return Ok(true);
        }
        let pending = driver.runtime().is_job_pending().map_err(|error| format!("{error}"))?;
        if pending || slice.jobs > 0 || slice.timers > 0 || slice.settled > 0 || slice.woken > 0 {
            continue;
        }
        let sockets = driver.host.bridge.has_work();
        let outstanding = driver.host.pending.outstanding() > 0;
        // An unref'd timer alone does not keep the realm going, as in the main loop.
        if !driver.host.timers.has_ref() && !sockets && !outstanding {
            return Ok(false);
        }
        match driver.host.timers.next_deadline() {
            Some(when) => {
                // Capped, so `done` is asked again often; woken early by host work landing or a
                // socket becoming ready, so neither waits on the cap.
                let wait = when.saturating_duration_since(Instant::now()).min(Duration::from_millis(5));
                if wait.is_zero() {
                    continue;
                }
                if sockets || outstanding {
                    let bridge = driver.host.bridge.clone();
                    let host_work = driver.host.pending.clone();
                    smol::block_on(smol::future::or(
                        async move {
                            smol::Timer::after(wait).await;
                        },
                        async move {
                            if sockets {
                                bridge.wait(&host_work).await;
                            } else {
                                host_work.wait().await;
                            }
                        },
                    ));
                } else {
                    std::thread::sleep(wait);
                }
            }
            None if sockets => smol::block_on(driver.host.bridge.wait(&driver.host.pending)),
            None if outstanding => driver.host.pending.wait_blocking(),
            None => return Ok(false),
        }
    }
}
