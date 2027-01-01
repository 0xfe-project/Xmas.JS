//! Canonical paths in the form the rest of the runtime names files by.
//!
//! `std::fs::canonicalize` on windows answers with a verbatim path: `\\?\D:\a\x.ts`, or
//! `\\?\UNC\server\share\x.ts` for a network share. Turned into a specifier (forward slashes) that is
//! `//?/D:/a/x.ts`, and that `?` reads as the start of a URL query to anything that looks for one:
//! the compiler took the extension from `//`, so every `.ts` file ran as plain JS, and
//! `import.meta.url` came out as `file:////?/D:/...`. Every canonicalize goes through here so no
//! verbatim prefix gets past this layer.

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};

/// `path` with a windows verbatim prefix taken off, in either slash direction:
/// `\\?\D:\x` → `D:\x`, `\\?\UNC\server\share\x` → `\\server\share\x`, and the same for
/// `//?/D:/x` and `//?/UNC/server/share/x`. Anything else, including a verbatim path that names no
/// drive or share (`\\?\Volume{...}\`), is returned unchanged.
pub fn strip_verbatim(path: &str) -> Cow<'_, str> {
    let (rest, slash) = if let Some(rest) = path.strip_prefix(r"\\?\") {
        (rest, '\\')
    } else if let Some(rest) = path.strip_prefix("//?/") {
        (rest, '/')
    } else {
        return Cow::Borrowed(path);
    };
    let unc = rest
        .get(..4)
        .filter(|head| {
            head.get(..3)
                .is_some_and(|unc| unc.eq_ignore_ascii_case("UNC"))
        })
        .filter(|head| head.ends_with(['\\', '/']));
    if unc.is_some() {
        return Cow::Owned(format!("{slash}{slash}{}", &rest[4..]));
    }
    let bytes = rest.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return Cow::Borrowed(rest);
    }
    Cow::Borrowed(path)
}

/// The path a `file:` URL that [`crate::meta::url_of`] made names, `None` for any other URL. The
/// inverse of `url_of`: `file:///a/b` is `/a/b`, `file:///D:/a` is `D:/a` (not `/D:/a`, which is no
/// path on windows), and `file://server/share/x` is the share `//server/share/x`.
pub fn path_of_file_url(url: &str) -> Option<Cow<'_, str>> {
    let rest = url.strip_prefix("file://")?;
    match rest.strip_prefix('/') {
        Some(after) if is_drive(after) => Some(Cow::Borrowed(after)),
        Some(_) => Some(Cow::Borrowed(rest)),
        None if rest.is_empty() || rest.starts_with("localhost/") => Some(Cow::Borrowed(
            rest.strip_prefix("localhost").unwrap_or(rest),
        )),
        None => Some(Cow::Owned(format!("//{rest}"))),
    }
}

/// Whether `path` starts with a drive, `D:` followed by a slash or nothing.
fn is_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes.get(2), None | Some(b'/') | Some(b'\\'))
}

/// `path` as a module specifier: no verbatim prefix, forward slashes only (a backslash is an escape
/// in the JS string the specifier becomes).
pub fn specifier(path: &Path) -> String {
    strip_verbatim(&path.to_string_lossy()).replace('\\', "/")
}

/// [`std::fs::canonicalize`], without the verbatim prefix windows puts on its answer.
pub fn canonicalize(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    // A path in a compiled program's embedded file system is its own canonical spelling.
    if let Some(answer) = crate::vfs::canonicalize(path.as_ref()) {
        return answer;
    }
    std::fs::canonicalize(path).map(plain)
}

/// The async [`canonicalize`].
pub async fn canonicalize_async(path: impl AsRef<Path>) -> io::Result<PathBuf> {
    if let Some(answer) = crate::vfs::canonicalize(path.as_ref()) {
        return answer;
    }
    tokio::fs::canonicalize(path).await.map(plain)
}

fn plain(path: PathBuf) -> PathBuf {
    match path.to_str() {
        Some(text) => match strip_verbatim(text) {
            Cow::Owned(stripped) => PathBuf::from(stripped),
            Cow::Borrowed(stripped) if stripped.len() != text.len() => PathBuf::from(stripped),
            Cow::Borrowed(_) => path,
        },
        // Not unicode: leave it as the OS spelled it rather than lose characters.
        None => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_verbatim_drive_path_loses_its_prefix() {
        assert_eq!(
            strip_verbatim(r"\\?\D:\a\eta\x.test.ts"),
            r"D:\a\eta\x.test.ts"
        );
        assert_eq!(
            strip_verbatim("//?/D:/a/eta/x.test.ts"),
            "D:/a/eta/x.test.ts"
        );
        assert_eq!(strip_verbatim(r"\\?\c:\"), r"c:\");
    }

    #[test]
    fn a_verbatim_unc_path_becomes_a_plain_share() {
        assert_eq!(
            strip_verbatim(r"\\?\UNC\server\share\x.ts"),
            r"\\server\share\x.ts"
        );
        assert_eq!(
            strip_verbatim("//?/UNC/server/share/x.ts"),
            "//server/share/x.ts"
        );
        assert_eq!(strip_verbatim(r"\\?\unc\server\share"), r"\\server\share");
    }

    #[test]
    fn other_paths_are_left_alone() {
        for path in [
            "/home/me/x.ts",
            r"D:\a\x.ts",
            "D:/a/x.ts",
            r"\\server\share\x.ts",
            r"\\?\Volume{0b1f}\x.ts",
            "//?/",
            "x.ts",
            "",
        ] {
            assert_eq!(strip_verbatim(path), path);
        }
    }

    #[test]
    fn a_file_url_comes_back_to_the_path_url_of_made_it_from() {
        assert_eq!(
            path_of_file_url("file:///home/me/x.ts").as_deref(),
            Some("/home/me/x.ts")
        );
        assert_eq!(
            path_of_file_url("file:///D:/a/x.ts").as_deref(),
            Some("D:/a/x.ts")
        );
        assert_eq!(path_of_file_url("file:///D:").as_deref(), Some("D:"));
        assert_eq!(
            path_of_file_url("file://server/share/x.ts").as_deref(),
            Some("//server/share/x.ts")
        );
        assert_eq!(
            path_of_file_url("file://localhost/a/x.ts").as_deref(),
            Some("/a/x.ts")
        );
        assert_eq!(path_of_file_url("https://example.com/x.ts"), None);
        for path in ["/home/me/x.ts", "D:/a/x.ts", "//server/share/x.ts"] {
            assert_eq!(
                path_of_file_url(&crate::meta::url_of(path)).as_deref(),
                Some(path)
            );
        }
    }

    #[test]
    fn a_specifier_has_forward_slashes_and_no_prefix() {
        assert_eq!(specifier(Path::new(r"\\?\D:\a\x.ts")), "D:/a/x.ts");
        assert_eq!(
            specifier(Path::new(r"\\?\UNC\srv\share\x.ts")),
            "//srv/share/x.ts"
        );
        assert_eq!(specifier(Path::new("/home/me/x.ts")), "/home/me/x.ts");
    }

    #[test]
    fn canonicalize_gives_a_plain_path() {
        let here = canonicalize(".").expect("the working directory exists");
        let text = here.to_string_lossy();
        assert!(!text.starts_with(r"\\?\"), "{text}");
        assert!(here.is_absolute(), "{text}");
    }
}
