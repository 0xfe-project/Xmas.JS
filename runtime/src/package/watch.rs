//! Watching files, so a script or server can reload when they change.

use notify::event::{EventKind, MetadataKind, ModifyKind};
use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher as _};
use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Default debounce window (in the 50–100 ms range, leaving margin to reload within 100 ms).
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(55);

/// Directory names ignored by default when watching recursively.
pub const DEFAULT_IGNORE_DIRS: &[&str] = &[".git", "node_modules", "target"];

/// Configuration for [`watch_with_options`].
#[derive(Debug, Clone)]
pub struct WatchOptions {
    /// Quiet period used to coalesce bursts of filesystem events into one notification.
    pub debounce: Duration,
    /// Directory component names skipped when watching recursively.
    pub ignore_dirs: Vec<String>,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            debounce: DEFAULT_DEBOUNCE,
            ignore_dirs: DEFAULT_IGNORE_DIRS
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WatchTarget {
    Dir(PathBuf),
    File(PathBuf),
}

struct SharedState {
    targets: Vec<WatchTarget>,
    ignore_dirs: BTreeSet<String>,
    watched_dirs: BTreeSet<PathBuf>,
}

/// A running watch. Dropping it stops watching and joins the debounce thread.
pub struct Watcher {
    watcher: Arc<Mutex<RecommendedWatcher>>,
    state: Arc<Mutex<SharedState>>,
    stop: Arc<AtomicBool>,
    debouncer: Option<JoinHandle<()>>,
    events: Receiver<Event>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.debouncer.take() {
            let _ = handle.join();
        }
    }
}

impl Watcher {
    /// Block until a debounced filesystem change arrives.
    pub fn next(&self) -> Event {
        self.events
            .recv()
            .expect("the watcher thread stopped while it was still watching")
    }

    /// Wait up to `timeout` for the next debounced filesystem change.
    pub fn next_timeout(&self, timeout: Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }

    /// Return the next debounced filesystem change if one is already queued.
    pub fn try_next(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    /// Dynamically add another file or directory to this watcher.
    pub fn add_path(&self, path: &Path) -> notify::Result<()> {
        let mut watcher = self.watcher.lock().unwrap_or_else(|e| e.into_inner());
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        register_target(&mut watcher, &mut state, path)
    }
}

/// Whether `kind` represents a content/tree mutation rather than a read/access.
pub fn is_relevant_event_kind(kind: &EventKind) -> bool {
    if matches!(
        kind,
        EventKind::Modify(ModifyKind::Metadata(MetadataKind::AccessTime))
    ) {
        return false;
    }
    kind.is_modify() || kind.is_create() || kind.is_remove()
}

/// Whether any component of `relative` matches an ignored directory name.
pub fn has_ignored_component(relative: &Path, ignore_dirs: &BTreeSet<String>) -> bool {
    relative.components().any(|component| match component {
        Component::Normal(name) => name.to_str().is_some_and(|text| ignore_dirs.contains(text)),
        _ => false,
    })
}

fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canon) = crate::paths::canonicalize(path) {
        return canon;
    }
    // For removed files or atomic-rename intermediates, canonicalize the parent directory
    // so prefix matching still agrees with canonicalized watch targets.
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canon_parent) = crate::paths::canonicalize(parent)
    {
        return canon_parent.join(name);
    }
    path.to_path_buf()
}

fn filter_event_paths(paths: &[PathBuf], state: &SharedState) -> Vec<PathBuf> {
    let mut kept = Vec::new();
    for raw in paths {
        let path = normalize_path(raw);
        let matched = state.targets.iter().any(|target| match target {
            WatchTarget::File(file) => &path == file,
            WatchTarget::Dir(dir) => match path.strip_prefix(dir) {
                Ok(rel) => !has_ignored_component(rel, &state.ignore_dirs),
                Err(_) => false,
            },
        });
        if matched && !kept.contains(&path) {
            kept.push(path);
        }
    }
    kept
}

fn watch_dir_tree(
    watcher: &mut RecommendedWatcher,
    state: &mut SharedState,
    root: &Path,
    base: &Path,
) -> notify::Result<()> {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let canon = normalize_path(&dir);
        if let Ok(rel) = canon.strip_prefix(base)
            && has_ignored_component(rel, &state.ignore_dirs)
        {
            continue;
        }
        if state.watched_dirs.insert(canon.clone()) {
            watcher.watch(&canon, RecursiveMode::NonRecursive)?;
        }
        let Ok(entries) = std::fs::read_dir(&canon) else {
            continue;
        };
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            if let Some(name) = entry_path.file_name().and_then(|n| n.to_str())
                && state.ignore_dirs.contains(name)
            {
                continue;
            }
            stack.push(entry_path);
        }
    }
    Ok(())
}

fn register_target(
    watcher: &mut RecommendedWatcher,
    state: &mut SharedState,
    path: &Path,
) -> notify::Result<()> {
    let canon = normalize_path(path);
    if canon.is_dir() {
        let target = WatchTarget::Dir(canon.clone());
        if !state.targets.contains(&target) {
            state.targets.push(target);
        }
        watch_dir_tree(watcher, state, &canon, &canon)?;
    } else {
        let target = WatchTarget::File(canon.clone());
        if !state.targets.contains(&target) {
            state.targets.push(target);
        }
        // Watch the parent directory non-recursively so atomic rename saves
        // (write temp file -> rename over target) are reliably detected.
        if let Some(parent) = canon.parent() {
            let parent_canon = normalize_path(parent);
            if state.watched_dirs.insert(parent_canon.clone()) {
                watcher.watch(&parent_canon, RecursiveMode::NonRecursive)?;
            }
        } else {
            watcher.watch(&canon, RecursiveMode::NonRecursive)?;
        }
    }
    Ok(())
}

/// Watch these paths recursively with default options (60 ms debounce, ignoring
/// `.git`, `node_modules`, and `target`).
pub fn watch<'a>(paths: impl IntoIterator<Item = &'a Path>) -> notify::Result<Watcher> {
    watch_with_options(paths, WatchOptions::default())
}

/// Watch these paths recursively with explicit debounce and ignore settings.
pub fn watch_with_options<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    options: WatchOptions,
) -> notify::Result<Watcher> {
    watch_with_wake(paths, options, None)
}

/// Like [`watch_with_options`], invoking `on_change` on the debounce thread whenever
/// a debounced batch is published (useful to wake an async runtime or event loop).
pub fn watch_with_wake<'a>(
    paths: impl IntoIterator<Item = &'a Path>,
    options: WatchOptions,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
) -> notify::Result<Watcher> {
    let (raw_tx, raw_rx): (Sender<Event>, Receiver<Event>) = mpsc::channel();
    let (out_tx, out_rx): (Sender<Event>, Receiver<Event>) = mpsc::channel();

    let state = Arc::new(Mutex::new(SharedState {
        targets: Vec::new(),
        ignore_dirs: options.ignore_dirs.into_iter().collect(),
        watched_dirs: BTreeSet::new(),
    }));
    let stop = Arc::new(AtomicBool::new(false));

    let watcher = RecommendedWatcher::new(
        move |result: notify::Result<Event>| {
            if let Ok(event) = result
                && is_relevant_event_kind(&event.kind)
            {
                let _ = raw_tx.send(event);
            }
        },
        Config::default(),
    )?;

    let watcher = Arc::new(Mutex::new(watcher));
    {
        let mut w = watcher.lock().unwrap_or_else(|e| e.into_inner());
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        for path in paths {
            register_target(&mut w, &mut st, path)?;
        }
    }

    let debounce = options.debounce;
    let debouncer_state = Arc::clone(&state);
    let debouncer_watcher = Arc::clone(&watcher);
    let debouncer_stop = Arc::clone(&stop);

    let debouncer = std::thread::Builder::new()
        .name("xmas-watch-debounce".into())
        .spawn(move || {
            run_debounce_loop(
                raw_rx,
                out_tx,
                debouncer_watcher,
                debouncer_state,
                debouncer_stop,
                debounce,
                on_change,
            );
        })
        .map_err(notify::Error::io)?;

    Ok(Watcher {
        watcher,
        state,
        stop,
        debouncer: Some(debouncer),
        events: out_rx,
    })
}

fn run_debounce_loop(
    raw_rx: Receiver<Event>,
    out_tx: Sender<Event>,
    watcher: Arc<Mutex<RecommendedWatcher>>,
    state: Arc<Mutex<SharedState>>,
    stop: Arc<AtomicBool>,
    debounce: Duration,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
) {
    let poll_step = Duration::from_millis(10);
    let max_window = debounce.saturating_mul(2).max(Duration::from_millis(85));

    let mut pending: Option<Event> = None;
    let mut first_at: Option<Instant> = None;
    let mut deadline: Option<Instant> = None;

    while !stop.load(Ordering::Relaxed) {
        let wait = match deadline {
            Some(dl) => {
                let rem = dl.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    if let Some(event) = pending.take() {
                        first_at = None;
                        deadline = None;
                        if out_tx.send(event).is_err() {
                            return;
                        }
                        if let Some(wake) = &on_change {
                            wake();
                        }
                    }
                    continue;
                }
                rem.min(poll_step)
            }
            None => poll_step,
        };

        match raw_rx.recv_timeout(wait) {
            Ok(event) => {
                let filtered = {
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    let paths = filter_event_paths(&event.paths, &st);
                    // Automatically watch newly created non-ignored subdirectories.
                    if event.kind.is_create() || event.kind.is_modify() {
                        let new_dirs: Vec<(PathBuf, PathBuf)> = paths
                            .iter()
                            .filter(|p| p.is_dir() && !st.watched_dirs.contains(*p))
                            .filter_map(|dir| {
                                st.targets.iter().find_map(|t| match t {
                                    WatchTarget::Dir(base) if dir.starts_with(base) => {
                                        Some((dir.clone(), base.clone()))
                                    }
                                    _ => None,
                                })
                            })
                            .collect();
                        if !new_dirs.is_empty() {
                            let mut w = watcher.lock().unwrap_or_else(|e| e.into_inner());
                            for (dir, base) in new_dirs {
                                let _ = watch_dir_tree(&mut w, &mut st, &dir, &base);
                            }
                        }
                    }
                    paths
                };

                if filtered.is_empty() {
                    continue;
                }

                let now = Instant::now();
                let start = *first_at.get_or_insert(now);
                let next_dl = (now + debounce).min(start + max_window);
                deadline = Some(next_dl);

                match &mut pending {
                    Some(existing) => {
                        for path in filtered {
                            if !existing.paths.contains(&path) {
                                existing.paths.push(path);
                            }
                        }
                    }
                    None => {
                        let mut merged = event;
                        merged.paths = filtered;
                        pending = Some(merged);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(dl) = deadline
                    && Instant::now() >= dl
                    && let Some(event) = pending.take()
                {
                    first_at = None;
                    deadline = None;
                    if out_tx.send(event).is_err() {
                        return;
                    }
                    if let Some(wake) = &on_change {
                        wake();
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicU64;

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!(
                "xmas-watch-test-{}-{}-{}",
                tag,
                std::process::id(),
                n
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("create temp dir");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn event_kind_filter_rejects_access_and_atime() {
        use notify::event::{
            AccessKind, AccessMode, CreateKind, DataChange, RemoveKind, RenameMode,
        };

        assert!(!is_relevant_event_kind(&EventKind::Access(
            AccessKind::Read
        )));
        assert!(!is_relevant_event_kind(&EventKind::Access(
            AccessKind::Open(AccessMode::Read)
        )));
        assert!(!is_relevant_event_kind(&EventKind::Access(
            AccessKind::Close(AccessMode::Write)
        )));
        assert!(!is_relevant_event_kind(&EventKind::Modify(
            ModifyKind::Metadata(MetadataKind::AccessTime)
        )));

        assert!(is_relevant_event_kind(&EventKind::Modify(
            ModifyKind::Data(DataChange::Content)
        )));
        assert!(is_relevant_event_kind(&EventKind::Modify(
            ModifyKind::Name(RenameMode::To)
        )));
        assert!(is_relevant_event_kind(&EventKind::Create(CreateKind::File)));
        assert!(is_relevant_event_kind(&EventKind::Remove(RemoveKind::File)));
    }

    #[test]
    fn reading_watched_file_does_not_trigger_event() {
        let dir = TempDir::new("read-no-trigger");
        let file = dir.path().join("entry.ts");
        fs::write(&file, "export const v = 1;\n").unwrap();

        let watcher = watch([dir.path()]).expect("start watcher");
        for _ in 0..5 {
            let content = fs::read_to_string(&file).unwrap();
            assert!(content.contains("v = 1"));
        }

        assert!(
            watcher.next_timeout(Duration::from_millis(180)).is_none(),
            "reading a watched file must not trigger a watch event"
        );
    }

    #[test]
    fn modifying_watched_file_triggers_within_100ms() {
        let dir = TempDir::new("modify-fast");
        let file = dir.path().join("entry.ts");
        fs::write(&file, "export const v = 1;\n").unwrap();

        let watcher = watch([dir.path()]).expect("start watcher");
        std::thread::sleep(Duration::from_millis(30));

        let started = Instant::now();
        fs::write(&file, "export const v = 2;\n").unwrap();

        let event = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected modify event");
        let elapsed = started.elapsed();

        let canon = normalize_path(&file);
        assert!(
            event.paths.contains(&canon),
            "expected {:?} in {:?}",
            canon,
            event.paths
        );
        assert!(
            elapsed >= Duration::from_millis(45) && elapsed <= Duration::from_millis(100),
            "expected debounced delivery in ~50-100ms, got {:?}",
            elapsed
        );
    }

    #[test]
    fn rapid_writes_are_debounced_into_one_event() {
        let dir = TempDir::new("debounce");
        let a = dir.path().join("a.ts");
        let b = dir.path().join("b.ts");
        fs::write(&a, "export const a = 1;\n").unwrap();
        fs::write(&b, "export const b = 1;\n").unwrap();

        let watcher = watch([dir.path()]).expect("start watcher");
        std::thread::sleep(Duration::from_millis(30));

        fs::write(&a, "export const a = 2;\n").unwrap();
        std::thread::sleep(Duration::from_millis(2));
        fs::write(&b, "export const b = 2;\n").unwrap();
        std::thread::sleep(Duration::from_millis(2));
        fs::write(&a, "export const a = 3;\n").unwrap();

        let event = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected coalesced event");
        assert!(event.paths.contains(&normalize_path(&a)));
        assert!(event.paths.contains(&normalize_path(&b)));

        assert!(
            watcher.next_timeout(Duration::from_millis(150)).is_none(),
            "burst should coalesce into a single debounced event"
        );
    }

    #[test]
    fn ignored_directories_do_not_trigger_events() {
        let dir = TempDir::new("ignore-dirs");
        for ignored in [".git", "node_modules", "target"] {
            fs::create_dir_all(dir.path().join(ignored).join("sub")).unwrap();
        }
        let src = dir.path().join("src");
        fs::create_dir_all(&src).unwrap();
        let entry = src.join("main.ts");
        fs::write(&entry, "console.log(1);\n").unwrap();

        let watcher = watch([dir.path()]).expect("start watcher");
        std::thread::sleep(Duration::from_millis(30));

        fs::write(dir.path().join(".git/index"), "dirty").unwrap();
        fs::write(dir.path().join("node_modules/sub/pkg.js"), "export {}").unwrap();
        fs::write(dir.path().join("target/sub/out.bin"), "bin").unwrap();

        assert!(
            watcher.next_timeout(Duration::from_millis(180)).is_none(),
            "changes in .git, node_modules, and target must be ignored"
        );

        fs::write(&entry, "console.log(2);\n").unwrap();
        let event = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected src/main.ts change");
        assert!(event.paths.contains(&normalize_path(&entry)));
    }

    #[test]
    fn create_and_remove_files_trigger_events() {
        let dir = TempDir::new("create-remove");
        let watcher = watch([dir.path()]).expect("start watcher");
        std::thread::sleep(Duration::from_millis(30));

        let created = dir.path().join("added.ts");
        fs::write(&created, "export const x = 1;\n").unwrap();
        let ev1 = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected create event");
        assert!(ev1.paths.contains(&normalize_path(&created)));

        fs::remove_file(&created).unwrap();
        let ev2 = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected remove event");
        assert!(ev2.paths.contains(&normalize_path(&created)));
    }

    #[test]
    fn watching_single_file_detects_atomic_rename_and_ignores_siblings() {
        let dir = TempDir::new("single-file");
        let file = dir.path().join("entry.ts");
        let sibling = dir.path().join("other.ts");
        fs::write(&file, "export const a = 1;\n").unwrap();
        fs::write(&sibling, "export const b = 1;\n").unwrap();

        let watcher = watch([file.as_path()]).expect("start watcher");
        std::thread::sleep(Duration::from_millis(30));

        fs::write(&sibling, "export const b = 2;\n").unwrap();
        assert!(
            watcher.next_timeout(Duration::from_millis(160)).is_none(),
            "sibling file change must not trigger single-file watcher"
        );

        let tmp = dir.path().join("entry.ts.tmp");
        fs::write(&tmp, "export const a = 2;\n").unwrap();
        fs::rename(&tmp, &file).unwrap();
        let ev = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected atomic rename event on watched file");
        assert!(ev.paths.contains(&normalize_path(&file)));
    }

    #[test]
    fn dynamically_added_dependency_path_triggers_event() {
        let dir_a = TempDir::new("dyn-a");
        let dir_b = TempDir::new("dyn-b");
        let entry = dir_a.path().join("entry.ts");
        let dep = dir_b.path().join("dep.ts");
        fs::write(
            &entry,
            "export const a = 1;
",
        )
        .unwrap();
        fs::write(
            &dep,
            "export const b = 1;
",
        )
        .unwrap();

        let watcher = watch([entry.as_path()]).expect("start watcher");
        watcher.add_path(&dep).expect("add dep path");
        std::thread::sleep(Duration::from_millis(30));

        let started = Instant::now();
        fs::write(
            &dep,
            "export const b = 2;
",
        )
        .unwrap();
        let ev = watcher
            .next_timeout(Duration::from_millis(300))
            .expect("expected change on dynamically added dependency");
        assert!(ev.paths.contains(&normalize_path(&dep)));
        assert!(started.elapsed() <= Duration::from_millis(100));
    }
}
