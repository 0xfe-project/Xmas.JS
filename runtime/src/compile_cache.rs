//! The on-disk cache of what the frontend made of a TypeScript / TSX / JSX file.
//!
//! What is cached is the transpiler's output and nothing after it: `import.meta` (crate::meta)
//! writes `import.meta.main` and the whole environment snapshot into the code, and the CommonJS
//! shell (crate::cjs) writes the resolution of the file's requires into it. Both run on every load,
//! on whatever came out of here, so no environment variable reaches the disk and none goes stale.
//!
//! Where: `node_modules/.xmas/compile/` in the nearest `node_modules` above the entry file. One
//! directory per process, settled the first time it is asked for. No `node_modules`, no cache: a
//! loose `/tmp/a.ts` leaves nothing behind, and nothing is ever written under the home directory.
//! `xmas install` leaves `.xmas` alone; `xmas clean` removes `node_modules` and the cache with it.
//!
//! The key is a SHA-256 over the cache format, the runtime's version, the frontend line it was built
//! against, the identity of the running executable (its size and modification time, so a rebuild is
//! a different compiler), the file's kind, the JSX settings its tsconfig resolved to, the file's
//! path and the file's content. The file is named after the key; its header repeats the key and
//! carries the length and a hash of the code, so a file cut short or scribbled on reads as a miss.
//!
//! Nothing here fails a load. A directory that cannot be made, a write that does not land, an entry
//! that does not check out: each is a miss, and the file is compiled the way it would have been.
//! `XMAS_COMPILE_CACHE=0` turns the cache off; `XMAS_COMPILE_CACHE_TRACE=1` says on stderr what it
//! did. See docs/compile-cache.md.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

/// Bumped whenever the layout of an entry, or what goes into a key, changes: every older entry
/// then simply never matches again.
pub const FORMAT_VERSION: u32 = 1;

/// The frontend release line this runtime transpiles with (runtime/Cargo.toml). The executable's identity
/// already changes with every build, so this is the readable half of the same promise.
const FRONTENDS: &str = "tachyon-d396e45c+oxc-0.103";

const MAGIC: &[u8; 8] = b"XMASCC\0\0";
/// magic, format version, key, code length, code hash.
const HEADER: usize = 8 + 4 + 32 + 8 + 32;
const EXTENSION: &str = "xcc";

/// The directory may grow to this before the oldest entries go. `XMAS_COMPILE_CACHE_MAX_MB`
/// overrides it.
const DEFAULT_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// A hit refreshes its entry's modification time at most this often, which is what makes "oldest"
/// mean "least recently used" closely enough without a write per hit.
const TOUCH_AFTER: Duration = Duration::from_secs(24 * 60 * 60);
/// A temporary file this old belongs to a writer that is not coming back.
const STALE_TEMP: Duration = Duration::from_secs(10 * 60);

/// What a cache lookup came to, for the trace and for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Read from disk; the frontend did not run.
    Hit,
    /// Compiled, and the result written for next time.
    Stored,
    /// Compiled; nothing written (no cache, or the write did not land).
    Compiled,
}

pub fn trace_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        std::env::var_os("XMAS_COMPILE_CACHE_TRACE").is_some_and(|v| !v.is_empty() && v != "0")
    })
}

pub(crate) fn trace(message: std::fmt::Arguments<'_>) {
    if trace_enabled() {
        eprintln!("xmas compile-cache: {message}");
    }
}

fn disabled_by_env() -> bool {
    std::env::var("XMAS_COMPILE_CACHE").is_ok_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        )
    })
}

/// The identity of the compiler: this runtime, its frontends, this very executable.
fn build_id() -> Option<&'static [u8; 32]> {
    static ID: OnceLock<Option<[u8; 32]>> = OnceLock::new();
    ID.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let meta = fs::metadata(&exe).ok()?;
        let modified = meta
            .modified()
            .ok()?
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()?;
        let mut hasher = Sha256::new();
        field(&mut hasher, b"xmas-compile-cache");
        field(&mut hasher, &FORMAT_VERSION.to_le_bytes());
        field(&mut hasher, env!("CARGO_PKG_VERSION").as_bytes());
        field(&mut hasher, FRONTENDS.as_bytes());
        field(&mut hasher, &meta.len().to_le_bytes());
        field(&mut hasher, &modified.as_nanos().to_le_bytes());
        Some(hasher.finalize().into())
    })
    .as_ref()
}

/// A length-prefixed field, so no two different lists of fields hash the same.
fn field(hasher: &mut Sha256, bytes: &[u8]) {
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// The cache directory and what this process has learnt about it.
#[derive(Debug)]
pub struct Cache {
    dir: PathBuf,
    build: [u8; 32],
    max_bytes: u64,
    /// Cleared after the first failed write: a read-only tree is not asked again for every file.
    writable: AtomicBool,
    /// Set by the first write; the size check runs once per process, on the way to it.
    swept: AtomicBool,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Cache {
    /// A cache in `dir`, which need not exist yet. `None` when this executable cannot be identified,
    /// since an entry that cannot say which compiler made it is not one to trust.
    pub fn at(dir: impl Into<PathBuf>) -> Option<Self> {
        let max_bytes = std::env::var("XMAS_COMPILE_CACHE_MAX_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|mb| mb.saturating_mul(1024 * 1024))
            .unwrap_or(DEFAULT_MAX_BYTES);
        Some(Self {
            dir: dir.into(),
            build: *build_id()?,
            max_bytes,
            writable: AtomicBool::new(true),
            swept: AtomicBool::new(false),
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The key of one transpile: everything its output depends on.
    pub fn key(&self, kind: &str, jsx: &str, path: &str, source: &str) -> [u8; 32] {
        let mut hasher = Sha256::new();
        hasher.update(self.build);
        field(&mut hasher, kind.as_bytes());
        field(&mut hasher, jsx.as_bytes());
        field(&mut hasher, path.as_bytes());
        field(&mut hasher, source.as_bytes());
        hasher.finalize().into()
    }

    fn entry(&self, key: &[u8; 32]) -> PathBuf {
        self.dir.join(format!("{}.{EXTENSION}", hex(key)))
    }

    /// The code stored under `key`, if there is an entry and it checks out.
    pub fn get(&self, key: &[u8; 32]) -> Option<String> {
        let path = self.entry(key);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => return None,
        };
        match decode(&bytes, key) {
            Ok(code) => {
                touch(&path);
                Some(code)
            }
            Err(why) => {
                trace(format_args!(
                    "bad entry {} ({why}); recompiling",
                    path.display()
                ));
                // Out of the way, so the write after the compile is not racing a reader of the
                // broken one. A failure here changes nothing: the write replaces it anyway.
                let _ = fs::remove_file(&path);
                None
            }
        }
    }

    /// Store `code` under `key`: written beside the entry, then renamed over it, so a reader in
    /// another process sees the whole entry or none. Whether it landed.
    pub fn put(&self, key: &[u8; 32], code: &str) -> bool {
        if !self.writable.load(Ordering::Relaxed) {
            return false;
        }
        if let Err(error) = self.ensure_dir() {
            trace(format_args!(
                "cannot create {}: {error}; not writing",
                self.dir.display()
            ));
            self.writable.store(false, Ordering::Relaxed);
            return false;
        }
        if !self.swept.swap(true, Ordering::Relaxed) {
            self.sweep();
        }
        let target = self.entry(key);
        let temp = self.dir.join(format!(
            "{}.{}-{}.tmp",
            hex(&key[..8]),
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&temp)?;
            file.write_all(&encode(key, code))?;
            drop(file);
            fs::rename(&temp, &target)
        })();
        match result {
            Ok(()) => true,
            Err(error) => {
                let _ = fs::remove_file(&temp);
                // Windows will not replace a file someone has open. Whoever got there first wrote
                // the same bytes under the same key, so their entry is as good as ours.
                if target.is_file() {
                    return true;
                }
                trace(format_args!(
                    "cannot write {}: {error}; not writing",
                    target.display()
                ));
                self.writable.store(false, Ordering::Relaxed);
                false
            }
        }
    }

    /// Create the directory, but only inside a `node_modules` that is already there: a cache whose
    /// tree was deleted under it must not bring the tree back.
    fn ensure_dir(&self) -> std::io::Result<()> {
        if self.dir.is_dir() {
            return Ok(());
        }
        // dir is <node_modules>/.xmas/compile
        let node_modules = self.dir.parent().and_then(Path::parent);
        if let Some(node_modules) = node_modules
            && node_modules
                .file_name()
                .is_some_and(|n| n == "node_modules")
            && !node_modules.is_dir()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "node_modules is gone",
            ));
        }
        fs::create_dir_all(&self.dir)
    }

    /// Keep the directory under its limit: when it is over, the entries least recently used go
    /// until it is down to half. Temporary files left by a writer that died go regardless.
    fn sweep(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        let now = SystemTime::now();
        let mut kept: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
        let mut total = 0u64;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if path.extension().is_some_and(|e| e == "tmp") {
                if now
                    .duration_since(modified)
                    .is_ok_and(|age| age > STALE_TEMP)
                {
                    let _ = fs::remove_file(&path);
                }
                continue;
            }
            total += meta.len();
            kept.push((modified, meta.len(), path));
        }
        if total <= self.max_bytes {
            return;
        }
        kept.sort_by_key(|(modified, _, _)| *modified);
        let goal = self.max_bytes / 2;
        let mut removed = 0usize;
        for (_, len, path) in kept {
            if total <= goal {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
                removed += 1;
            }
        }
        trace(format_args!(
            "{} over its limit; removed {removed} oldest entries",
            self.dir.display()
        ));
    }
}

fn touch(path: &Path) {
    let Ok(meta) = fs::metadata(path) else { return };
    let fresh = meta
        .modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok())
        .is_some_and(|age| age < TOUCH_AFTER);
    if fresh {
        return;
    }
    if let Ok(file) = fs::File::options().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn encode(key: &[u8; 32], code: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + code.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(key);
    out.extend_from_slice(&(code.len() as u64).to_le_bytes());
    out.extend_from_slice(&Sha256::digest(code.as_bytes()));
    out.extend_from_slice(code.as_bytes());
    out
}

fn decode(bytes: &[u8], key: &[u8; 32]) -> Result<String, &'static str> {
    if bytes.len() < HEADER {
        return Err("shorter than its header");
    }
    if &bytes[..8] != MAGIC {
        return Err("not an entry");
    }
    if bytes[8..12] != FORMAT_VERSION.to_le_bytes() {
        return Err("another format");
    }
    if &bytes[12..44] != key {
        return Err("another key");
    }
    let len = u64::from_le_bytes(bytes[44..52].try_into().unwrap_or_default());
    let code = &bytes[HEADER..];
    if code.len() as u64 != len {
        return Err("truncated");
    }
    if Sha256::digest(code).as_slice() != &bytes[52..84] {
        return Err("hash mismatch");
    }
    String::from_utf8(code.to_vec()).map_err(|_| "not UTF-8")
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

/// The cache directory for a program whose entry is `entry`: `.xmas/compile` in the nearest
/// `node_modules` at or above the entry's directory.
pub fn dir_for(entry: &Path) -> Option<PathBuf> {
    let start = if entry.is_dir() {
        entry
    } else {
        entry.parent()?
    };
    let mut current = Some(start);
    while let Some(dir) = current {
        if dir.file_name().is_some_and(|n| n == "node_modules") {
            return Some(dir.join(".xmas").join("compile"));
        }
        let candidate = dir.join("node_modules");
        if candidate.is_dir() {
            return Some(candidate.join(".xmas").join("compile"));
        }
        current = dir.parent();
    }
    None
}

static PROCESS: OnceLock<Option<Cache>> = OnceLock::new();

/// Settle this process's cache from its entry. The first call wins: the entry is named before any
/// preload is loaded, and a later file cannot move the cache somewhere else.
pub fn set_entry(entry: &Path) {
    let _ = process_cache(entry);
}

/// No cache for this process, whatever its entry. A single-file executable runs a bundle that is
/// already JavaScript, and must not leave a `node_modules/.xmas` beside wherever it was unpacked.
pub fn disable() {
    let _ = PROCESS.set(None);
}

/// The process's cache, settled from `first` if nothing settled it yet.
pub fn process_cache(first: &Path) -> Option<&'static Cache> {
    PROCESS
        .get_or_init(|| {
            if disabled_by_env() {
                trace(format_args!("off (XMAS_COMPILE_CACHE)"));
                return None;
            }
            let absolute = if first.is_absolute() {
                first.to_path_buf()
            } else {
                std::env::current_dir().ok()?.join(first)
            };
            match dir_for(&absolute) {
                Some(dir) => {
                    let cache = Cache::at(dir);
                    match &cache {
                        Some(cache) => trace(format_args!("using {}", cache.dir().display())),
                        None => trace(format_args!("off (cannot identify this executable)")),
                    }
                    cache
                }
                None => {
                    trace(format_args!(
                        "off (no node_modules above {})",
                        absolute.display()
                    ));
                    None
                }
            }
        })
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xmas-cc-{name}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("node_modules")).unwrap();
        dir
    }

    #[test]
    fn round_trip_and_key_sensitivity() {
        let root = scratch("rt");
        let cache = Cache::at(root.join("node_modules/.xmas/compile")).unwrap();
        let key = cache.key("ts", "", "/a.ts", "let a: number = 1");
        assert_eq!(cache.get(&key), None);
        assert!(cache.put(&key, "let a = 1;\n"));
        assert_eq!(cache.get(&key).as_deref(), Some("let a = 1;\n"));
        assert_ne!(key, cache.key("ts", "", "/a.ts", "let a: number = 2"));
        assert_ne!(key, cache.key("tsx", "", "/a.ts", "let a: number = 1"));
        assert_ne!(key, cache.key("ts", "x", "/a.ts", "let a: number = 1"));
        assert_ne!(key, cache.key("ts", "", "/b.ts", "let a: number = 1"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_damaged_entry_is_a_miss_and_is_removed() {
        let root = scratch("bad");
        let cache = Cache::at(root.join("node_modules/.xmas/compile")).unwrap();
        let key = cache.key("ts", "", "/a.ts", "x");
        let code = "export const value = 'a fairly long line of code';\n";
        let file = cache.entry(&key);
        let full = encode(&key, code);

        for damaged in [
            full[..full.len() - 3].to_vec(),
            full[..10].to_vec(),
            {
                let mut b = full.clone();
                *b.last_mut().unwrap() ^= 1;
                b
            },
            {
                let mut b = full.clone();
                b[8] = 99;
                b
            },
            Vec::new(),
        ] {
            assert!(cache.put(&key, code));
            fs::write(&file, &damaged).unwrap();
            assert_eq!(cache.get(&key), None);
            assert!(!file.exists());
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn no_node_modules_no_cache_dir() {
        let dir = std::env::temp_dir().join(format!("xmas-cc-none-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let found = dir_for(&dir.join("a.ts"));
        // A node_modules further up (in the temp dir's ancestors) would be a real answer; the point
        // is that nothing falls back to the home directory.
        if let Some(found) = &found {
            assert!(!found.starts_with(dir.as_path()));
            assert!(found.ends_with("node_modules/.xmas/compile"));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_vanished_node_modules_is_not_recreated() {
        let root = scratch("gone");
        let cache = Cache::at(root.join("node_modules/.xmas/compile")).unwrap();
        fs::remove_dir_all(root.join("node_modules")).unwrap();
        let key = cache.key("ts", "", "/a.ts", "x");
        assert!(!cache.put(&key, "x"));
        assert!(!root.join("node_modules").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_writers_never_expose_a_partial_entry() {
        let root = scratch("race");
        let dir = root.join("node_modules/.xmas/compile");
        let code: String = "export const x = 1;\n".repeat(20_000);
        let key = Cache::at(&dir).unwrap().key("ts", "", "/race.ts", "x");
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    // A cache per thread: as separate as two processes, down to the swept flag.
                    let cache = Cache::at(&dir).unwrap();
                    for _ in 0..40 {
                        assert!(cache.put(&key, &code));
                        if let Some(read) = cache.get(&key) {
                            assert_eq!(read.len(), code.len());
                        }
                    }
                });
            }
        });
        let cache = Cache::at(&dir).unwrap();
        assert_eq!(cache.get(&key).as_deref(), Some(code.as_str()));
        let leftovers = fs::read_dir(&dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .path()
                    .extension()
                    .is_some_and(|x| x == "tmp")
            })
            .count();
        assert_eq!(leftovers, 0);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn over_the_limit_the_oldest_go() {
        let root = scratch("evict");
        let dir = root.join("node_modules/.xmas/compile");
        let mut cache = Cache::at(&dir).unwrap();
        cache.max_bytes = 40_000;
        let body = "y".repeat(9_000);
        let mut keys = Vec::new();
        for i in 0..8 {
            let key = cache.key("ts", "", &format!("/{i}.ts"), "x");
            cache.swept.store(true, Ordering::Relaxed);
            assert!(cache.put(&key, &body));
            let file = fs::File::options()
                .write(true)
                .open(cache.entry(&key))
                .unwrap();
            file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + i))
                .unwrap();
            keys.push(key);
        }
        cache.swept.store(false, Ordering::Relaxed);
        let newest = cache.key("ts", "", "/new.ts", "x");
        assert!(cache.put(&newest, &body));
        // 8 × ~9 KB is over 40 KB: the oldest went until at most 20 KB was left, then the new one.
        assert!(cache.get(&keys[0]).is_none());
        assert!(cache.get(&keys[7]).is_some());
        assert!(cache.get(&newest).is_some());
        let _ = fs::remove_dir_all(&root);
    }
}
