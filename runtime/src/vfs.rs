//! The embedded file system: the files a compiled program carries, read where they are -- at the
//! end of the executable -- and never unpacked.
//!
//! `xmas compile` writes a payload of format 3 (see [`crate::pack`]): an index, then every file one
//! after the other, each stored as it is or deflated. At startup only the trailer and the index are
//! read. The files appear under one virtual directory, the **root**: the executable's own path with
//! `.xmasfs` added (`/usr/local/bin/eta` carries `/usr/local/bin/eta.xmasfs/main.js`). Nothing is on
//! disk there; every reader in the runtime asks this module first:
//!
//! - `fs` and `fs/promises` (readFile, readdir, stat, lstat, exists, access, realpath, open + read,
//!   createReadStream) answer from the index and the executable's bytes;
//! - the module loader and the resolver (`import`, `require`, a computed `import()`, a chunk), and
//!   `new Worker(url)`;
//! - a write of any kind to a path under the root fails with `EROFS`.
//!
//! What has to be a real file -- a program to spawn, a library to `dlopen` -- is written out on
//! demand, one file at a time, by [`real_path`]: into `<cache>/xmas/embed/<xmas version>-<payload
//! hash>/<its path>`, through a temporary file and a rename, with its executable bit. A program that
//! only reads writes nothing anywhere.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};

/// One file of the index.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct IndexFile {
    /// Its path under the root, `/`-separated.
    pub path: String,
    /// Where its bytes start, from the start of the data.
    pub offset: u64,
    /// Its length.
    pub size: u64,
    /// The length of what is stored: `size` when stored as it is, less when deflated.
    pub stored: u64,
    /// Stored as a raw deflate stream.
    #[serde(default)]
    pub deflate: bool,
    /// Has the executable bits.
    #[serde(default)]
    pub exec: bool,
}

/// The index at the front of a format-3 payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Index {
    pub format: u32,
    /// The xmas that packed it.
    pub xmas: String,
    /// The entry module, a path under the root.
    pub entry: String,
    /// The SHA-256 of the payload's data and names, in hex: the name of the directory a file is
    /// written out to.
    pub hash: String,
    pub files: Vec<IndexFile>,
    /// Directories with nothing in them (the others follow from the files).
    #[serde(default)]
    pub dirs: Vec<String>,
}

/// What a path under the root is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Meta {
    pub is_dir: bool,
    pub size: u64,
    pub exec: bool,
}

/// An open embedded file: its bytes and the position a read continues from.
type OpenFile = (Arc<Vec<u8>>, u64);

/// A program, its arguments and its working directory, as a process is started with them.
pub type Spawn = (String, Vec<String>, Option<String>);

pub struct Vfs {
    /// The root, as the platform spells it.
    root: PathBuf,
    /// The root as a comparison key: `/`-separated, lower case on windows.
    key: String,
    files: HashMap<String, IndexFile>,
    /// Every directory (`""` is the root) and what is in it: name, and whether it is a directory.
    dirs: HashMap<String, Vec<(String, bool)>>,
    exe: File,
    /// Where the data starts in the executable.
    data: u64,
    hash: String,
    version: String,
    entry: String,
    /// Open descriptors on embedded files.
    fds: Mutex<HashMap<i32, OpenFile>>,
}

static VFS: OnceLock<Vfs> = OnceLock::new();

/// The embedded file system of this process, if it runs a compiled program.
#[inline]
pub fn get() -> Option<&'static Vfs> {
    VFS.get()
}

/// Make `vfs` this process's embedded file system. Once only.
pub fn install(vfs: Vfs) -> &'static Vfs {
    let _ = VFS.set(vfs);
    VFS.get().expect("just set")
}

/// The root for an executable: its canonical path with `.xmasfs` added.
pub fn root_for(exe: &Path) -> PathBuf {
    let exe = crate::paths::canonicalize(exe).unwrap_or_else(|_| exe.to_path_buf());
    let mut name = exe
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| "xmas".into());
    name.push(".xmasfs");
    exe.with_file_name(name)
}

fn key_of(text: &str) -> String {
    let text = crate::paths::strip_verbatim(text).replace('\\', "/");
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

/// `path` with `.` and `..` taken out, `/`-separated, without a trailing slash.
fn normalize(text: &str) -> String {
    let text = text.replace('\\', "/");
    let absolute = text.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| *last != "..")
                    && !parts
                        .last()
                        .is_some_and(|l| l.ends_with(':') && parts.len() == 1)
                {
                    parts.pop();
                } else if !absolute && parts.is_empty() {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

impl Vfs {
    /// The embedded file system of the payload whose index is `index`, read from `exe` with the data
    /// starting at `data`.
    pub fn new(exe_path: &Path, exe: File, data: u64, index: Index) -> Vfs {
        let root = root_for(exe_path);
        let key = key_of(&normalize(&root.to_string_lossy()));
        let mut dirs: BTreeMap<String, BTreeMap<String, bool>> = BTreeMap::new();
        dirs.entry(String::new()).or_default();
        let add_dir = |dirs: &mut BTreeMap<String, BTreeMap<String, bool>>, path: &str| {
            let mut current = String::new();
            for part in path.split('/').filter(|p| !p.is_empty()) {
                dirs.entry(current.clone())
                    .or_default()
                    .insert(part.to_owned(), true);
                if !current.is_empty() {
                    current.push('/');
                }
                current.push_str(part);
                dirs.entry(current.clone()).or_default();
            }
        };
        for dir in &index.dirs {
            add_dir(&mut dirs, dir);
        }
        let mut files = HashMap::with_capacity(index.files.len());
        for file in index.files {
            let (parent, name) = match file.path.rsplit_once('/') {
                Some((parent, name)) => (parent.to_owned(), name.to_owned()),
                None => (String::new(), file.path.clone()),
            };
            add_dir(&mut dirs, &parent);
            dirs.entry(parent).or_default().insert(name, false);
            let lookup = if cfg!(windows) {
                file.path.to_lowercase()
            } else {
                file.path.clone()
            };
            files.insert(lookup, file);
        }
        let dirs = dirs
            .into_iter()
            .map(|(dir, children)| {
                let dir = if cfg!(windows) {
                    dir.to_lowercase()
                } else {
                    dir
                };
                (dir, children.into_iter().collect())
            })
            .collect();
        Vfs {
            root,
            key,
            files,
            dirs,
            exe,
            data,
            hash: index.hash,
            version: index.xmas,
            entry: index.entry,
            fds: Mutex::new(HashMap::new()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The entry module's path.
    pub fn entry(&self) -> PathBuf {
        self.native(&self.entry)
    }

    /// `rel` (a path under the root) as the platform spells a path.
    fn native(&self, rel: &str) -> PathBuf {
        if rel.is_empty() {
            return self.root.clone();
        }
        let mut path = self.root.clone();
        for part in rel.split('/') {
            path.push(part);
        }
        path
    }

    /// The path under the root `path` names, or `None` for a path outside it. `""` is the root.
    pub fn relative(&self, path: &Path) -> Option<String> {
        let text = path.to_string_lossy();
        // Cheap refusal first: most paths a process touches are nowhere near the root.
        if !text.contains(".xmasfs") {
            return None;
        }
        let text = text.strip_prefix("file://").unwrap_or(&text);
        let normal = normalize(&crate::paths::strip_verbatim(text));
        let key = key_of(&normal);
        let rest = key.strip_prefix(&self.key)?;
        if !(rest.is_empty() || rest.starts_with('/')) {
            return None;
        }
        // Keep the spelling the caller used (it matters on windows only for display).
        let start = normal.len() - rest.len();
        Some(normal[start..].trim_start_matches('/').to_owned())
    }

    fn lookup_key(rel: &str) -> String {
        if cfg!(windows) {
            rel.to_lowercase()
        } else {
            rel.to_owned()
        }
    }

    fn file(&self, rel: &str) -> Option<&IndexFile> {
        self.files.get(&Self::lookup_key(rel))
    }

    fn dir(&self, rel: &str) -> Option<&Vec<(String, bool)>> {
        self.dirs.get(&Self::lookup_key(rel))
    }

    fn meta_rel(&self, rel: &str) -> io::Result<Meta> {
        if let Some(file) = self.file(rel) {
            return Ok(Meta {
                is_dir: false,
                size: file.size,
                exec: file.exec,
            });
        }
        if self.dir(rel).is_some() {
            return Ok(Meta {
                is_dir: true,
                size: 0,
                exec: true,
            });
        }
        Err(not_found(rel))
    }

    /// The bytes of the file at `rel`.
    fn read_rel(&self, rel: &str) -> io::Result<Vec<u8>> {
        let Some(file) = self.file(rel) else {
            return Err(if self.dir(rel).is_some() {
                io::Error::new(io::ErrorKind::IsADirectory, format!("{rel} is a directory"))
            } else {
                not_found(rel)
            });
        };
        let mut stored = vec![0u8; file.stored as usize];
        read_at(&self.exe, &mut stored, self.data + file.offset)?;
        if !file.deflate {
            return Ok(stored);
        }
        let mut out = Vec::with_capacity(file.size as usize);
        flate2::read::DeflateDecoder::new(&stored[..]).read_to_end(&mut out)?;
        Ok(out)
    }

    /// Where `rel` is written out to.
    fn extracted(&self, rel: &str) -> PathBuf {
        let mut path = crate::pack::cache_root()
            .join("embed")
            .join(crate::pack::app_dir_name(&self.version, &self.hash));
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            path.push(part);
        }
        path
    }

    /// A real file (or directory) with what `rel` holds.
    fn extract_rel(&self, rel: &str) -> io::Result<PathBuf> {
        let target = self.extracted(rel);
        if let Some(file) = self.file(rel) {
            if std::fs::metadata(&target)
                .is_ok_and(|meta| meta.is_file() && meta.len() == file.size)
            {
                return Ok(target);
            }
            let data = self.read_rel(rel)?;
            write_atomically(&target, &data, file.exec)?;
            return Ok(target);
        }
        let Some(children) = self.dir(rel) else {
            return Err(not_found(rel));
        };
        std::fs::create_dir_all(&target)?;
        for (name, _) in children.clone() {
            let child = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            self.extract_rel(&child)?;
        }
        Ok(target)
    }
}

fn not_found(rel: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("{rel} is not in the embedded file system"),
    )
}

/// The error a write under the root gets.
pub fn read_only() -> io::Error {
    #[cfg(all(unix, feature = "libc"))]
    {
        io::Error::from_raw_os_error(libc::EROFS)
    }
    #[cfg(not(all(unix, feature = "libc")))]
    {
        io::Error::new(io::ErrorKind::ReadOnlyFilesystem, "read-only file system")
    }
}

#[cfg(unix)]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    file.read_exact_at(buffer, offset)
}

#[cfg(windows)]
fn read_at(file: &File, mut buffer: &mut [u8], mut offset: u64) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buffer.is_empty() {
        let n = file.seek_read(buffer, offset)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buffer = &mut buffer[n..];
        offset += n as u64;
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn read_at(file: &File, buffer: &mut [u8], offset: u64) -> io::Result<()> {
    use std::io::{Seek, SeekFrom};
    let mut file = file.try_clone()?;
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buffer)
}

/// Write `data` to `target` so that `target` is either missing or whole: into a temporary file
/// beside it, then one rename. Two processes doing it at once write the same bytes; the second
/// rename replaces the first's file with an identical one.
fn write_atomically(target: &Path, data: &[u8], exec: bool) -> io::Result<()> {
    use std::io::Write;
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::other("no parent directory"))?;
    std::fs::create_dir_all(parent)?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temp = parent.join(format!(".{name}.tmp-{}", unique()));
    let written = (|| {
        let mut file = File::create(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                &temp,
                std::fs::Permissions::from_mode(if exec { 0o755 } else { 0o644 }),
            )?;
        }
        #[cfg(not(unix))]
        let _ = exec;
        std::fs::rename(&temp, target)
    })();
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        // On windows a file in use cannot be replaced; one with the same length is the same file.
        if std::fs::metadata(target).is_ok_and(|meta| meta.len() == data.len() as u64) {
            return Ok(());
        }
        return Err(error);
    }
    Ok(())
}

fn unique() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}-{n}", std::process::id())
}

// ─── what the rest of the runtime calls ─────────────────────────────────────
//
// Each answers `None` for a path outside the root (or when no program is embedded), and the caller
// goes on to the real file system.

/// The path under the root `path` names, with the file system it is in.
#[inline]
fn ours(path: &Path) -> Option<(&'static Vfs, String)> {
    let vfs = get()?;
    let rel = vfs.relative(path)?;
    Some((vfs, rel))
}

/// Whether `path` is under the root.
pub fn contains(path: impl AsRef<Path>) -> bool {
    ours(path.as_ref()).is_some()
}

pub fn read(path: impl AsRef<Path>) -> Option<io::Result<Vec<u8>>> {
    let (vfs, rel) = ours(path.as_ref())?;
    Some(vfs.read_rel(&rel))
}

pub fn read_to_string(path: impl AsRef<Path>) -> Option<io::Result<String>> {
    Some(read(path)?.and_then(|bytes| {
        String::from_utf8(bytes).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            )
        })
    }))
}

pub fn metadata(path: impl AsRef<Path>) -> Option<io::Result<Meta>> {
    let (vfs, rel) = ours(path.as_ref())?;
    Some(vfs.meta_rel(&rel))
}

/// A directory's entries: name, and whether it is a directory.
pub fn read_dir(path: impl AsRef<Path>) -> Option<io::Result<Vec<(String, bool)>>> {
    let (vfs, rel) = ours(path.as_ref())?;
    Some(match vfs.dir(&rel) {
        Some(children) => Ok(children.clone()),
        None if vfs.file(&rel).is_some() => Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("{rel} is not a directory"),
        )),
        None => Err(not_found(&rel)),
    })
}

/// The canonical spelling of `path`, if it exists: there are no links under the root.
pub fn canonicalize(path: impl AsRef<Path>) -> Option<io::Result<PathBuf>> {
    let (vfs, rel) = ours(path.as_ref())?;
    Some(vfs.meta_rel(&rel).map(|_| vfs.native(&rel)))
}

/// A real file for `path`: itself outside the root, written out (once) for one under it.
pub fn real_path(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    let path = path.as_ref();
    match ours(path) {
        Some((vfs, rel)) => vfs.extract_rel(&rel),
        None => Ok(path.to_path_buf()),
    }
}

/// What a process is started with, with every embedded path in it written out to a real one: the
/// program, the working directory, and an argument that is exactly the path of an embedded file.
/// `None` when nothing in it is embedded (the common case, and free).
pub fn for_spawn(
    program: &str,
    args: &[String],
    cwd: Option<&str>,
) -> Result<Option<Spawn>, String> {
    let Some(vfs) = get() else { return Ok(None) };
    let embedded = |text: &str| vfs.relative(Path::new(text));
    if embedded(program).is_none()
        && cwd.is_none_or(|c| embedded(c).is_none())
        && args.iter().all(|a| embedded(a).is_none())
    {
        return Ok(None);
    }
    let out = |rel: String, what: &str, text: &str| {
        vfs.extract_rel(&rel)
            .map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| {
                format!("ENOENT: {what} '{text}' from the embedded file system: {error}")
            })
    };
    let program = match embedded(program) {
        Some(rel) => out(rel, "spawn", program)?,
        None => program.to_owned(),
    };
    let cwd = match cwd {
        Some(dir) => Some(match embedded(dir) {
            Some(rel) => out(rel, "chdir", dir)?,
            None => dir.to_owned(),
        }),
        None => None,
    };
    let mut real_args = Vec::with_capacity(args.len());
    for arg in args {
        real_args.push(match embedded(arg) {
            Some(rel) if vfs.file(&rel).is_some() => out(rel, "spawn argument", arg)?,
            _ => arg.clone(),
        });
    }
    Ok(Some((program, real_args, cwd)))
}

/// `Some(EROFS)` for a path under the root, which nothing writes to.
pub fn deny_write(path: impl AsRef<Path>) -> Option<io::Error> {
    ours(path.as_ref()).map(|_| read_only())
}

/// [`Path::is_file`], embedded files included.
pub fn is_file(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match metadata(path) {
        Some(meta) => meta.is_ok_and(|m| !m.is_dir),
        None => path.is_file(),
    }
}

/// [`Path::is_dir`], embedded directories included.
pub fn is_dir(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match metadata(path) {
        Some(meta) => meta.is_ok_and(|m| m.is_dir),
        None => path.is_dir(),
    }
}

/// [`Path::exists`], embedded paths included.
pub fn exists(path: impl AsRef<Path>) -> bool {
    let path = path.as_ref();
    match metadata(path) {
        Some(meta) => meta.is_ok(),
        None => path.exists(),
    }
}

/// [`std::fs::read_to_string`], embedded files included.
pub fn fs_read_to_string(path: impl AsRef<Path>) -> io::Result<String> {
    let path = path.as_ref();
    read_to_string(path).unwrap_or_else(|| std::fs::read_to_string(path))
}

/// [`std::fs::read`], embedded files included.
pub fn fs_read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {
    let path = path.as_ref();
    read(path).unwrap_or_else(|| std::fs::read(path))
}

/// The names in a directory, embedded ones included, as paths.
pub fn fs_read_dir_paths(path: impl AsRef<Path>) -> io::Result<Vec<PathBuf>> {
    let path = path.as_ref();
    match read_dir(path) {
        Some(entries) => Ok(entries?
            .into_iter()
            .map(|(name, _)| path.join(name))
            .collect()),
        None => Ok(std::fs::read_dir(path)?
            .flatten()
            .map(|e| e.path())
            .collect()),
    }
}

// ─── descriptors ─────────────────────────────────────────────────────────────

/// Descriptors on embedded files are numbered from here, far above what the OS hands out.
const FD_BASE: i32 = 0x4000_0000;

/// Open an embedded file for reading. A write flag gets `EROFS`.
pub fn open(path: impl AsRef<Path>, write: bool) -> Option<io::Result<i32>> {
    let (vfs, rel) = ours(path.as_ref())?;
    if write {
        return Some(Err(read_only()));
    }
    Some(vfs.read_rel(&rel).map(|data| {
        static NEXT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(FD_BASE);
        let fd = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        vfs.fds
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(fd, (Arc::new(data), 0));
        fd
    }))
}

fn is_ours(fd: i32) -> Option<&'static Vfs> {
    if fd < FD_BASE {
        return None;
    }
    get()
}

fn bad_fd() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "EBADF: bad file descriptor")
}

/// Read from an embedded descriptor: at `position` when it is one (leaving the offset), else at the
/// offset, moving it.
pub fn read_fd(fd: i32, length: usize, position: f64) -> Option<io::Result<Vec<u8>>> {
    let vfs = is_ours(fd)?;
    let mut fds = vfs.fds.lock().unwrap_or_else(|p| p.into_inner());
    let Some((data, offset)) = fds.get_mut(&fd) else {
        return Some(Err(bad_fd()));
    };
    let at = if position >= 0.0 {
        position as u64
    } else {
        *offset
    };
    let start = (at as usize).min(data.len());
    let end = start.saturating_add(length).min(data.len());
    let out = data[start..end].to_vec();
    if position < 0.0 {
        *offset = end as u64;
    }
    Some(Ok(out))
}

pub fn fstat(fd: i32) -> Option<io::Result<Meta>> {
    let vfs = is_ours(fd)?;
    let fds = vfs.fds.lock().unwrap_or_else(|p| p.into_inner());
    Some(match fds.get(&fd) {
        Some((data, _)) => Ok(Meta {
            is_dir: false,
            size: data.len() as u64,
            exec: false,
        }),
        None => Err(bad_fd()),
    })
}

pub fn close(fd: i32) -> Option<io::Result<()>> {
    let vfs = is_ours(fd)?;
    let mut fds = vfs.fds.lock().unwrap_or_else(|p| p.into_inner());
    Some(fds.remove(&fd).map(|_| ()).ok_or_else(bad_fd))
}

/// `EROFS` for a write, truncate or sync on an embedded descriptor.
pub fn deny_fd(fd: i32) -> Option<io::Error> {
    is_ours(fd).map(|_| read_only())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        assert_eq!(normalize("/a/b/../c/./d/"), "/a/c/d");
        assert_eq!(normalize(r"C:\a\b\..\c"), "C:/a/c");
        assert_eq!(normalize("/a/.."), "/");
        assert_eq!(normalize("a/../../b"), "../b");
    }
}
