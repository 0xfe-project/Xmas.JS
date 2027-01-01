//! Single-file executables: a program carried at the end of a runtime binary.
//!
//! `xmas compile` appends a payload to a copy of a runtime binary (the "stub") and ends the file
//! with a 16-byte trailer:
//!
//! ```text
//!   [ stub ][ payload ][ payload_len: u64 LE ][ b"XMASPK3\0" ]
//!   payload = [ index_len: u64 LE ][ index: JSON ][ data: every file, stored or deflated ]
//! ```
//!
//! The stub is untouched: an ELF or Mach-O loader maps only what its headers name, and a PE file
//! keeps the bytes past its last section as an "overlay" no loader reads. (On macOS the linker's
//! ad-hoc signature covers the stub and nothing after it, so the result runs as it is.)
//!
//! At startup only the trailer and the index are read. The files are an embedded, read-only file
//! system under `<executable>.xmasfs/` ([`crate::vfs`]), read from the executable when something
//! asks for them and never unpacked: the entry runs as `<executable>.xmasfs/<entry>`, its chunks
//! load from there, `fs` reads from there. Only what has to be a real file (a program to spawn, a
//! library to dlopen) is written out, one file at a time, when it is asked for.
//!
//! The working directory is the user's: nothing here changes it. `process.argv` is laid out as node
//! and bun lay it out for a program: `[execPath, <entry>, ...arguments]`.
//!
//! The two formats before this one still run as they did: `XMASPK2\0` (a tar.gz with a manifest
//! first: one file run from memory, more unpacked atomically into `<cache>/xmas/apps/`), and
//! `XMASPKG\0` (a tar.gz with `main.js` at its root, unpacked under `~/.xmas/apps/` and run with a
//! chdir).
//!
//! The reading side lives here, not behind the `compile` feature: the embed builds, which have no
//! bundler, are what a program is packed onto.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::DeflateEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::Archive;

use crate::vfs::{Index, IndexFile};

/// The trailer's magic for this format: an index, then the files, read where they are.
pub const MAGIC: &[u8; 8] = b"XMASPK3\0";
/// The format before it (xmas 0.10's `xmas compile` v2): a tar.gz, unpacked or run from memory.
pub const V2_MAGIC: &[u8; 8] = b"XMASPK2\0";
/// The trailer's magic for the format before that: `main.js` at the root, run with a chdir.
pub const LEGACY_MAGIC: &[u8; 8] = b"XMASPKG\0";
const TRAILER: u64 = 16; // u64 payload_len (8) + magic (8)
/// A v2 payload's first entry.
pub const MANIFEST: &str = ".xmas-pack.json";
/// Written last into an unpacked directory, holding the payload's whole SHA-256: a directory
/// without it, or with another hash in it, is not finished.
pub const COMPLETE: &str = ".xmas-complete";
/// The format the index declares.
pub const FORMAT: u32 = 3;

/// What a v2 payload says about itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    pub format: u32,
    pub xmas: String,
    pub entry: String,
    pub memory: bool,
}

/// One file of a payload.
#[derive(Debug, Clone)]
pub struct PackFile {
    /// Its path inside the payload, `/`-separated (`chunk-1a2b.js`, `node_modules/a/index.js`).
    pub name: String,
    pub data: Vec<u8>,
    /// Carries the executable bits (a package's `bin`, a program to spawn).
    pub executable: bool,
}

/// Which trailer a binary ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Format 3: the embedded file system.
    Current,
    /// Format 2: a tar.gz.
    V2,
    /// `XMASPKG`.
    Legacy,
}

// ─── running ──────────────────────────────────────────────────────────────────

/// If the running binary carries a program, run it and return Some(exit code). None for a plain
/// xmas binary. `version` is xmas's (the binary's, not this crate's).
pub fn try_run_embedded(version: &str) -> Option<Result<i32, String>> {
    let exe = std::env::current_exe().ok()?;
    let (kind, start, len) = read_trailer(&exe).ok().flatten()?;
    Some(match kind {
        Kind::Current => run(&exe, start),
        Kind::V2 => read_range(&exe, start, len)
            .map_err(|e| e.to_string())
            .and_then(|p| run_v2(&exe, &p, version)),
        Kind::Legacy => read_range(&exe, start, len)
            .map_err(|e| e.to_string())
            .and_then(|p| run_legacy(&p)),
    })
}

/// Which trailer the file at `exe` ends with, and where its payload is (start, length).
pub fn read_trailer(exe: &Path) -> io::Result<Option<(Kind, u64, u64)>> {
    let size = File::open(exe)?.metadata()?.len();
    read_trailer_before(exe, size)
}

/// Like [`read_trailer`], reading a trailer that ends at byte offset `end_offset`.
pub fn read_trailer_before(exe: &Path, end_offset: u64) -> io::Result<Option<(Kind, u64, u64)>> {
    let mut file = File::open(exe)?;
    let size = file.metadata()?.len();
    let end = end_offset.min(size);
    if end < TRAILER {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(end - TRAILER))?;
    let mut trailer = [0u8; TRAILER as usize];
    file.read_exact(&mut trailer)?;
    let kind = match &trailer[8..] {
        magic if magic == MAGIC => Kind::Current,
        magic if magic == V2_MAGIC => Kind::V2,
        magic if magic == LEGACY_MAGIC => Kind::Legacy,
        _ => return Ok(None),
    };
    let len = u64::from_le_bytes(trailer[..8].try_into().expect("eight bytes"));
    let Some(start) = (end - TRAILER).checked_sub(len) else {
        return Ok(None);
    };
    Ok(Some((kind, start, len)))
}

fn read_range(exe: &Path, start: u64, len: u64) -> io::Result<Vec<u8>> {
    let mut file = File::open(exe)?;
    file.seek(SeekFrom::Start(start))?;
    let mut payload = vec![0u8; len as usize];
    file.read_exact(&mut payload)?;
    Ok(payload)
}

/// The payload at the end of the file at `exe`, if it has one: the whole of it.
pub fn read_payload(exe: &Path) -> io::Result<Option<(Kind, Vec<u8>)>> {
    let Some((kind, start, len)) = read_trailer(exe)? else {
        return Ok(None);
    };
    Ok(Some((kind, read_range(exe, start, len)?)))
}

/// The index of a format-3 payload starting at `start` in `file`, and where its data starts.
fn read_index(file: &mut File, start: u64) -> Result<(Index, u64), String> {
    file.seek(SeekFrom::Start(start))
        .map_err(|e| e.to_string())?;
    let mut len = [0u8; 8];
    file.read_exact(&mut len).map_err(|e| e.to_string())?;
    let len = u64::from_le_bytes(len);
    let mut text = vec![0u8; len as usize];
    file.read_exact(&mut text).map_err(|e| e.to_string())?;
    let index: Index = serde_json::from_slice(&text).map_err(|e| format!("the index: {e}"))?;
    Ok((index, start + 8 + len))
}

/// The embedded file system of the executable at `exe`, installed for this process.
pub fn mount(exe: &Path, start: u64) -> Result<&'static crate::vfs::Vfs, String> {
    let mut file = File::open(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let (index, data) =
        read_index(&mut file, start).map_err(|e| format!("embedded program: {e}"))?;
    if index.format != FORMAT {
        return Err(format!(
            "embedded program: format {} (this xmas reads {FORMAT})",
            index.format
        ));
    }
    Ok(crate::vfs::install(crate::vfs::Vfs::new(
        exe, file, data, index,
    )))
}

fn run(exe: &Path, start: u64) -> Result<i32, String> {
    // A bundle is JavaScript already; nothing it loads is worth a node_modules/.xmas of its own.
    crate::compile_cache::disable();
    let vfs = mount(exe, start)?;
    let entry = vfs.entry();
    crate::entry::run_file_with_preloads_exit(&entry, &[], Some(&script_args(&entry)))
}

/// Format 2: one file from memory, more unpacked once.
fn run_v2(exe: &Path, payload: &[u8], version: &str) -> Result<i32, String> {
    crate::compile_cache::disable();
    let mut archive = Archive::new(GzDecoder::new(payload));
    let mut entries = archive
        .entries()
        .map_err(|e| format!("embedded program: {e}"))?;
    let manifest = match entries.next() {
        Some(Ok(mut first)) if first.path().is_ok_and(|p| p == Path::new(MANIFEST)) => {
            let mut text = String::new();
            first
                .read_to_string(&mut text)
                .map_err(|e| format!("embedded program: {MANIFEST}: {e}"))?;
            serde_json::from_str::<Manifest>(&text)
                .map_err(|e| format!("embedded program: {MANIFEST}: {e}"))?
        }
        _ => {
            return Err(format!(
                "embedded program: the payload does not start with {MANIFEST}"
            ));
        }
    };

    if manifest.memory {
        let mut entry = match entries.next() {
            Some(Ok(entry)) => entry,
            _ => return Err(format!("embedded program: {} is missing", manifest.entry)),
        };
        let mut source = String::new();
        entry
            .read_to_string(&mut source)
            .map_err(|e| format!("embedded program: {}: {e}", manifest.entry))?;
        let path = virtual_entry(exe, &manifest.entry);
        return crate::entry::run_source_exit(&path, &source, &script_args(&path));
    }

    let hash = hex(&Sha256::digest(payload));
    let dir = apps_root().join(app_dir_name(version, &hash));
    ensure_unpacked(&dir, payload, &hash)?;
    let entry = dir.join(&manifest.entry);
    crate::entry::run_file_with_preloads_exit(&entry, &[], Some(&script_args(&entry)))
}

/// `process.argv` after the executable, as node and bun lay it out for a program: the entry, then
/// what the user typed. So `process.argv.slice(2)` is the arguments, as it is for `xmas main.ts`.
fn script_args(entry: &Path) -> Vec<String> {
    let mut args = vec![entry.to_string_lossy().into_owned()];
    args.extend(std::env::args().skip(1));
    args
}

/// The older format: `main.js` at the payload's root, unpacked under `~/.xmas/apps/`, run with that
/// directory as the working directory -- what such a program was written against.
fn run_legacy(payload: &[u8]) -> Result<i32, String> {
    let hash = hex(&Sha256::digest(payload));
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = home.join(".xmas").join("apps").join(&hash[..16]);
    ensure_unpacked(&dir, payload, &hash)?;
    std::env::set_current_dir(&dir).map_err(|e| format!("chdir {}: {e}", dir.display()))?;
    crate::entry::run_file_with_preloads_exit(&dir.join("main.js"), &[], None)
}

/// The directory a payload with this SHA-256 is unpacked to, under [`apps_root`]: xmas's version,
/// then the hash.
pub fn app_dir_name(version: &str, hash: &str) -> String {
    format!("{version}-{}", &hash[..16.min(hash.len())])
}

/// The name an in-memory entry runs under: beside the executable, called after it, with the
/// entry's own extension (`.js`, `.mjs` or `.cjs`, which is what says how it is read).
pub fn virtual_entry(exe: &Path, entry: &str) -> PathBuf {
    let exe = crate::paths::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = exe
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "main".into());
    let ext = Path::new(entry)
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "js".into());
    dir.join(format!("{stem}.{ext}"))
}

// ─── where things are unpacked ────────────────────────────────────────────────

/// xmas's directory in the platform's cache directory: `$XMAS_CACHE_DIR` if set, else
/// `$XDG_CACHE_HOME/xmas` or `~/.cache/xmas` (Linux and the other unixes), `~/Library/Caches/xmas`
/// (macOS), `%LOCALAPPDATA%\xmas` (Windows); the temporary directory when none of those is known.
pub fn cache_root() -> PathBuf {
    if let Some(dir) = env_dir("XMAS_CACHE_DIR") {
        return dir;
    }
    platform_cache()
        .map(|dir| dir.join("xmas"))
        .unwrap_or_else(|| std::env::temp_dir().join("xmas-cache"))
}

/// Where programs are unpacked: `<cache_root>/apps`.
pub fn apps_root() -> PathBuf {
    cache_root().join("apps")
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

#[cfg(windows)]
fn platform_cache() -> Option<PathBuf> {
    env_dir("LOCALAPPDATA")
}

#[cfg(target_os = "macos")]
fn platform_cache() -> Option<PathBuf> {
    env_dir("HOME").map(|home| home.join("Library").join("Caches"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_cache() -> Option<PathBuf> {
    env_dir("XDG_CACHE_HOME").or_else(|| env_dir("HOME").map(|home| home.join(".cache")))
}

#[cfg(not(any(unix, windows)))]
fn platform_cache() -> Option<PathBuf> {
    None
}

/// Whether `dir` is a finished unpacking of the payload with this hash.
pub fn is_complete(dir: &Path, hash: &str) -> bool {
    fs::read_to_string(dir.join(COMPLETE)).is_ok_and(|mark| mark.trim() == hash)
}

/// A temporary directory this old belongs to a run that is not coming back.
const STALE: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// Make `dir` a finished unpacking of `payload`: unpacked beside it under a name of this process's
/// own, marked complete, then renamed into place. A rename is atomic, so `dir` is either missing or
/// finished; a run that finds another's finished directory where it meant to put its own uses that
/// one.
pub fn ensure_unpacked(dir: &Path, payload: &[u8], hash: &str) -> Result<(), String> {
    if is_complete(dir, hash) {
        return Ok(());
    }
    let parent = dir
        .parent()
        .ok_or_else(|| format!("{} has no parent", dir.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    sweep(parent);

    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = parent.join(format!(".{name}.tmp-{}", unique()));
    let unpacked = (|| -> Result<(), String> {
        fs::create_dir(&temp).map_err(|e| format!("mkdir {}: {e}", temp.display()))?;
        Archive::new(GzDecoder::new(payload))
            .unpack(&temp)
            .map_err(|e| format!("unpack into {}: {e}", temp.display()))?;
        let mut mark = File::create(temp.join(COMPLETE)).map_err(|e| format!("{COMPLETE}: {e}"))?;
        mark.write_all(hash.as_bytes())
            .map_err(|e| format!("{COMPLETE}: {e}"))?;
        mark.sync_all().map_err(|e| format!("{COMPLETE}: {e}"))?;
        Ok(())
    })();
    if let Err(error) = unpacked {
        let _ = fs::remove_dir_all(&temp);
        return Err(error);
    }
    // For the tests: stop where a killed process would have stopped, the payload unpacked and not
    // yet in place.
    if std::env::var_os("XMAS_PACK_ABORT_BEFORE_RENAME").is_some_and(|v| v == "1") {
        std::process::abort();
    }

    let mut last = None;
    for _ in 0..3 {
        match fs::rename(&temp, dir) {
            Ok(()) => return Ok(()),
            Err(error) => {
                if is_complete(dir, hash) {
                    // Another run got there first.
                    let _ = fs::remove_dir_all(&temp);
                    return Ok(());
                }
                if dir.exists() {
                    // Unfinished: an older xmas's non-atomic unpacking, or something removed from
                    // it. Moved aside first, so nobody else is reading from it while it goes.
                    let stale = parent.join(format!(".{name}.stale-{}", unique()));
                    if fs::rename(dir, &stale).is_ok() {
                        let _ = fs::remove_dir_all(&stale);
                    }
                }
                last = Some(error);
            }
        }
    }
    let _ = fs::remove_dir_all(&temp);
    Err(format!(
        "cannot put the unpacked program at {}: {}",
        dir.display(),
        last.map(|e| e.to_string()).unwrap_or_default()
    ))
}

/// Remove what runs that were killed left beside the unpacked directories, once it is old enough
/// that it cannot be a run still going.
fn sweep(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with('.') || !(name.contains(".tmp-") || name.contains(".stale-")) {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > STALE);
        if old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn unique() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{nanos}-{n}", std::process::id())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The SHA-256 of `bytes`, in hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

// ─── used by `xmas compile` ─────────────────────────────────────────────────

/// The payload for `entry` and `files` (the entry among them): an index, then each file, deflated
/// when that makes it smaller. The files are in name order and nothing in it has a time, so one
/// program is one payload however often it is compiled.
///
/// ```text
///   [ index length: u64 LE ][ index: JSON (crate::vfs::Index) ][ data ]
/// ```
pub fn make_payload(version: &str, entry: &str, files: &[PackFile]) -> Result<Vec<u8>, String> {
    make_payload_with_dirs(version, entry, files, &[])
}

/// Like [`make_payload`], using fast deflate for low-latency incremental `xmas build`.
pub fn make_payload_fast(
    version: &str,
    entry: &str,
    files: &[PackFile],
) -> Result<Vec<u8>, String> {
    make_payload_inner(version, entry, files, &[], Compression::fast())
}

/// [`make_payload`], with empty directories that should exist too.
pub fn make_payload_with_dirs(
    version: &str,
    entry: &str,
    files: &[PackFile],
    dirs: &[String],
) -> Result<Vec<u8>, String> {
    make_payload_inner(version, entry, files, dirs, Compression::best())
}

fn make_payload_inner(
    version: &str,
    entry: &str,
    files: &[PackFile],
    dirs: &[String],
    level: Compression,
) -> Result<Vec<u8>, String> {
    if !files.iter().any(|file| file.name == entry) {
        return Err(format!("the payload has no {entry}"));
    }
    let mut sorted: Vec<&PackFile> = files.iter().collect();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));
    sorted.dedup_by(|a, b| a.name == b.name);
    let mut data = Vec::new();
    let mut index = Vec::with_capacity(sorted.len());
    let mut hasher = Sha256::new();
    for file in sorted {
        let mut encoder = DeflateEncoder::new(Vec::new(), level);
        encoder.write_all(&file.data).map_err(|e| e.to_string())?;
        let deflated = encoder.finish().map_err(|e| e.to_string())?;
        // Not worth inflating for less than a twentieth.
        let deflate = (deflated.len() as u64) * 20 < (file.data.len() as u64) * 19;
        let stored: &[u8] = if deflate { &deflated } else { &file.data };
        hasher.update(file.name.as_bytes());
        hasher.update([0, file.executable as u8]);
        hasher.update(&file.data);
        index.push(IndexFile {
            path: file.name.clone(),
            offset: data.len() as u64,
            size: file.data.len() as u64,
            stored: stored.len() as u64,
            deflate,
            exec: file.executable,
        });
        data.extend_from_slice(stored);
    }
    let mut dirs: Vec<String> = dirs.to_vec();
    dirs.sort();
    dirs.dedup();
    for dir in &dirs {
        hasher.update(dir.as_bytes());
        hasher.update([1]);
    }
    let index = Index {
        format: FORMAT,
        xmas: version.to_owned(),
        entry: entry.to_owned(),
        hash: hex(&hasher.finalize()),
        files: index,
        dirs,
    };
    let text = serde_json::to_vec(&index).map_err(|e| e.to_string())?;
    let mut payload = Vec::with_capacity(8 + text.len() + data.len());
    payload.extend_from_slice(&(text.len() as u64).to_le_bytes());
    payload.extend_from_slice(&text);
    payload.extend_from_slice(&data);
    Ok(payload)
}

/// Append `payload` and the trailer to the file at `exe_path`.
pub fn append_payload_to_exe(exe_path: &Path, payload: &[u8]) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(exe_path)
        .map_err(|e| format!("open {}: {e}", exe_path.display()))?;
    f.write_all(payload).map_err(|e| e.to_string())?;
    f.write_all(&(payload.len() as u64).to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.write_all(MAGIC).map_err(|e| e.to_string())?;
    Ok(())
}

/// The index of a format-3 payload, for `xmas compile` to report and for tests.
pub fn payload_index(payload: &[u8]) -> Result<Index, String> {
    let len = payload.get(..8).ok_or("the payload is too short")?;
    let len = u64::from_le_bytes(len.try_into().expect("eight bytes")) as usize;
    let text = payload.get(8..8 + len).ok_or("the payload is too short")?;
    serde_json::from_slice(text).map_err(|e| e.to_string())
}

/// The bytes of one file of a format-3 payload.
pub fn payload_file(payload: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let index = payload_index(payload)?;
    let len = u64::from_le_bytes(payload[..8].try_into().expect("eight bytes")) as usize;
    let data = &payload[8 + len..];
    let file = index
        .files
        .iter()
        .find(|f| f.path == name)
        .ok_or_else(|| format!("no {name}"))?;
    let stored = &data[file.offset as usize..(file.offset + file.stored) as usize];
    if !file.deflate {
        return Ok(stored.to_vec());
    }
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(stored)
        .read_to_end(&mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

/// The entry and the file names of a format-3 payload (entry first, the rest in name order).
pub fn list_payload(payload: &[u8]) -> Result<(Index, Vec<String>), String> {
    let index = payload_index(payload)?;
    let mut names: Vec<String> = vec![index.entry.clone()];
    names.extend(
        index
            .files
            .iter()
            .filter(|f| f.path != index.entry)
            .map(|f| f.path.clone()),
    );
    Ok((index, names))
}

/// A v2 payload (tar.gz with a manifest first), for the tests of what older executables carry.
pub fn make_v2_payload(version: &str, entry: &str, files: &[PackFile]) -> Result<Vec<u8>, String> {
    use flate2::write::GzEncoder;
    use tar::{Builder, Header};
    let Some(main) = files.iter().find(|file| file.name == entry) else {
        return Err(format!("the payload has no {entry}"));
    };
    let manifest = Manifest {
        format: 2,
        xmas: version.to_owned(),
        entry: entry.to_owned(),
        memory: files.len() == 1,
    };
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;
    let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
    let mut append = |name: &str, data: &[u8], executable: bool| -> Result<(), String> {
        let mut header = Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(if executable { 0o755 } else { 0o644 });
        header.set_mtime(0);
        header.set_entry_type(tar::EntryType::Regular);
        tar.append_data(&mut header, name, data)
            .map_err(|e| format!("{name}: {e}"))
    };
    append(MANIFEST, &manifest, false)?;
    append(&main.name, &main.data, main.executable)?;
    for file in files.iter().filter(|file| file.name != entry) {
        append(&file.name, &file.data, file.executable)?;
    }
    drop(append);
    let gz = tar.into_inner().map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xmas-pack-{name}-{}", unique()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn file(name: &str, data: &str) -> PackFile {
        PackFile {
            name: name.into(),
            data: data.as_bytes().to_vec(),
            executable: false,
        }
    }

    #[test]
    fn the_index_lists_every_file_and_reads_each_back() {
        let big = "x".repeat(4096);
        let payload = make_payload(
            "1.2.3",
            "main.js",
            &[file("z.txt", "z"), file("main.js", &big), file("a.js", "a")],
        )
        .unwrap();
        let (index, names) = list_payload(&payload).unwrap();
        assert_eq!(names, ["main.js", "a.js", "z.txt"]);
        assert_eq!(index.xmas, "1.2.3");
        assert_eq!(index.format, FORMAT);
        let main = index.files.iter().find(|f| f.path == "main.js").unwrap();
        assert!(main.deflate && main.stored < main.size, "{main:?}");
        assert!(
            !index
                .files
                .iter()
                .find(|f| f.path == "z.txt")
                .unwrap()
                .deflate
        );
        assert_eq!(payload_file(&payload, "main.js").unwrap(), big.as_bytes());
        assert_eq!(payload_file(&payload, "z.txt").unwrap(), b"z");
    }

    #[test]
    fn the_same_program_is_the_same_payload() {
        let files = [file("main.js", "1"), file("b.txt", "b")];
        assert_eq!(
            make_payload("1.2.3", "main.js", &files).unwrap(),
            make_payload("1.2.3", "main.js", &files).unwrap()
        );
    }

    #[test]
    fn trailer_round_trip() {
        let dir = scratch("trailer");
        let exe = dir.join("exe");
        fs::write(&exe, b"\x7fELF not really").unwrap();
        assert!(read_payload(&exe).unwrap().is_none());
        let payload = make_payload("1.2.3", "main.js", &[file("main.js", "1")]).unwrap();
        append_payload_to_exe(&exe, &payload).unwrap();
        let (kind, read) = read_payload(&exe).unwrap().unwrap();
        assert_eq!(kind, Kind::Current);
        assert_eq!(read, payload);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn unpacking_replaces_an_unfinished_directory_and_ignores_leftovers() {
        let root = scratch("unpack");
        let payload = make_v2_payload(
            "1.2.3",
            "main.js",
            &[file("main.js", "1"), file("data/x.txt", "x")],
        )
        .unwrap();
        let hash = sha256_hex(&payload);
        let dir = root.join("app");
        // What an older, non-atomic unpacking killed half way leaves: the directory, no mark.
        fs::create_dir_all(dir.join("data")).unwrap();
        fs::write(dir.join("main.js"), "half").unwrap();
        // And what a killed run of this one leaves: its temporary directory.
        fs::create_dir_all(root.join(".app.tmp-1-1/data")).unwrap();

        ensure_unpacked(&dir, &payload, &hash).unwrap();
        assert!(is_complete(&dir, &hash));
        assert_eq!(fs::read_to_string(dir.join("main.js")).unwrap(), "1");
        assert_eq!(fs::read_to_string(dir.join("data/x.txt")).unwrap(), "x");
        // Finished: a second call does nothing.
        ensure_unpacked(&dir, &payload, &hash).unwrap();
        fs::remove_dir_all(root).ok();
    }

    #[test]
    fn many_at_once_agree_on_one_directory() {
        let root = scratch("race");
        let payload = make_v2_payload(
            "1.2.3",
            "main.js",
            &[file("main.js", "1"), file("b.js", "2")],
        )
        .unwrap();
        let hash = sha256_hex(&payload);
        let dir = root.join("app");
        let threads: Vec<_> = (0..8)
            .map(|_| {
                let (dir, payload, hash) = (dir.clone(), payload.clone(), hash.clone());
                std::thread::spawn(move || ensure_unpacked(&dir, &payload, &hash))
            })
            .collect();
        for thread in threads {
            thread.join().unwrap().unwrap();
        }
        assert!(is_complete(&dir, &hash));
        let left: Vec<_> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            left,
            [std::ffi::OsString::from("app")],
            "temporary directories left: {left:?}"
        );
        fs::remove_dir_all(root).ok();
    }
}
