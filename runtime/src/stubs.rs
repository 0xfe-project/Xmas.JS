//! The binaries `xmas compile` packs a program onto: the embed builds of a release.
//!
//! A release ships every target in three builds (release.yml). Two of them are made to carry a
//! program: **full-embed** (all of the runtime: xmas:ffi, xmas:sqlite, xmas:image; no bundler) and
//! **small-embed** (no FFI, no xmas:sqlite, no xmas:image). The standalone build is never a stub: it
//! has the bundler, rolldown and tokio, which a packed program never runs.
//!
//! A stub is downloaded from the GitHub release of this xmas's own tag, checked against the
//! release's `SHA256SUMS`, and kept in `<cache>/xmas/stubs/<tag>/<target>/<build>/` (see
//! [`crate::pack::cache_root`]), so it is downloaded once.
//!
//! `XMAS_RELEASE_BASE` points the download somewhere else: a URL the asset names are appended to,
//! or a local directory holding them (a mirror, or a test's fake release).

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::pack;

/// The repository the releases are published from.
pub const REPOSITORY: &str = "0xfe-project/Xmas.JS";

/// The targets a release has stubs for, each built on a runner of its own kind.
pub const TARGETS: &[&str] = &[
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

/// Which embed build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    FullEmbed,
    SmallEmbed,
}

impl Build {
    /// The build's name, as in its release assets and its `xmas --version`.
    pub fn name(self) -> &'static str {
        match self {
            Build::FullEmbed => "full-embed",
            Build::SmallEmbed => "small-embed",
        }
    }
}

/// The target this binary was built for, if a release has stubs for it.
pub fn host_target() -> Option<&'static str> {
    let host = match (std::env::consts::ARCH, std::env::consts::OS) {
        ("x86_64", "linux") => "x86_64-unknown-linux-gnu",
        ("aarch64", "linux") => "aarch64-unknown-linux-gnu",
        ("x86_64", "macos") => "x86_64-apple-darwin",
        ("aarch64", "macos") => "aarch64-apple-darwin",
        ("x86_64", "windows") => "x86_64-pc-windows-msvc",
        _ => return None,
    };
    Some(host)
}

pub fn is_windows(target: &str) -> bool {
    target.contains("-windows-")
}

/// The release an xmas of `version` came from: `built_under`, the tag the release workflow built it
/// under (its `XMAS_RELEASE_TAG`), else `v<version>`.
pub fn release_tag(version: &str, built_under: Option<&str>) -> String {
    match built_under {
        Some(tag) if tag.starts_with('v') => tag.to_owned(),
        _ => format!("v{version}"),
    }
}

/// The archive a release ships `build` for `target` in.
pub fn asset_name(build: Build, tag: &str, target: &str) -> String {
    let ext = if is_windows(target) { "zip" } else { "tar.gz" };
    format!("xmas-{}-{tag}-{target}.{ext}", build.name())
}

/// The stub for `build` on `target` from release `tag`: from the cache, or downloaded, checked and
/// cached. `say` is told what is happening.
pub fn fetch(build: Build, target: &str, tag: &str, say: &dyn Fn(&str)) -> Result<PathBuf, String> {
    if !TARGETS.contains(&target) {
        return Err(format!("no release has a stub for {target}; the targets are {}", TARGETS.join(", ")));
    }
    let binary = if is_windows(target) { "xmas.exe" } else { "xmas" };
    let dir = pack::cache_root().join("stubs").join(tag).join(target).join(build.name());
    let cached = dir.join(binary);
    if cached.is_file() {
        return Ok(cached);
    }

    let base = std::env::var("XMAS_RELEASE_BASE")
        .ok()
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| format!("https://github.com/{REPOSITORY}/releases/download/{tag}"));
    let asset = asset_name(build, tag, target);
    say(&format!("downloading {asset} from {base}"));
    let sums = get(&base, "SHA256SUMS")?;
    let sums = String::from_utf8_lossy(&sums);
    let expected = checksum_for(&sums, &asset)
        .ok_or_else(|| format!("{base}/SHA256SUMS has no line for {asset}"))?;
    let archive = get(&base, &asset)?;
    let actual = pack::sha256_hex(&archive);
    if !actual.eq_ignore_ascii_case(&expected) {
        return Err(format!("{asset}: SHA-256 is {actual}, SHA256SUMS says {expected}; not using it"));
    }
    let bytes = if asset.ends_with(".zip") {
        from_zip(&archive, binary)
    } else {
        from_tar_gz(&archive, binary)
    }
    .map_err(|e| format!("{asset}: {e}"))?;
    if let Some(found) = target_of(&bytes)
        && found != target
    {
        return Err(format!("{asset}: the binary inside is for {found}, not {target}"));
    }

    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
    // Written beside, then renamed: a cached stub is whole or not there.
    let temp = dir.join(format!(".{binary}.{}.tmp", std::process::id()));
    std::fs::write(&temp, &bytes).map_err(|e| format!("write {}: {e}", temp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755));
    }
    if let Err(error) = std::fs::rename(&temp, &cached) {
        let _ = std::fs::remove_file(&temp);
        if !cached.is_file() {
            return Err(format!("cannot cache {}: {error}", cached.display()));
        }
    }
    Ok(cached)
}

/// `name` under `base`: a URL, or a local directory.
fn get(base: &str, name: &str) -> Result<Vec<u8>, String> {
    if base.starts_with("http://") || base.starts_with("https://") {
        let url = format!("{}/{name}", base.trim_end_matches('/'));
        crate::host::block_on(crate::package::net::download(&url)).map_err(|e| format!("{e}"))
    } else {
        let path = Path::new(base.strip_prefix("file://").unwrap_or(base)).join(name);
        std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// The hash `sha256sum` wrote for `name`.
pub fn checksum_for(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        let file = file.trim_start();
        let file = file.strip_prefix('*').unwrap_or(file);
        (file == name).then(|| hash.to_owned())
    })
}

/// The file called `binary` in a release's `.tar.gz` (`xmas-…/xmas`).
pub fn from_tar_gz(archive: &[u8], binary: &str) -> Result<Vec<u8>, String> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in tar.entries().map_err(|e| e.to_string())? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path().map_err(|e| e.to_string())?.into_owned();
        if path.file_name().is_some_and(|n| n == binary) && entry.header().entry_type().is_file() {
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            return Ok(bytes);
        }
    }
    Err(format!("no {binary} in it"))
}

/// The file called `binary` in a release's `.zip` (`xmas-…/xmas.exe`). Stored and deflated
/// entries, which is what 7-Zip writes; no zip64, which a file this size never needs.
pub fn from_zip(archive: &[u8], binary: &str) -> Result<Vec<u8>, String> {
    let u16_at = |at: usize| -> Result<usize, String> {
        archive.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize).ok_or_else(|| "truncated".to_owned())
    };
    let u32_at = |at: usize| -> Result<usize, String> {
        archive
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or_else(|| "truncated".to_owned())
    };
    // The end of central directory record: the last one, within the 64 KiB a comment may take.
    let floor = archive.len().saturating_sub(22 + 0xffff);
    let end = (floor..archive.len().saturating_sub(21))
        .rev()
        .find(|&at| archive[at..at + 4] == [0x50, 0x4b, 0x05, 0x06])
        .ok_or("not a zip file")?;
    let count = u16_at(end + 10)?;
    let mut at = u32_at(end + 16)?;
    for _ in 0..count {
        if archive.get(at..at + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err("a bad central directory".into());
        }
        let method = u16_at(at + 10)?;
        let compressed = u32_at(at + 20)?;
        let size = u32_at(at + 24)?;
        let name_len = u16_at(at + 28)?;
        let skip = name_len + u16_at(at + 30)? + u16_at(at + 32)?;
        let local = u32_at(at + 42)?;
        let name = String::from_utf8_lossy(archive.get(at + 46..at + 46 + name_len).ok_or("truncated")?).into_owned();
        at += 46 + skip;
        if name.rsplit(['/', '\\']).next() != Some(binary) {
            continue;
        }
        if archive.get(local..local + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
            return Err("a bad local header".into());
        }
        let data = local + 30 + u16_at(local + 26)? + u16_at(local + 28)?;
        let raw = archive.get(data..data + compressed).ok_or("truncated")?;
        let bytes = match method {
            0 => raw.to_vec(),
            8 => {
                let mut out = Vec::with_capacity(size);
                flate2::read::DeflateDecoder::new(raw).read_to_end(&mut out).map_err(|e| e.to_string())?;
                out
            }
            other => return Err(format!("{name} is compressed with method {other}, which this reader does not know")),
        };
        if bytes.len() != size {
            return Err(format!("{name}: {} bytes, the directory says {size}", bytes.len()));
        }
        return Ok(bytes);
    }
    Err(format!("no {binary} in it"))
}

/// The target an executable is for, read from its header: ELF, 64-bit Mach-O, PE.
pub fn target_of(bytes: &[u8]) -> Option<&'static str> {
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32_at = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if bytes.starts_with(b"\x7fELF") {
        return match u16_at(18)? {
            0x3e => Some("x86_64-unknown-linux-gnu"),
            0xb7 => Some("aarch64-unknown-linux-gnu"),
            _ => None,
        };
    }
    if bytes.starts_with(&[0xcf, 0xfa, 0xed, 0xfe]) {
        return match u32_at(4)? {
            0x0100_0007 => Some("x86_64-apple-darwin"),
            0x0100_000c => Some("aarch64-apple-darwin"),
            _ => None,
        };
    }
    if bytes.starts_with(b"MZ") {
        let pe = u32_at(0x3c)? as usize;
        if bytes.get(pe..pe + 4)? != b"PE\0\0" {
            return None;
        }
        return match u16_at(pe + 4)? {
            0x8664 => Some("x86_64-pc-windows-msvc"),
            _ => None,
        };
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_are_read_as_sha256sum_writes_them() {
        let sums = "aa  xmas-full-embed-v1-x86_64-unknown-linux-gnu.tar.gz\nbb *xmas-small-embed-v1-x86_64-pc-windows-msvc.zip\n";
        assert_eq!(checksum_for(sums, "xmas-full-embed-v1-x86_64-unknown-linux-gnu.tar.gz").as_deref(), Some("aa"));
        assert_eq!(checksum_for(sums, "xmas-small-embed-v1-x86_64-pc-windows-msvc.zip").as_deref(), Some("bb"));
        assert_eq!(checksum_for(sums, "xmas-v1-x86_64-unknown-linux-gnu.tar.gz"), None);
    }

    #[test]
    fn asset_names_follow_the_release() {
        assert_eq!(
            asset_name(Build::FullEmbed, "v0.10.0", "aarch64-apple-darwin"),
            "xmas-full-embed-v0.10.0-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            asset_name(Build::SmallEmbed, "v0.10.0", "x86_64-pc-windows-msvc"),
            "xmas-small-embed-v0.10.0-x86_64-pc-windows-msvc.zip"
        );
    }

    #[test]
    fn this_binary_is_read_as_its_own_target() {
        let exe = std::fs::read(std::env::current_exe().unwrap()).unwrap();
        assert_eq!(target_of(&exe), host_target());
    }

    #[test]
    fn a_tiny_zip_is_read() {
        // `printf hello > xmas.exe && zip -X t.zip xmas.exe`, stored (method 0).
        let mut zip = Vec::new();
        let name = b"dir/xmas.exe";
        let data = b"hello";
        let crc = 0x3610a686u32;
        zip.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip.extend_from_slice(name);
        zip.extend_from_slice(data);
        let central = zip.len();
        zip.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        zip.extend_from_slice(&crc.to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes());
        zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&[0; 12]);
        zip.extend_from_slice(&0u32.to_le_bytes());
        zip.extend_from_slice(name);
        let size = zip.len() - central;
        zip.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
        zip.extend_from_slice(&(size as u32).to_le_bytes());
        zip.extend_from_slice(&(central as u32).to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        assert_eq!(from_zip(&zip, "xmas.exe").unwrap(), b"hello");
        assert!(from_zip(&zip, "xmas").is_err());
    }
}
