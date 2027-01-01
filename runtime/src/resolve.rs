//! Where an `import` points.
//!
//! The engine hands the loader a referrer and the specifier as written, and asks for a name; this is
//! the whole of the rule that turns the second into a path on disk. Node's rules, cut down to what a
//! server app needs: relative and absolute paths, extension probing, and `node_modules` with a
//! package's `exports`, `module` or `main`.
//!
//! Nothing here runs JavaScript and nothing here is asynchronous: a specifier either names a file
//! that exists or it does not, and the answer is the canonical path of that file.

use std::path::{Path, PathBuf};

/// What a specifier without an extension is probed with, in order. TypeScript first, because this
/// runtime compiles `.ts` and `.tsx` and a project written in types should not have to say so.
const EXTENSIONS: [&str; 8] = ["ts", "tsx", "js", "jsx", "mts", "mjs", "cjs", "json"];

/// What a directory import falls back to when its package.json says nothing useful.
const INDICES: [&str; 8] = [
    "index.ts",
    "index.tsx",
    "index.js",
    "index.jsx",
    "index.mts",
    "index.mjs",
    "index.cjs",
    "index.json",
];

/// Which door a specifier came through. `import` prefers a package's ESM entry; `require` takes the
/// conditions and the entry field node gives a CommonJS caller.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Import,
    Require,
}

/// Resolve `specifier`, imported by the module named `referrer`, to the canonical path of a file.
pub fn resolve(referrer: &str, specifier: &str) -> Result<String, String> {
    resolve_as(referrer, specifier, Mode::Import)
}

/// `resolve` for a `require()` call.
pub fn resolve_require(referrer: &str, specifier: &str) -> Result<String, String> {
    resolve_as(referrer, specifier, Mode::Require)
}

/// What to say about a builtin this build of xmas was compiled without. A builtin the build has is
/// in the module table and never reaches the resolver, so only the missing ones are named here.
fn missing_builtin(specifier: &str) -> Option<String> {
    match specifier {
        "xmas:ffi" => Some(
            "'xmas:ffi' is not in this build of xmas: FFI ships only in the libc build \
             (the xmas-libc-<version>-<target> release assets, or cargo build --features libc); \
             see docs/ffi.md"
                .to_string(),
        ),
        "bun:ffi" => Some(
            "'bun:ffi' is not a module xmas ships: its FFI is 'xmas:ffi', with the same API, \
             in the libc build of xmas (see docs/ffi.md)"
                .to_string(),
        ),
        _ => None,
    }
}

fn resolve_as(referrer: &str, specifier: &str, mode: Mode) -> Result<String, String> {
    if specifier.is_empty() {
        return Err(format!("an empty specifier, imported by {referrer}"));
    }
    // The modules this runtime ships answer to both spellings and are already in the table, so a
    // 'node:' name that reaches here is one it does not have.
    if let Some(rest) = specifier.strip_prefix("node:") {
        return Err(format!(
            "'node:{rest}' is not a module this runtime ships (see docs/modules.md), imported by {referrer}"
        ));
    }

    // A module only some builds have: say which build has it rather than looking for a package.
    if let Some(message) = missing_builtin(specifier) {
        return Err(format!("{message}, imported by {referrer}"));
    }

    if let Some(url) = remote(specifier) {
        return Ok(url);
    }

    if specifier.starts_with("file:") {
        let (path, suffix) = file_url_to_path(specifier)?;
        return probe(&path, mode)
            .map(|found| format!("{found}{suffix}"))
            .ok_or_else(|| format!("cannot find '{specifier}' from {referrer}"));
    }

    // A URL referrer joins URLs, not paths: './y.js' inside https://a/x.js is https://a/y.js. The
    // joining is url's, not string work -- '..' climbs, '?' replaces, and a root-relative path
    // keeps the origin.
    if let Some(base) = remote(referrer) {
        return join_url(&base, specifier).ok_or_else(|| {
            format!("cannot resolve '{specifier}' against {referrer}: not a URL path")
        });
    }

    if specifier.starts_with('#') {
        return package_imports(referrer, specifier, mode);
    }

    if is_relative(specifier) {
        let base = directory(referrer);
        let candidate = base.join(specifier);
        if let Some(found) = probe(&candidate, mode) {
            return Ok(found);
        }
        let (clean, suffix) = split_suffix(specifier);
        if !suffix.is_empty()
            && let Some(found) = probe(&base.join(clean), mode)
        {
            return Ok(format!("{found}{suffix}"));
        }
        return Err(format!("cannot find '{specifier}' from {referrer}"));
    }

    if is_absolute(specifier) {
        if let Some(found) = probe(Path::new(specifier), mode) {
            return Ok(found);
        }
        let (clean, suffix) = split_suffix(specifier);
        if !suffix.is_empty()
            && let Some(found) = probe(Path::new(clean), mode)
        {
            return Ok(format!("{found}{suffix}"));
        }
        return Err(format!("cannot find '{specifier}'"));
    }

    // Bare: the package comes from the nearest node_modules, the way node walks up.
    let (package, subpath) = split_bare(specifier);
    let mut current = Some(directory(referrer));
    while let Some(dir) = current {
        let root = dir.join("node_modules").join(package);
        if crate::vfs::is_dir(&root) {
            if let Some(target) = exports_target(&root, subpath, mode)
                && let Some(found) = probe(&root.join(target), mode)
            {
                return Ok(found);
            }
            if subpath.is_empty() {
                if let Some(target) = package_entry(&root, mode)
                    && let Some(found) = probe(&root.join(target), mode)
                {
                    return Ok(found);
                }
                if let Some(found) = index(&root) {
                    return Ok(found);
                }
            } else if let Some(found) = probe(&root.join(subpath), mode) {
                return Ok(found);
            }
        }
        current = dir.parent().map(Path::to_path_buf);
    }
    // Not installed: a package of the workspace the importer lives in is found where it is.
    if let Some(root) = workspace_package(&directory(referrer), package) {
        if subpath.is_empty() {
            let from_exports =
                exports_target(&root, subpath, mode).and_then(|t| probe(&root.join(t), mode));
            let from_entry = || package_entry(&root, mode).and_then(|t| probe(&root.join(t), mode));
            if let Some(found) = from_exports
                .or_else(from_entry)
                .or_else(|| index(&root))
                .or_else(|| probe(&root.join("src/index"), mode))
            {
                return Ok(found);
            }
        } else if let Some(found) = exports_target(&root, subpath, mode)
            .and_then(|t| probe(&root.join(t), mode))
            .or_else(|| probe(&root.join(subpath), mode))
            .or_else(|| probe(&root.join("src").join(subpath), mode))
        {
            return Ok(found);
        }
    }
    Err(format!(
        "cannot find package '{specifier}' from {referrer} (no node_modules with it)"
    ))
}

/// The directory of the workspace package called `name`, for an importer under `start`.
///
/// The workspace root is the nearest ancestor whose package.json has `workspaces` (an array, or
/// an object with `packages`). Patterns are a directory, or `dir/*`, or `dir/**` taken as `dir/*`.
fn workspace_package(start: &Path, name: &str) -> Option<PathBuf> {
    let mut current = Some(start.to_path_buf());
    while let Some(dir) = current {
        if let Ok(text) = crate::vfs::fs_read_to_string(dir.join("package.json"))
            && let Ok(json) = serde_json::from_str::<serde_json::Value>(&text)
        {
            let list = match json.get("workspaces") {
                Some(serde_json::Value::Array(list)) => Some(list.clone()),
                Some(serde_json::Value::Object(o)) => {
                    o.get("packages").and_then(|p| p.as_array()).cloned()
                }
                _ => None,
            };
            if let Some(list) = list {
                for pattern in list.iter().filter_map(|p| p.as_str()) {
                    let pattern = pattern.trim_start_matches("./").trim_end_matches('/');
                    let candidates: Vec<PathBuf> = match pattern
                        .strip_suffix("/**")
                        .or_else(|| pattern.strip_suffix("/*"))
                    {
                        Some(parent) => {
                            crate::vfs::fs_read_dir_paths(dir.join(parent)).unwrap_or_default()
                        }
                        None => vec![dir.join(pattern)],
                    };
                    for candidate in candidates {
                        let named = crate::vfs::fs_read_to_string(candidate.join("package.json"))
                            .ok()
                            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
                            .and_then(|j| {
                                j.get("name").and_then(|n| n.as_str()).map(|n| n == name)
                            });
                        if named == Some(true) {
                            return Some(candidate);
                        }
                    }
                }
                return None;
            }
        }
        current = dir.parent().map(Path::to_path_buf);
    }
    None
}

/// Split any `?query` or `#fragment` suffix from a local module specifier or cached name,
/// skipping any Windows verbatim prefix (`\\?\` or `//?/`).
pub fn split_suffix(specifier: &str) -> (&str, &str) {
    let start = if specifier.starts_with(r"\\?\") || specifier.starts_with("//?/") {
        4
    } else {
        0
    };
    match specifier[start..].find(['?', '#']) {
        Some(offset) => {
            let index = start + offset;
            (&specifier[..index], &specifier[index..])
        }
        None => (specifier, ""),
    }
}

fn file_url_to_path(specifier: &str) -> Result<(PathBuf, String), String> {
    let parsed = url::Url::parse(specifier)
        .map_err(|error| format!("invalid file URL '{specifier}': {error}"))?;
    let mut suffix = String::new();
    if let Some(query) = parsed.query() {
        suffix.push('?');
        suffix.push_str(query);
    }
    if let Some(fragment) = parsed.fragment() {
        suffix.push('#');
        suffix.push_str(fragment);
    }
    let path = parsed
        .to_file_path()
        .map_err(|()| format!("cannot convert '{specifier}' to a local path"))?;
    Ok((path, suffix))
}

/// Whether `name` is a URL this runtime fetches, rather than a path.
pub fn is_remote(name: &str) -> bool {
    remote(name).is_some()
}

/// The specifier, if it is a URL rather than a path: a scheme this runtime fetches from.
///
/// Only three schemes. 'file:' is not one of them -- that is an absolute path with extra steps and
/// the filesystem branch already answers it.
fn remote(specifier: &str) -> Option<String> {
    let scheme = specifier.split(':').next()?;
    if !matches!(scheme, "http" | "https" | "data") {
        return None;
    }
    // 'https:' alone is a scheme, not a URL; a colon must be followed by something.
    if specifier.len() <= scheme.len() + 1 {
        return None;
    }
    Some(specifier.to_owned())
}

/// Resolve `specifier` against a URL referrer, per RFC 3986.
fn join_url(base: &str, specifier: &str) -> Option<String> {
    if let Some(url) = remote(specifier) {
        return Some(url);
    }
    let base = url::Url::parse(base).ok()?;
    Some(base.join(specifier).ok()?.to_string())
}

fn is_relative(specifier: &str) -> bool {
    specifier == "."
        || specifier == ".."
        || specifier.starts_with("./")
        || specifier.starts_with("../")
}

fn is_absolute(specifier: &str) -> bool {
    let bytes = specifier.as_bytes();
    matches!(bytes.first(), Some(b'/') | Some(b'\\'))
        || (bytes.len() > 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic())
}

/// The directory a referrer's relative imports are relative to. A referrer that is only a name
/// (a module installed under one) resolves against the working directory.
fn directory(referrer: &str) -> PathBuf {
    let referrer = if crate::vfs::is_file(Path::new(referrer)) {
        referrer
    } else {
        split_suffix(referrer).0
    };
    let path_buf;
    let path = if referrer.starts_with("file:") {
        if let Ok((parsed, _)) = file_url_to_path(referrer) {
            path_buf = parsed;
            path_buf.as_path()
        } else {
            Path::new(referrer)
        }
    } else {
        Path::new(referrer)
    };
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    }
}

/// A bare specifier's package and the rest of it: `@scope/name/sub` is `("@scope/name", "sub")`.
fn split_bare(specifier: &str) -> (&str, &str) {
    let mut parts = specifier.splitn(2, '/');
    let first = parts.next().unwrap_or(specifier);
    let rest = parts.next().unwrap_or("");
    if first.starts_with('@') {
        match rest.split_once('/') {
            Some((second, tail)) => {
                let end = first.len() + 1 + second.len();
                (&specifier[..end], tail)
            }
            None => (specifier, ""),
        }
    } else {
        (first, rest)
    }
}

/// The canonical path of a file `candidate` names, if one exists.
///
/// A file is a file; a directory is its package entry or its index; anything else is probed with the
/// extensions above, including the TypeScript source of a `.js` specifier, which is how a project
/// written in types spells its own imports.
fn probe(candidate: &Path, mode: Mode) -> Option<String> {
    if crate::vfs::is_file(candidate) {
        return canonical(candidate);
    }
    if crate::vfs::is_dir(candidate) {
        if let Some(target) = package_entry(candidate, mode)
            && let Some(found) = probe(&candidate.join(target), mode)
        {
            return Some(found);
        }
        if let Some(found) = index(candidate) {
            return Some(found);
        }
        // A directory with no entry is not the answer when a file of the same name and an extension
        // exists beside it: './metrics' is metrics.ts even when a metrics/ directory is there too.
        for extension in EXTENSIONS {
            if let Some(found) = probe_with(candidate, extension) {
                return Some(found);
            }
        }
        return None;
    }

    let extension = candidate
        .extension()
        .and_then(|text| text.to_str())
        .unwrap_or("");
    for paired in paired_sources(extension) {
        // './name.js' is how a project written in types spells its own source: the .js is replaced,
        // not appended to.
        let path = candidate.with_extension(paired);
        if crate::vfs::is_file(&path)
            && let Some(found) = canonical(&path)
        {
            return Some(found);
        }
    }
    for extension in EXTENSIONS {
        if let Some(found) = probe_with(candidate, extension) {
            return Some(found);
        }
    }
    None
}

/// The TypeScript sources a compiled-looking extension may have been written as.
fn paired_sources(extension: &str) -> &'static [&'static str] {
    match extension {
        "js" => &["ts", "tsx"],
        "jsx" => &["tsx"],
        "mjs" => &["mts"],
        "cjs" => &["cts"],
        _ => &[],
    }
}

fn probe_with(candidate: &Path, extension: &str) -> Option<String> {
    let mut path = candidate.as_os_str().to_owned();
    path.push(".");
    path.push(extension);
    let path = PathBuf::from(path);
    if crate::vfs::is_file(&path) {
        canonical(&path)
    } else {
        None
    }
}

fn index(dir: &Path) -> Option<String> {
    INDICES.iter().find_map(|name| {
        let path = dir.join(name);
        if crate::vfs::is_file(&path) {
            canonical(&path)
        } else {
            None
        }
    })
}

fn canonical(path: &Path) -> Option<String> {
    let absolute = crate::paths::canonicalize(path).ok()?;
    // A specifier reaches JavaScript as a string, where a backslash is an escape: windows paths are
    // spelled with forward slashes everywhere above this layer, and without the `\\?\` prefix
    // canonicalize puts on them (see crate::paths).
    Some(crate::paths::specifier(&absolute))
}

/// What a target in `exports` or `imports` comes to once its conditions are chosen.
enum Target {
    /// `./x`: a file inside the package, relative to its directory.
    Inside(PathBuf),
    /// `pkg/x`: another package, resolved the ordinary way. Only `imports` may say this.
    Package(String),
}

/// The entry of a subpath map (`exports` or `imports`) that `key` selects, and what its `*` stood
/// for. An exact key wins; otherwise the pattern with the longest part before its star, which is
/// node's PATTERN_KEY_COMPARE.
fn match_key<'a>(
    map: &'a serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Option<(&'a serde_json::Value, Option<String>)> {
    if let Some(found) = map.get(key).filter(|_| !key.contains('*')) {
        return Some((found, None));
    }
    let mut best: Option<(&str, &serde_json::Value, String)> = None;
    for (pattern, value) in map {
        let Some((head, tail)) = pattern.split_once('*') else {
            continue;
        };
        if tail.contains('*') || key.len() < pattern.len() {
            continue;
        }
        let Some(rest) = key.strip_prefix(head).and_then(|r| r.strip_suffix(tail)) else {
            continue;
        };
        let better = match best {
            None => true,
            Some((current, ..)) => {
                let current_head = current.split_once('*').map_or(current, |(h, _)| h);
                head.len() > current_head.len()
                    || (head.len() == current_head.len() && pattern.len() > current.len())
            }
        };
        if better {
            best = Some((pattern, value, rest.to_owned()));
        }
    }
    best.map(|(_, value, star)| (value, Some(star)))
}

/// node's PACKAGE_TARGET_RESOLVE: choose among conditions, try an array's entries in turn, and
/// put back what a `*` stood for. `None` is a target that is missing, invalid or `null` (barred).
fn package_target(
    target: &serde_json::Value,
    wildcard: Option<&str>,
    mode: Mode,
    imports: bool,
) -> Option<Target> {
    match target {
        serde_json::Value::String(text) => {
            let text = match wildcard {
                Some(star) => text.replace('*', star),
                None => text.clone(),
            };
            if let Some(relative) = text.strip_prefix("./") {
                // A target may not climb out of its package or into a node_modules inside it.
                let escapes = relative
                    .split(['/', '\\'])
                    .any(|part| matches!(part, "." | ".." | "node_modules"));
                return (!escapes).then(|| Target::Inside(PathBuf::from(relative)));
            }
            // Only `imports` may map to another package, and never to a path or a URL.
            let bare = imports
                && !text.is_empty()
                && !text.starts_with('.')
                && !text.starts_with('#')
                && !is_absolute(&text)
                && !text.contains(':');
            bare.then_some(Target::Package(text))
        }
        serde_json::Value::Object(map) => {
            // Conditions: the ones this runtime can honestly claim to be.
            let conditions: &[&str] = match mode {
                Mode::Import => &["import", "node", "default", "require"],
                Mode::Require => &["node", "require", "default"],
            };
            let chosen = conditions.iter().find_map(|name| map.get(*name))?;
            package_target(chosen, wildcard, mode, imports)
        }
        serde_json::Value::Array(list) => list
            .iter()
            .find_map(|entry| package_target(entry, wildcard, mode, imports)),
        _ => None,
    }
}

/// The file a package's `exports` field names for `subpath`, relative to the package directory.
fn exports_target(root: &Path, subpath: &str, mode: Mode) -> Option<PathBuf> {
    let manifest = manifest(root)?;
    let exports = manifest.get("exports")?;
    let key = if subpath.is_empty() {
        ".".to_owned()
    } else {
        format!("./{subpath}")
    };
    let (target, wildcard) = match exports {
        serde_json::Value::String(_) | serde_json::Value::Array(_) if subpath.is_empty() => {
            (exports, None)
        }
        // Conditions with no subpath keys at all are the shorthand for ".".
        serde_json::Value::Object(map)
            if subpath.is_empty() && !map.keys().any(|k| k.starts_with('.')) =>
        {
            (exports, None)
        }
        serde_json::Value::Object(map) => match_key(map, &key)?,
        _ => return None,
    };
    match package_target(target, wildcard.as_deref(), mode, false)? {
        Target::Inside(path) => Some(path),
        Target::Package(_) => None,
    }
}

/// node's PACKAGE_IMPORTS_RESOLVE: `#name` is looked up in the `imports` of the package the importer
/// belongs to -- the nearest package.json above it, inside node_modules or not -- and nowhere else.
fn package_imports(referrer: &str, specifier: &str, mode: Mode) -> Result<String, String> {
    let not_defined = |manifest: Option<&Path>| match manifest {
        Some(path) => format!(
            "ERR_PACKAGE_IMPORT_NOT_DEFINED: package import specifier '{specifier}' is not defined in {} imported from {referrer}",
            path.display()
        ),
        None => format!(
            "ERR_PACKAGE_IMPORT_NOT_DEFINED: package import specifier '{specifier}' is not defined: no package.json above {referrer}"
        ),
    };
    if specifier == "#" || specifier.starts_with("#/") {
        return Err(format!(
            "ERR_INVALID_MODULE_SPECIFIER: '{specifier}' is not a valid package import specifier, imported by {referrer}"
        ));
    }
    let mut current = Some(directory(referrer));
    let root = loop {
        let Some(dir) = current else {
            return Err(not_defined(None));
        };
        if crate::vfs::is_file(dir.join("package.json")) {
            break dir;
        }
        current = dir.parent().map(Path::to_path_buf);
    };
    let manifest_path = root.join("package.json");
    let manifest = manifest(&root).ok_or_else(|| {
        format!(
            "cannot read {} (imported from {referrer})",
            manifest_path.display()
        )
    })?;
    let Some(serde_json::Value::Object(imports)) = manifest.get("imports") else {
        return Err(not_defined(Some(&manifest_path)));
    };
    let (target, wildcard) =
        match_key(imports, specifier).ok_or_else(|| not_defined(Some(&manifest_path)))?;
    match package_target(target, wildcard.as_deref(), mode, true) {
        Some(Target::Inside(relative)) => probe(&root.join(&relative), mode).ok_or_else(|| {
            format!(
                "cannot find '{}' that '{specifier}' maps to in {}, imported from {referrer}",
                relative.display(),
                manifest_path.display()
            )
        }),
        Some(Target::Package(name)) => {
            // Resolved as the package itself would import it.
            let from = manifest_path.to_string_lossy().replace('\\', "/");
            resolve_as(&from, &name, mode).map_err(|reason| {
                format!(
                    "'{specifier}' maps to '{name}' in {}: {reason}",
                    manifest_path.display()
                )
            })
        }
        None => Err(not_defined(Some(&manifest_path))),
    }
}

/// The old-style entry: `module` then `main`.
fn package_entry(root: &Path, mode: Mode) -> Option<PathBuf> {
    let manifest = manifest(root)?;
    let fields: &[&str] = match mode {
        Mode::Import => &["module", "main"],
        Mode::Require => &["main"],
    };
    for field in fields {
        if let Some(serde_json::Value::String(target)) = manifest.get(*field) {
            return Some(PathBuf::from(target));
        }
    }
    None
}

fn manifest(root: &Path) -> Option<serde_json::Value> {
    let text = crate::vfs::fs_read_to_string(root.join("package.json")).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_url_is_its_own_module_name() {
        assert_eq!(
            resolve("/x/app.ts", "https://a/b.js").unwrap(),
            "https://a/b.js"
        );
        assert_eq!(
            resolve("/x/app.ts", "http://a/b.js").unwrap(),
            "http://a/b.js"
        );
        assert_eq!(
            resolve("/x/app.ts", "data:text/javascript,export const x = 1").unwrap(),
            "data:text/javascript,export const x = 1"
        );
    }

    #[test]
    fn a_url_referrer_joins_urls_not_paths() {
        let base = "https://a/lib/x.js";
        assert_eq!(resolve(base, "./y.js").unwrap(), "https://a/lib/y.js");
        assert_eq!(resolve(base, "../y.js").unwrap(), "https://a/y.js");
        assert_eq!(resolve(base, "/y.js").unwrap(), "https://a/y.js");
        // A query replaces rather than appends, which is what string work would get wrong.
        assert_eq!(resolve(base, "y.js?v=2").unwrap(), "https://a/lib/y.js?v=2");
        assert_eq!(
            resolve("https://a/x.js?v=1", "y.js").unwrap(),
            "https://a/y.js"
        );
        // A scheme of its own wins over the base.
        assert_eq!(resolve(base, "https://b/z.js").unwrap(), "https://b/z.js");
    }

    #[test]
    fn file_scheme_is_a_path_not_a_url() {
        // The filesystem branch answers it; it must not be taken for a fetched module.
        assert!(!is_remote("file:///etc/passwd"));
        assert!(is_remote("https://a/b.js"));
        assert!(!is_remote("C:/x/app.ts"));
        // A scheme with nothing after it is not a URL.
        assert!(!is_remote("https:"));
    }

    #[test]
    fn a_bare_specifier_splits_into_package_and_subpath() {
        assert_eq!(split_bare("react"), ("react", ""));
        assert_eq!(split_bare("react/jsx-runtime"), ("react", "jsx-runtime"));
        assert_eq!(split_bare("@scope/name"), ("@scope/name", ""));
        assert_eq!(split_bare("@scope/name/sub/x"), ("@scope/name", "sub/x"));
    }

    #[test]
    fn the_longest_pattern_wins_and_an_exact_key_beats_both() {
        let map: serde_json::Value = serde_json::json!({
            "#a/*": "./short/*.js",
            "#a/b/*": "./long/*.js",
            "#a/b/c": "./exact.js",
        });
        let map = map.as_object().unwrap();
        let (value, star) = match_key(map, "#a/b/x").unwrap();
        assert_eq!(
            (value.as_str().unwrap(), star.as_deref()),
            ("./long/*.js", Some("x"))
        );
        let (value, star) = match_key(map, "#a/z").unwrap();
        assert_eq!(
            (value.as_str().unwrap(), star.as_deref()),
            ("./short/*.js", Some("z"))
        );
        let (value, star) = match_key(map, "#a/b/c").unwrap();
        assert_eq!((value.as_str().unwrap(), star), ("./exact.js", None));
        // The star stands for at least one character.
        assert!(match_key(map, "#a/").is_none());
    }

    #[test]
    fn a_target_may_not_leave_its_package() {
        let target = serde_json::json!("./../x.js");
        assert!(package_target(&target, None, Mode::Import, true).is_none());
        let target = serde_json::json!(["https://x/y.js", "./ok.js"]);
        assert!(
            matches!(package_target(&target, None, Mode::Import, true), Some(Target::Inside(p)) if p == Path::new("ok.js"))
        );
    }

    #[test]
    fn windows_and_absolute_spellings_are_told_apart() {
        assert!(is_absolute("/home/x/app.ts"));
        assert!(is_absolute("C:/x/app.ts"));
        assert!(!is_absolute("./x.ts"));
        assert!(!is_relative("x.ts"));
        assert!(is_relative("../x.ts"));
    }

    #[test]
    fn split_suffix_preserves_windows_verbatim_prefix() {
        assert_eq!(
            split_suffix(r"\\?\C:\a\b.ts?v=1"),
            (r"\\?\C:\a\b.ts", "?v=1")
        );
        assert_eq!(split_suffix("//?/D:/a/x.ts"), ("//?/D:/a/x.ts", ""));
        assert_eq!(
            split_suffix("/tmp/mod.ts?v=1#hash"),
            ("/tmp/mod.ts", "?v=1#hash")
        );
    }
}
