//! Single-file executables: a program carried at the end of a runtime binary.
//!
//! `xmas compile` appends a payload to a copy of a runtime binary (the "stub") and ends the file
//! with a 16-byte trailer:
//!
//! ```text
//!   [ stub ][ payload: tar.gz ][ payload_len: u64 LE ][ b"XMASPK2\0" ]
//! ```
//!
//! The stub is untouched: an ELF or Mach-O loader maps only what its headers name, and a PE file
//! keeps the bytes past its last section as an "overlay" no loader reads. (On macOS the linker's
//! ad-hoc signature covers the stub and nothing after it, so the result runs as it is.)
//!
//! The payload is a gzip-compressed tar whose first entry is the manifest, `.xmas-pack.json`
//! ([`Manifest`]): which file is the entry, and whether the program can run from memory.
//!
//! - **From memory** (`memory: true`): the payload is the manifest and one JavaScript file. Nothing
//!   is written anywhere: the source goes straight to the module loader under a name made from the
//!   executable's own path (`/usr/local/bin/eta` runs `/usr/local/bin/eta.js`), which is what
//!   `import.meta.url`, `import.meta.filename` and a stack trace say.
//! - **Unpacked** (chunks, assets, a `node_modules`): the payload is unpacked once into
//!   `<cache>/xmas/apps/<xmas version>-<sha256(payload)[..16]>/`, where `<cache>` is the platform's
//!   cache directory (`$XDG_CACHE_HOME` or `~/.cache`, `~/Library/Caches`, `%LOCALAPPDATA%`;
//!   `XMAS_CACHE_DIR` overrides it). It is unpacked into a sibling temporary directory, marked
//!   complete, and renamed into place in one step, so a run that is killed half way, or two that
//!   start together, never leave a directory that looks finished and is not. A directory that is
//!   there without its mark is replaced.
//!
//! Either way the working directory is the user's: nothing here changes it. A program finds its
//! own files through `import.meta.dirname` / `import.meta.url`. `process.argv` is laid out as node
//! and bun lay it out for a program: `[execPath, <entry>, ...arguments]`.
//!
//! The older format, `XMASPKG\0` (a tar.gz with `main.js` at its root, from xmas 0.10 and earlier),
//! still runs, as it always did: unpacked under `~/.xmas/apps/<sha256[..16]>/` and run from there,
//! with that directory as the working directory. Only the unpacking is new: it is atomic too.
//!
//! The reading side lives here, not behind the `compile` feature: the embed builds, which have no
//! bundler, are what a program is packed onto.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tar::{Archive, Builder, Header};

/// The trailer's magic for this format.
pub const MAGIC: &[u8; 8] = b"XMASPK2\0";
/// The trailer's magic for the format before it: `main.js` at the root, run with a chdir.
pub const LEGACY_MAGIC: &[u8; 8] = b"XMASPKG\0";
const TRAILER: u64 = 16; // u64 payload_len (8) + magic (8)
/// The payload's first entry.
pub const MANIFEST: &str = ".xmas-pack.json";
/// Written last into an unpacked directory, holding the payload's whole SHA-256: a directory
/// without it, or with another hash in it, is not finished.
pub const COMPLETE: &str = ".xmas-complete";
/// The format the manifest declares.
pub const FORMAT: u32 = 2;

/// What the payload says about itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Manifest {
    /// [`FORMAT`].
    pub format: u32,
    /// The xmas that packed it, for a person reading the manifest.
    pub xmas: String,
    /// The entry module, a path inside the payload (`main.js`).
    pub entry: String,
    /// The payload is the entry and nothing else: run it from memory, unpack nothing.
    pub memory: bool,
}

/// One file of a payload.
#[derive(Debug, Clone)]
pub struct PackFile {
    /// Its path inside the payload, `/`-separated (`chunk-1a2b.js`, `node_modules/a/index.js`).
    pub name: String,
    pub data: Vec<u8>,
    /// Unpacked with the executable bits on (a package's `bin`).
    pub executable: bool,
}

/// Which trailer a binary ends with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Current,
    Legacy,
}

// ─── running ──────────────────────────────────────────────────────────────────

/// If the running binary carries a program, run it and return Some(exit code). None for a plain
/// xmas binary. `version` is xmas's (the binary's, not this crate's): it is in the name of every
/// directory a program is unpacked to, so two versions of xmas never share one.
pub fn try_run_embedded(version: &str) -> Option<Result<i32, String>> {
    let exe = std::env::current_exe().ok()?;
    let (kind, payload) = read_payload(&exe).ok().flatten()?;
    Some(match kind {
        Kind::Current => run(&exe, &payload, version),
        Kind::Legacy => run_legacy(&payload),
    })
}

/// The payload at the end of the file at `exe`, if it has one. Only the trailer and the payload are
/// read, not the binary in front of them.
pub fn read_payload(exe: &Path) -> io::Result<Option<(Kind, Vec<u8>)>> {
    let mut file = File::open(exe)?;
    let size = file.metadata()?.len();
    if size < TRAILER {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(size - TRAILER))?;
    let mut trailer = [0u8; TRAILER as usize];
    file.read_exact(&mut trailer)?;
    let kind = match &trailer[8..] {
        magic if magic == MAGIC => Kind::Current,
        magic if magic == LEGACY_MAGIC => Kind::Legacy,
        _ => return Ok(None),
    };
    let len = u64::from_le_bytes(trailer[..8].try_into().expect("eight bytes"));
    let Some(start) = (size - TRAILER).checked_sub(len) else {
        return Ok(None);
    };
    file.seek(SeekFrom::Start(start))?;
    let mut payload = vec![0u8; len as usize];
    file.read_exact(&mut payload)?;
    Ok(Some((kind, payload)))
}

fn run(exe: &Path, payload: &[u8], version: &str) -> Result<i32, String> {
    // A bundle is JavaScript already; nothing it loads is worth a node_modules/.xmas of its own.
    crate::compile_cache::disable();
    let mut archive = Archive::new(GzDecoder::new(payload));
    let mut entries = archive.entries().map_err(|e| format!("embedded program: {e}"))?;
    let manifest = match entries.next() {
        Some(Ok(mut first)) if first.path().is_ok_and(|p| p == Path::new(MANIFEST)) => {
            let mut text = String::new();
            first
                .read_to_string(&mut text)
                .map_err(|e| format!("embedded program: {MANIFEST}: {e}"))?;
            serde_json::from_str::<Manifest>(&text)
                .map_err(|e| format!("embedded program: {MANIFEST}: {e}"))?
        }
        _ => return Err(format!("embedded program: the payload does not start with {MANIFEST}")),
    };

    if manifest.memory {
        // The entry is the payload's second file, and its only other one.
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
    let parent = dir.parent().ok_or_else(|| format!("{} has no parent", dir.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
    sweep(parent);

    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let temp = parent.join(format!(".{name}.tmp-{}", unique()));
    let unpacked = (|| -> Result<(), String> {
        fs::create_dir(&temp).map_err(|e| format!("mkdir {}: {e}", temp.display()))?;
        Archive::new(GzDecoder::new(payload))
            .unpack(&temp)
            .map_err(|e| format!("unpack into {}: {e}", temp.display()))?;
        let mut mark = File::create(temp.join(COMPLETE)).map_err(|e| format!("{COMPLETE}: {e}"))?;
        mark.write_all(hash.as_bytes()).map_err(|e| format!("{COMPLETE}: {e}"))?;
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
    let Ok(entries) = fs::read_dir(parent) else { return };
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

/// The payload for `entry` and `files` (the entry among them): the manifest first, the entry next,
/// the rest after it in name order. Every timestamp is zero, so one program is one payload, and so
/// one directory, however often it is compiled.
pub fn make_payload(version: &str, entry: &str, files: &[PackFile]) -> Result<Vec<u8>, String> {
    let Some(main) = files.iter().find(|file| file.name == entry) else {
        return Err(format!("the payload has no {entry}"));
    };
    let memory = files.len() == 1;
    let manifest = Manifest {
        format: FORMAT,
        xmas: version.to_owned(),
        entry: entry.to_owned(),
        memory,
    };
    let manifest = serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?;

    let mut tar = Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
    append(&mut tar, MANIFEST, &manifest, false)?;
    append(&mut tar, &main.name, &main.data, main.executable)?;
    let mut rest: Vec<&PackFile> = files.iter().filter(|file| file.name != entry).collect();
    rest.sort_by(|a, b| a.name.cmp(&b.name));
    for file in rest {
        append(&mut tar, &file.name, &file.data, file.executable)?;
    }
    let gz = tar.into_inner().map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())
}

/// Append `payload` and the trailer to the file at `exe_path`.
pub fn append_payload_to_exe(exe_path: &Path, payload: &[u8]) -> Result<(), String> {
    let mut f = fs::OpenOptions::new()
        .append(true)
        .open(exe_path)
        .map_err(|e| format!("open {}: {e}", exe_path.display()))?;
    f.write_all(payload).map_err(|e| e.to_string())?;
    f.write_all(&(payload.len() as u64).to_le_bytes()).map_err(|e| e.to_string())?;
    f.write_all(MAGIC).map_err(|e| e.to_string())?;
    Ok(())
}

/// The manifest and the file names of a payload, for `xmas compile` to report and for tests.
pub fn list_payload(payload: &[u8]) -> Result<(Manifest, Vec<String>), String> {
    let mut archive = Archive::new(GzDecoder::new(payload));
    let mut manifest = None;
    let mut names = Vec::new();
    for entry in archive.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let name = entry.path().map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
        if name == MANIFEST {
            let mut text = String::new();
            entry.read_to_string(&mut text).map_err(|e| e.to_string())?;
            manifest = Some(serde_json::from_str(&text).map_err(|e| e.to_string())?);
        } else {
            names.push(name);
        }
    }
    Ok((manifest.ok_or_else(|| format!("no {MANIFEST}"))?, names))
}

fn append<W: Write>(tar: &mut Builder<W>, name: &str, data: &[u8], executable: bool) -> Result<(), String> {
    let mut header = Header::new_gnu();
    header.set_size(data.len() as u64);
    header.set_mode(if executable { 0o755 } else { 0o644 });
    header.set_mtime(0);
    header.set_entry_type(tar::EntryType::Regular);
    tar.append_data(&mut header, name, data)
        .map_err(|e| format!("{name}: {e}"))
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
        PackFile { name: name.into(), data: data.as_bytes().to_vec(), executable: false }
    }

    #[test]
    fn one_file_is_run_from_memory_more_are_unpacked() {
        let one = make_payload("1.2.3", "main.js", &[file("main.js", "1")]).unwrap();
        let (manifest, names) = list_payload(&one).unwrap();
        assert!(manifest.memory);
        assert_eq!(names, ["main.js"]);

        let two = make_payload("1.2.3", "main.js", &[file("z.txt", "z"), file("main.js", "1"), file("a.js", "a")]).unwrap();
        let (manifest, names) = list_payload(&two).unwrap();
        assert!(!manifest.memory);
        assert_eq!(names, ["main.js", "a.js", "z.txt"]);
        assert_eq!(manifest.xmas, "1.2.3");
    }

    #[test]
    fn the_same_program_is_the_same_payload() {
        let files = [file("main.js", "1"), file("b.txt", "b")];
        assert_eq!(make_payload("1.2.3", "main.js", &files).unwrap(), make_payload("1.2.3", "main.js", &files).unwrap());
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
        let payload = make_payload("1.2.3", "main.js", &[file("main.js", "1"), file("data/x.txt", "x")]).unwrap();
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
        let payload = make_payload("1.2.3", "main.js", &[file("main.js", "1"), file("b.js", "2")]).unwrap();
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
        let left: Vec<_> = fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from("app")], "temporary directories left: {left:?}");
        fs::remove_dir_all(root).ok();
    }
}
