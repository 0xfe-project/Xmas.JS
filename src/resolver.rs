//! Concurrent cached module resolver for `xmas build`.
//!
//! Zero `oxc_resolver` dependency. Caches directory listings (`readdir`),
//! parsed `package.json` manifests (`exports`/`imports`/conditional exports),
//! `tsconfig.json` (`paths`/`baseUrl`/`extends`/JSX options), symlink canonical
//! paths, and full resolution outcomes in lock-free `DashMap` tables so
//! parallel `rayon` graph scanning hits memory instead of repeating syscalls.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use dashmap::DashMap;
use rustc_hash::{FxBuildHasher, FxHashMap};
use serde_json::Value;

type FxDashMap<K, V> = DashMap<K, V, FxBuildHasher>;

/// Extension probing order (TypeScript first).
const EXTENSIONS: &[&str] = &[
    "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "json", "wasm",
];

/// Directory index fallback filenames.
const INDICES: &[&str] = &[
    "index.ts",
    "index.tsx",
    "index.mts",
    "index.cts",
    "index.js",
    "index.jsx",
    "index.mjs",
    "index.cjs",
    "index.json",
];

/// Bare Node.js built-in module names supported by `libxmasrt`.
const NODE_BUILTINS: &[&str] = &[
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "child_process",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "dns/promises",
    "domain",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "inspector",
    "module",
    "net",
    "os",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "readline/promises",
    "repl",
    "sqlite",
    "stream",
    "stream/consumers",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "sys",
    "timers",
    "timers/promises",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "util/types",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResolveMode {
    Import,
    Require,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedModule {
    /// Built-in runtime module (`node:*`, `xmas:*`, `tachyon:*`, or bare Node built-in).
    Builtin(String),
    /// Canonical path to a local source/asset file on disk.
    File(PathBuf),
    /// Remote HTTP(S)/data URL specifier kept as external.
    External(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EntryKind {
    File,
    Dir,
    Other,
}

#[derive(Debug, Default)]
struct DirListing {
    entries: FxHashMap<String, EntryKind>,
}

#[derive(Clone, Debug)]
pub struct PackageJson {
    pub root: PathBuf,
    pub name: Option<String>,
    pub pkg_type: Option<String>,
    pub main: Option<String>,
    pub module: Option<String>,
    pub exports: Option<Value>,
    pub imports: Option<serde_json::Map<String, Value>>,
    pub workspaces: Option<Vec<String>>,
}

#[derive(Clone, Debug, Default)]
pub struct TsConfig {
    pub dir: PathBuf,
    pub base_url: Option<PathBuf>,
    pub paths: Vec<(String, Vec<String>)>,
    pub jsx: Option<String>,
    pub jsx_import_source: Option<String>,
}

/// Thread-safe concurrent cached module resolver.
pub struct CachedResolver {
    dirs: FxDashMap<PathBuf, Option<Arc<DirListing>>>,
    packages: FxDashMap<PathBuf, Option<Arc<PackageJson>>>,
    tsconfigs: FxDashMap<PathBuf, Option<Arc<TsConfig>>>,
    nearest_tsconfig: FxDashMap<PathBuf, Option<Arc<TsConfig>>>,
    nearest_package: FxDashMap<PathBuf, Option<Arc<PackageJson>>>,
    canonical: FxDashMap<PathBuf, PathBuf>,
    resolved: FxDashMap<(PathBuf, String, ResolveMode), Result<ResolvedModule, String>>,
}

impl Default for CachedResolver {
    fn default() -> Self {
        Self::new()
    }
}

impl CachedResolver {
    pub fn new() -> Self {
        Self {
            dirs: FxDashMap::with_hasher(FxBuildHasher),
            packages: FxDashMap::with_hasher(FxBuildHasher),
            tsconfigs: FxDashMap::with_hasher(FxBuildHasher),
            nearest_tsconfig: FxDashMap::with_hasher(FxBuildHasher),
            nearest_package: FxDashMap::with_hasher(FxBuildHasher),
            canonical: FxDashMap::with_hasher(FxBuildHasher),
            resolved: FxDashMap::with_hasher(FxBuildHasher),
        }
    }

    /// Returns whether `specifier` is a runtime built-in (`node:*`, `xmas:*`, `tachyon:*`, or bare Node built-in).
    pub fn is_builtin(specifier: &str) -> bool {
        specifier.starts_with("node:")
            || specifier.starts_with("xmas:")
            || specifier.starts_with("tachyon:")
            || NODE_BUILTINS.binary_search(&specifier).is_ok()
    }

    /// Resolve `specifier` imported from file `referrer`.
    pub fn resolve(
        &self,
        referrer: &Path,
        specifier: &str,
        mode: ResolveMode,
    ) -> Result<ResolvedModule, String> {
        let specifier = specifier.trim();
        if specifier.is_empty() {
            return Err(format!(
                "empty module specifier imported from {}",
                referrer.display()
            ));
        }

        if Self::is_builtin(specifier) {
            return Ok(ResolvedModule::Builtin(specifier.to_owned()));
        }

        if is_remote_url(specifier) {
            return Ok(ResolvedModule::External(specifier.to_owned()));
        }

        let referrer_dir = referrer
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();

        let cache_key = (referrer_dir.clone(), specifier.to_owned(), mode);
        if let Some(hit) = self.resolved.get(&cache_key) {
            return hit.clone();
        }

        let result = self.resolve_uncached(&referrer_dir, referrer, specifier, mode);
        self.resolved.insert(cache_key, result.clone());
        result
    }

    /// Returns whether a file is treated as CommonJS by extension or nearest `package.json`.
    pub fn is_cjs_file(&self, path: &Path) -> bool {
        match path.extension().and_then(|e| e.to_str()) {
            Some("cjs") | Some("cts") => return true,
            Some("mjs") | Some("mts") | Some("ts") | Some("tsx") | Some("jsx") => return false,
            _ => {}
        }
        if let Some(dir) = path.parent() {
            if let Some(pkg) = self.find_nearest_package(dir) {
                return pkg.pkg_type.as_deref() != Some("module");
            }
        }
        false
    }

    /// Returns the nearest `package.json` for `dir` (cached).
    pub fn find_nearest_package(&self, dir: &Path) -> Option<Arc<PackageJson>> {
        if let Some(hit) = self.nearest_package.get(dir) {
            return hit.clone();
        }
        let mut cur = Some(dir.to_path_buf());
        let mut visited = Vec::new();
        let mut found = None;
        while let Some(d) = cur {
            if let Some(hit) = self.nearest_package.get(&d) {
                found = hit.clone();
                break;
            }
            visited.push(d.clone());
            if let Some(pkg) = self.read_package_json(&d) {
                found = Some(pkg);
                break;
            }
            cur = d.parent().map(Path::to_path_buf);
        }
        for d in visited {
            self.nearest_package.insert(d, found.clone());
        }
        found
    }

    /// Returns the nearest `tsconfig.json` (or `jsconfig.json`) for `dir` (cached).
    pub fn find_nearest_tsconfig(&self, dir: &Path) -> Option<Arc<TsConfig>> {
        if let Some(hit) = self.nearest_tsconfig.get(dir) {
            return hit.clone();
        }
        let mut cur = Some(dir.to_path_buf());
        let mut visited = Vec::new();
        let mut found = None;
        while let Some(d) = cur {
            if d.file_name().and_then(|n| n.to_str()) == Some("node_modules") {
                break;
            }
            if let Some(hit) = self.nearest_tsconfig.get(&d) {
                found = hit.clone();
                break;
            }
            visited.push(d.clone());
            let ts_path = d.join("tsconfig.json");
            if self.is_file_cached(&ts_path) {
                found = self.load_tsconfig(&ts_path, 0);
                break;
            }
            let js_path = d.join("jsconfig.json");
            if self.is_file_cached(&js_path) {
                found = self.load_tsconfig(&js_path, 0);
                break;
            }
            cur = d.parent().map(Path::to_path_buf);
        }
        for d in visited {
            self.nearest_tsconfig.insert(d, found.clone());
        }
        found
    }

    /// Canonicalizes a path with symlink resolution and caching.
    pub fn canonicalize(&self, path: &Path) -> PathBuf {
        let normalized = normalize_lexical(path);
        if let Some(hit) = self.canonical.get(&normalized) {
            return hit.clone();
        }
        let resolved =
            libxmasrt::paths::canonicalize(&normalized).unwrap_or_else(|_| normalized.clone());
        self.canonical.insert(normalized, resolved.clone());
        resolved
    }

    fn resolve_uncached(
        &self,
        referrer_dir: &Path,
        referrer: &Path,
        specifier: &str,
        mode: ResolveMode,
    ) -> Result<ResolvedModule, String> {
        let (clean_spec, _suffix) = split_query_fragment(specifier);

        // 1. file:// URL
        if let Some(path_str) = libxmasrt::paths::path_of_file_url(clean_spec) {
            let p = PathBuf::from(path_str.as_ref());
            if let Some(found) = self.probe(&p, mode) {
                return Ok(ResolvedModule::File(found));
            }
            return Err(format!(
                "cannot find '{}' from {}",
                specifier,
                referrer.display()
            ));
        }

        // 2. Package internal #imports
        if clean_spec.starts_with('#') {
            return self.resolve_package_imports(referrer_dir, referrer, clean_spec, mode);
        }

        // 3. Relative path
        if is_relative(clean_spec) {
            let candidate = referrer_dir.join(clean_spec);
            if let Some(found) = self.probe(&candidate, mode) {
                return Ok(ResolvedModule::File(found));
            }
            return Err(format!(
                "cannot find '{}' from {}",
                specifier,
                referrer.display()
            ));
        }

        // 4. Absolute path
        if is_absolute(clean_spec) {
            if let Some(found) = self.probe(Path::new(clean_spec), mode) {
                return Ok(ResolvedModule::File(found));
            }
            return Err(format!("cannot find '{}'", specifier));
        }

        // 5. tsconfig.json paths / baseUrl (only for non-node_modules sources)
        if !path_in_node_modules(referrer_dir) {
            if let Some(ts) = self.find_nearest_tsconfig(referrer_dir) {
                if let Some(found) = self.resolve_tsconfig_paths(&ts, clean_spec, mode) {
                    return Ok(ResolvedModule::File(found));
                }
            }
        }

        // 6. Package self-reference
        let (pkg_name, subpath) = split_bare_specifier(clean_spec);
        if let Some(pkg) = self.find_nearest_package(referrer_dir) {
            if pkg.name.as_deref() == Some(pkg_name) && pkg.exports.is_some() {
                if let Some(found) = self.resolve_package_exports(&pkg, subpath, mode)? {
                    return Ok(ResolvedModule::File(found));
                }
            }
        }

        // 7. node_modules traversal
        let mut cur = Some(referrer_dir.to_path_buf());
        while let Some(dir) = cur {
            let nm_dir = dir.join("node_modules");
            if self.is_dir_cached(&nm_dir) {
                let pkg_root = nm_dir.join(pkg_name);
                if self.is_dir_cached(&pkg_root) {
                    if let Some(found) = self.resolve_in_package_dir(&pkg_root, subpath, mode)? {
                        return Ok(ResolvedModule::File(found));
                    }
                }
            }
            cur = dir.parent().map(Path::to_path_buf);
        }

        // 8. Workspace packages fallback
        if let Some(ws_root) = self.find_workspace_package(referrer_dir, pkg_name) {
            if let Some(found) = self.resolve_in_package_dir(&ws_root, subpath, mode)? {
                return Ok(ResolvedModule::File(found));
            }
            if subpath.is_empty() {
                if let Some(found) = self.probe(&ws_root.join("src/index"), mode) {
                    return Ok(ResolvedModule::File(found));
                }
            } else if let Some(found) = self.probe(&ws_root.join("src").join(subpath), mode) {
                return Ok(ResolvedModule::File(found));
            }
        }

        Err(format!(
            "cannot find package '{}' imported from {}",
            specifier,
            referrer.display()
        ))
    }

    fn resolve_tsconfig_paths(
        &self,
        ts: &TsConfig,
        specifier: &str,
        mode: ResolveMode,
    ) -> Option<PathBuf> {
        let base = ts.base_url.as_deref().unwrap_or(&ts.dir);

        let mut best_wild: Option<(usize, &str, &[String])> = None;
        for (pattern, targets) in &ts.paths {
            if let Some((prefix, suffix)) = pattern.split_once('*') {
                if specifier.starts_with(prefix)
                    && specifier.ends_with(suffix)
                    && specifier.len() >= prefix.len() + suffix.len()
                {
                    let matched = &specifier[prefix.len()..specifier.len() - suffix.len()];
                    let score = prefix.len();
                    if best_wild.is_none_or(|(best_score, _, _)| score > best_score) {
                        best_wild = Some((score, matched, targets.as_slice()));
                    }
                }
            } else if pattern == specifier {
                for target in targets {
                    let candidate = base.join(target);
                    if let Some(found) = self.probe(&candidate, mode) {
                        return Some(found);
                    }
                }
            }
        }

        if let Some((_, matched, targets)) = best_wild {
            for target in targets {
                let replaced = target.replace('*', matched);
                let candidate = base.join(replaced);
                if let Some(found) = self.probe(&candidate, mode) {
                    return Some(found);
                }
            }
        }

        if let Some(base_url) = &ts.base_url {
            if let Some(found) = self.probe(&base_url.join(specifier), mode) {
                return Some(found);
            }
        }

        None
    }

    fn resolve_in_package_dir(
        &self,
        pkg_root: &Path,
        subpath: &str,
        mode: ResolveMode,
    ) -> Result<Option<PathBuf>, String> {
        if let Some(pkg) = self.read_package_json(pkg_root) {
            if pkg.exports.is_some() {
                if let Some(found) = self.resolve_package_exports(&pkg, subpath, mode)? {
                    return Ok(Some(found));
                }
            }
            if subpath.is_empty() {
                let entry_field = match mode {
                    ResolveMode::Import => pkg.module.as_deref().or(pkg.main.as_deref()),
                    ResolveMode::Require => pkg.main.as_deref().or(pkg.module.as_deref()),
                };
                if let Some(entry) = entry_field {
                    if let Some(found) = self.probe(&pkg_root.join(entry), mode) {
                        return Ok(Some(found));
                    }
                }
                if let Some(found) = self.probe_index(pkg_root) {
                    return Ok(Some(found));
                }
            } else if let Some(found) = self.probe(&pkg_root.join(subpath), mode) {
                return Ok(Some(found));
            }
        } else if subpath.is_empty() {
            if let Some(found) = self.probe_index(pkg_root) {
                return Ok(Some(found));
            }
        } else if let Some(found) = self.probe(&pkg_root.join(subpath), mode) {
            return Ok(Some(found));
        }
        Ok(None)
    }

    fn resolve_package_exports(
        &self,
        pkg: &PackageJson,
        subpath: &str,
        mode: ResolveMode,
    ) -> Result<Option<PathBuf>, String> {
        let Some(exports) = &pkg.exports else {
            return Ok(None);
        };
        let key = if subpath.is_empty() {
            ".".to_owned()
        } else {
            format!("./{subpath}")
        };
        let matched = match exports {
            Value::String(_) | Value::Array(_) if subpath.is_empty() => Some((exports, None)),
            Value::Object(map) if subpath.is_empty() && !map.keys().any(|k| k.starts_with('.')) => {
                Some((exports, None))
            }
            Value::Object(map) => match_subpath_key(map, &key),
            _ => None,
        };
        let Some((target_val, wildcard)) = matched else {
            return Ok(None);
        };
        if target_val.is_null() {
            return Err(format!(
                "ERR_PACKAGE_PATH_NOT_EXPORTED: subpath '{}' is blocked (null) in {}",
                key,
                pkg.root.join("package.json").display()
            ));
        }
        let Some(target) = resolve_conditional_target(target_val, wildcard.as_deref(), mode, false)
        else {
            return Ok(None);
        };
        match target {
            ExportTarget::Inside(rel) => Ok(self.probe(&pkg.root.join(rel), mode)),
            ExportTarget::Package(_) => Ok(None),
        }
    }

    fn resolve_package_imports(
        &self,
        referrer_dir: &Path,
        referrer: &Path,
        specifier: &str,
        mode: ResolveMode,
    ) -> Result<ResolvedModule, String> {
        if specifier == "#" || specifier.starts_with("#/") {
            return Err(format!(
                "ERR_INVALID_MODULE_SPECIFIER: '{}' imported from {}",
                specifier,
                referrer.display()
            ));
        }
        let Some(pkg) = self.find_nearest_package(referrer_dir) else {
            return Err(format!(
                "ERR_PACKAGE_IMPORT_NOT_DEFINED: '{}' (no package.json above {})",
                specifier,
                referrer.display()
            ));
        };
        let Some(imports) = &pkg.imports else {
            return Err(format!(
                "ERR_PACKAGE_IMPORT_NOT_DEFINED: '{}' not defined in {}",
                specifier,
                pkg.root.join("package.json").display()
            ));
        };
        let Some((target_val, wildcard)) = match_subpath_key(imports, specifier) else {
            return Err(format!(
                "ERR_PACKAGE_IMPORT_NOT_DEFINED: '{}' not defined in {}",
                specifier,
                pkg.root.join("package.json").display()
            ));
        };
        match resolve_conditional_target(target_val, wildcard.as_deref(), mode, true) {
            Some(ExportTarget::Inside(rel)) => self
                .probe(&pkg.root.join(&rel), mode)
                .map(ResolvedModule::File)
                .ok_or_else(|| {
                    format!(
                        "cannot find '{}' mapped by '{}' in {}",
                        rel.display(),
                        specifier,
                        pkg.root.join("package.json").display()
                    )
                }),
            Some(ExportTarget::Package(target_spec)) => {
                let pkg_manifest = pkg.root.join("package.json");
                self.resolve(&pkg_manifest, &target_spec, mode)
            }
            None => Err(format!(
                "ERR_PACKAGE_IMPORT_NOT_DEFINED: '{}' has no matching condition in {}",
                specifier,
                pkg.root.join("package.json").display()
            )),
        }
    }

    fn find_workspace_package(&self, start: &Path, name: &str) -> Option<PathBuf> {
        let mut cur = Some(start.to_path_buf());
        while let Some(dir) = cur {
            if let Some(pkg) = self.read_package_json(&dir) {
                if let Some(patterns) = &pkg.workspaces {
                    for pattern in patterns {
                        let pat = pattern.trim_start_matches("./").trim_end_matches('/');
                        let candidates: Vec<PathBuf> =
                            match pat.strip_suffix("/**").or_else(|| pat.strip_suffix("/*")) {
                                Some(parent) => {
                                    let parent_dir = dir.join(parent);
                                    self.read_dir_cached(&parent_dir)
                                        .map(|listing| {
                                            listing
                                                .entries
                                                .iter()
                                                .filter(|(_, k)| **k == EntryKind::Dir)
                                                .map(|(n, _)| parent_dir.join(n))
                                                .collect()
                                        })
                                        .unwrap_or_default()
                                }
                                None => vec![dir.join(pat)],
                            };
                        for cand in candidates {
                            if let Some(cp) = self.read_package_json(&cand) {
                                if cp.name.as_deref() == Some(name) {
                                    return Some(cand);
                                }
                            }
                        }
                    }
                    return None;
                }
            }
            cur = dir.parent().map(Path::to_path_buf);
        }
        None
    }

    fn probe(&self, candidate: &Path, mode: ResolveMode) -> Option<PathBuf> {
        let candidate = normalize_lexical(candidate);

        // 1. Exact file
        if self.is_file_cached(&candidate) {
            return Some(self.canonicalize(&candidate));
        }

        // 2. TypeScript ESM extension remapping: ./foo.js -> ./foo.ts / ./foo.tsx
        if let Some(ext) = candidate.extension().and_then(|e| e.to_str()) {
            let remaps: &[&str] = match ext {
                "js" => &["ts", "tsx"],
                "jsx" => &["tsx"],
                "mjs" => &["mts"],
                "cjs" => &["cts"],
                _ => &[],
            };
            for alt in remaps {
                let remapped = candidate.with_extension(alt);
                if self.is_file_cached(&remapped) {
                    return Some(self.canonicalize(&remapped));
                }
            }
        }

        // 3. Append extensions (.ts, .tsx, .js, ...)
        let base_os = candidate.as_os_str();
        for ext in EXTENSIONS {
            let mut with_ext = base_os.to_os_string();
            with_ext.push(".");
            with_ext.push(ext);
            let p = PathBuf::from(with_ext);
            if self.is_file_cached(&p) {
                return Some(self.canonicalize(&p));
            }
        }

        // 4. Directory (package.json or index.*)
        if self.is_dir_cached(&candidate) {
            if let Some(pkg) = self.read_package_json(&candidate) {
                if let Ok(Some(found)) = self.resolve_package_exports(&pkg, "", mode) {
                    return Some(found);
                }
                let entry = match mode {
                    ResolveMode::Import => pkg.module.as_deref().or(pkg.main.as_deref()),
                    ResolveMode::Require => pkg.main.as_deref().or(pkg.module.as_deref()),
                };
                if let Some(e) = entry {
                    let target = candidate.join(e);
                    if target != candidate {
                        if let Some(found) = self.probe(&target, mode) {
                            return Some(found);
                        }
                    }
                }
            }
            if let Some(found) = self.probe_index(&candidate) {
                return Some(found);
            }
        }

        None
    }

    fn probe_index(&self, dir: &Path) -> Option<PathBuf> {
        let listing = self.read_dir_cached(dir)?;
        for idx in INDICES {
            if listing.entries.get(*idx) == Some(&EntryKind::File) {
                return Some(self.canonicalize(&dir.join(idx)));
            }
        }
        None
    }

    fn is_file_cached(&self, path: &Path) -> bool {
        let Some(parent) = path.parent() else {
            return path.is_file();
        };
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            return path.is_file();
        };
        let parent_dir = if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        };
        if let Some(listing) = self.read_dir_cached(parent_dir) {
            return listing.entries.get(name) == Some(&EntryKind::File);
        }
        false
    }

    fn is_dir_cached(&self, path: &Path) -> bool {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if let Some(listing) = self.read_dir_cached(parent) {
                    return listing.entries.get(name) == Some(&EntryKind::Dir);
                }
                return false;
            }
        }
        self.read_dir_cached(path).is_some()
    }

    fn read_dir_cached(&self, dir: &Path) -> Option<Arc<DirListing>> {
        let key = normalize_lexical(dir);
        if let Some(hit) = self.dirs.get(&key) {
            return hit.clone();
        }
        let listing = match std::fs::read_dir(&key) {
            Ok(rd) => {
                let mut entries = FxHashMap::default();
                for entry in rd.flatten() {
                    let Ok(name) = entry.file_name().into_string() else {
                        continue;
                    };
                    let kind = match entry.file_type() {
                        Ok(ft) if ft.is_file() => EntryKind::File,
                        Ok(ft) if ft.is_dir() => EntryKind::Dir,
                        Ok(ft) if ft.is_symlink() => match std::fs::metadata(entry.path()) {
                            Ok(m) if m.is_file() => EntryKind::File,
                            Ok(m) if m.is_dir() => EntryKind::Dir,
                            _ => EntryKind::Other,
                        },
                        _ => EntryKind::Other,
                    };
                    entries.insert(name, kind);
                }
                Some(Arc::new(DirListing { entries }))
            }
            Err(_) => None,
        };
        self.dirs.insert(key, listing.clone());
        listing
    }

    fn read_package_json(&self, dir: &Path) -> Option<Arc<PackageJson>> {
        let key = normalize_lexical(dir);
        if let Some(hit) = self.packages.get(&key) {
            return hit.clone();
        }
        let pkg_path = key.join("package.json");
        let parsed = if self.is_file_cached(&pkg_path) {
            std::fs::read_to_string(&pkg_path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .map(|v| {
                    let workspaces = match v.get("workspaces") {
                        Some(Value::Array(arr)) => Some(
                            arr.iter()
                                .filter_map(|x| x.as_str().map(str::to_owned))
                                .collect(),
                        ),
                        Some(Value::Object(obj)) => obj.get("packages").and_then(|p| {
                            p.as_array().map(|arr| {
                                arr.iter()
                                    .filter_map(|x| x.as_str().map(str::to_owned))
                                    .collect()
                            })
                        }),
                        _ => None,
                    };
                    Arc::new(PackageJson {
                        root: key.clone(),
                        name: v.get("name").and_then(Value::as_str).map(str::to_owned),
                        pkg_type: v.get("type").and_then(Value::as_str).map(str::to_owned),
                        main: v.get("main").and_then(Value::as_str).map(str::to_owned),
                        module: v.get("module").and_then(Value::as_str).map(str::to_owned),
                        exports: v.get("exports").cloned(),
                        imports: v.get("imports").and_then(Value::as_object).cloned(),
                        workspaces,
                    })
                })
        } else {
            None
        };
        self.packages.insert(key, parsed.clone());
        parsed
    }

    fn load_tsconfig(&self, path: &Path, depth: u8) -> Option<Arc<TsConfig>> {
        if depth > 8 {
            return None;
        }
        let key = self.canonicalize(path);
        if let Some(hit) = self.tsconfigs.get(&key) {
            return hit.clone();
        }
        let text = std::fs::read_to_string(&key).ok()?;
        let stripped = strip_jsonc(&text);
        let val: Value = serde_json::from_str(&stripped).ok()?;
        let dir = key.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();

        let mut cfg = TsConfig {
            dir: dir.clone(),
            ..Default::default()
        };

        if let Some(ext_spec) = val.get("extends").and_then(Value::as_str) {
            let ext_path = if is_relative(ext_spec) || is_absolute(ext_spec) {
                let p = dir.join(ext_spec);
                if self.is_file_cached(&p) {
                    Some(p)
                } else {
                    let p_json = p.with_extension("json");
                    if self.is_file_cached(&p_json) {
                        Some(p_json)
                    } else {
                        None
                    }
                }
            } else {
                self.resolve(&key, ext_spec, ResolveMode::Import)
                    .ok()
                    .and_then(|r| match r {
                        ResolvedModule::File(f) => Some(f),
                        _ => None,
                    })
            };
            if let Some(parent_path) = ext_path {
                if let Some(parent_cfg) = self.load_tsconfig(&parent_path, depth + 1) {
                    cfg.base_url = parent_cfg.base_url.clone();
                    cfg.paths = parent_cfg.paths.clone();
                    cfg.jsx = parent_cfg.jsx.clone();
                    cfg.jsx_import_source = parent_cfg.jsx_import_source.clone();
                }
            }
        }

        if let Some(co) = val.get("compilerOptions").and_then(Value::as_object) {
            if let Some(bu) = co.get("baseUrl").and_then(Value::as_str) {
                cfg.base_url = Some(normalize_lexical(&dir.join(bu)));
            }
            if let Some(paths_obj) = co.get("paths").and_then(Value::as_object) {
                let mut paths = Vec::with_capacity(paths_obj.len());
                for (k, v) in paths_obj {
                    if let Some(arr) = v.as_array() {
                        let targets: Vec<String> = arr
                            .iter()
                            .filter_map(|x| x.as_str().map(str::to_owned))
                            .collect();
                        if !targets.is_empty() {
                            paths.push((k.clone(), targets));
                        }
                    }
                }
                cfg.paths = paths;
            }
            if let Some(jsx) = co.get("jsx").and_then(Value::as_str) {
                cfg.jsx = Some(jsx.to_owned());
            }
            if let Some(jis) = co.get("jsxImportSource").and_then(Value::as_str) {
                cfg.jsx_import_source = Some(jis.to_owned());
            }
        }

        let arc = Arc::new(cfg);
        self.tsconfigs.insert(key, Some(arc.clone()));
        Some(arc)
    }
}

enum ExportTarget {
    Inside(PathBuf),
    Package(String),
}

fn match_subpath_key<'a>(
    map: &'a serde_json::Map<String, Value>,
    key: &str,
) -> Option<(&'a Value, Option<String>)> {
    if let Some(exact) = map.get(key) {
        return Some((exact, None));
    }
    let mut best: Option<(usize, &'a Value, String)> = None;
    for (pattern, value) in map {
        let Some((prefix, suffix)) = pattern.split_once('*') else {
            continue;
        };
        if key.starts_with(prefix)
            && key.ends_with(suffix)
            && key.len() >= prefix.len() + suffix.len()
        {
            let matched = &key[prefix.len()..key.len() - suffix.len()];
            let score = prefix.len();
            if best.as_ref().is_none_or(|(s, _, _)| score > *s) {
                best = Some((score, value, matched.to_owned()));
            }
        }
    }
    best.map(|(_, val, m)| (val, Some(m)))
}

fn resolve_conditional_target(
    value: &Value,
    wildcard: Option<&str>,
    mode: ResolveMode,
    allow_package: bool,
) -> Option<ExportTarget> {
    match value {
        Value::Null => None,
        Value::String(s) => {
            let expanded = match wildcard {
                Some(w) => s.replace('*', w),
                None => s.clone(),
            };
            if let Some(rel) = expanded.strip_prefix("./") {
                Some(ExportTarget::Inside(PathBuf::from(rel)))
            } else if expanded == "." {
                Some(ExportTarget::Inside(PathBuf::new()))
            } else if allow_package && !expanded.starts_with('/') && !expanded.starts_with("../") {
                Some(ExportTarget::Package(expanded))
            } else {
                None
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(found) = resolve_conditional_target(item, wildcard, mode, allow_package)
                {
                    return Some(found);
                }
            }
            None
        }
        Value::Object(map) => {
            let conditions: &[&str] = match mode {
                ResolveMode::Import => &["xmas", "import", "node", "module", "default"],
                ResolveMode::Require => &["xmas", "require", "node", "default"],
            };
            for (cond, subval) in map {
                if conditions.contains(&cond.as_str()) {
                    if let Some(found) =
                        resolve_conditional_target(subval, wildcard, mode, allow_package)
                    {
                        return Some(found);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn split_bare_specifier(specifier: &str) -> (&str, &str) {
    if let Some(rest) = specifier.strip_prefix('@') {
        if let Some(slash1) = rest.find('/') {
            let after_scope = &rest[slash1 + 1..];
            if let Some(slash2) = after_scope.find('/') {
                let pkg_len = 1 + slash1 + 1 + slash2;
                return (&specifier[..pkg_len], &specifier[pkg_len + 1..]);
            }
            return (specifier, "");
        }
    }
    match specifier.find('/') {
        Some(idx) => (&specifier[..idx], &specifier[idx + 1..]),
        None => (specifier, ""),
    }
}

fn split_query_fragment(specifier: &str) -> (&str, &str) {
    let start = if specifier.starts_with(r"\\?\") || specifier.starts_with("//?/") {
        4
    } else {
        0
    };
    match specifier[start..].find(['?', '#']) {
        Some(off) if !(start == 0 && off == 0 && specifier.starts_with('#')) => {
            let idx = start + off;
            (&specifier[..idx], &specifier[idx..])
        }
        _ => (specifier, ""),
    }
}

fn is_remote_url(specifier: &str) -> bool {
    let Some(scheme) = specifier.split(':').next() else {
        return false;
    };
    matches!(scheme, "http" | "https" | "data") && specifier.len() > scheme.len() + 1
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

fn path_in_node_modules(path: &Path) -> bool {
    path.components()
        .any(|c| matches!(c, Component::Normal(s) if s == "node_modules"))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp);
                }
            }
            _ => out.push(comp),
        }
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}

/// Strips `//` line comments, `/* ... */` block comments, and trailing commas from JSONC (`tsconfig.json`).
fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let len = bytes.len();
    let mut out = Vec::with_capacity(len);
    let mut i = 0;
    let mut in_str = false;

    while i < len {
        let b = bytes[i];
        if in_str {
            out.push(b);
            if b == b'\\' && i + 1 < len {
                i += 1;
                out.push(bytes[i]);
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            out.push(b);
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'/' {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            continue;
        }
        out.push(b);
        i += 1;
    }

    let mut cleaned = Vec::with_capacity(out.len());
    let mut j = 0;
    let mut in_str = false;
    while j < out.len() {
        let b = out[j];
        if in_str {
            cleaned.push(b);
            if b == b'\\' && j + 1 < out.len() {
                j += 1;
                cleaned.push(out[j]);
            } else if b == b'"' {
                in_str = false;
            }
            j += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
            cleaned.push(b);
            j += 1;
            continue;
        }
        if b == b',' {
            let mut k = j + 1;
            while k < out.len() && out[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < out.len() && (out[k] == b'}' || out[k] == b']') {
                j += 1;
                continue;
            }
        }
        cleaned.push(b);
        j += 1;
    }
    String::from_utf8(cleaned).unwrap_or_else(|_| input.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn tmpdir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "xmas-resolver-test-{}-{}-{}",
            label,
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn builtins_recognized() {
        assert!(CachedResolver::is_builtin("node:fs"));
        assert!(CachedResolver::is_builtin("node:http"));
        assert!(CachedResolver::is_builtin("xmas:sqlite"));
        assert!(CachedResolver::is_builtin("tachyon:unsafe"));
        assert!(CachedResolver::is_builtin("tachyon:gpu"));
        assert!(CachedResolver::is_builtin("fs"));
        assert!(CachedResolver::is_builtin("path"));
        assert!(!CachedResolver::is_builtin("hono"));
        assert!(!CachedResolver::is_builtin("./fs"));
    }

    #[test]
    fn resolves_relative_ts_extensions_and_js_remap() {
        let dir = tmpdir("rel");
        std::fs::write(dir.join("entry.ts"), "").unwrap();
        std::fs::write(dir.join("helper.ts"), "export const x = 1;").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/index.tsx"), "export default 1;").unwrap();

        let resolver = CachedResolver::new();
        let entry = dir.join("entry.ts");

        let r1 = resolver
            .resolve(&entry, "./helper", ResolveMode::Import)
            .unwrap();
        assert_eq!(
            r1,
            ResolvedModule::File(resolver.canonicalize(&dir.join("helper.ts")))
        );

        let r2 = resolver
            .resolve(&entry, "./helper.js", ResolveMode::Import)
            .unwrap();
        assert_eq!(
            r2,
            ResolvedModule::File(resolver.canonicalize(&dir.join("helper.ts")))
        );

        let r3 = resolver
            .resolve(&entry, "./sub", ResolveMode::Import)
            .unwrap();
        assert_eq!(
            r3,
            ResolvedModule::File(resolver.canonicalize(&dir.join("sub/index.tsx")))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_package_exports_conditions_and_wildcards() {
        let dir = tmpdir("exports");
        let pkg = dir.join("node_modules/demo");
        std::fs::create_dir_all(pkg.join("dist/esm")).unwrap();
        std::fs::create_dir_all(pkg.join("dist/cjs")).unwrap();
        std::fs::write(
            pkg.join("package.json"),
            r#"{
              "name": "demo",
              "exports": {
                ".": {
                  "import": "./dist/esm/index.js",
                  "require": "./dist/cjs/index.cjs"
                },
                "./*": "./dist/esm/*.js",
                "./private": null
              }
            }"#,
        )
        .unwrap();
        std::fs::write(pkg.join("dist/esm/index.js"), "").unwrap();
        std::fs::write(pkg.join("dist/cjs/index.cjs"), "").unwrap();
        std::fs::write(pkg.join("dist/esm/utils.js"), "").unwrap();
        std::fs::write(dir.join("app.ts"), "").unwrap();

        let resolver = CachedResolver::new();
        let app = dir.join("app.ts");

        assert_eq!(
            resolver.resolve(&app, "demo", ResolveMode::Import).unwrap(),
            ResolvedModule::File(resolver.canonicalize(&pkg.join("dist/esm/index.js")))
        );
        assert_eq!(
            resolver
                .resolve(&app, "demo", ResolveMode::Require)
                .unwrap(),
            ResolvedModule::File(resolver.canonicalize(&pkg.join("dist/cjs/index.cjs")))
        );
        assert_eq!(
            resolver
                .resolve(&app, "demo/utils", ResolveMode::Import)
                .unwrap(),
            ResolvedModule::File(resolver.canonicalize(&pkg.join("dist/esm/utils.js")))
        );
        assert!(resolver
            .resolve(&app, "demo/private", ResolveMode::Import)
            .is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolves_package_imports_and_tsconfig_paths() {
        let dir = tmpdir("paths");
        std::fs::create_dir_all(dir.join("src/lib")).unwrap();
        std::fs::write(
            dir.join("package.json"),
            r##"{ "name": "app", "imports": { "#internal/*": "./src/lib/*.ts" } }"##,
        )
        .unwrap();
        std::fs::write(
            dir.join("tsconfig.json"),
            r#"{
              // JSONC comment
              "compilerOptions": {
                "baseUrl": ".",
                "paths": {
                  "@lib/*": ["src/lib/*"],
                },
              }
            }"#,
        )
        .unwrap();
        std::fs::write(dir.join("src/lib/math.ts"), "export const a = 1;").unwrap();
        std::fs::write(dir.join("src/app.ts"), "").unwrap();

        let resolver = CachedResolver::new();
        let app = dir.join("src/app.ts");
        let expected = ResolvedModule::File(resolver.canonicalize(&dir.join("src/lib/math.ts")));

        assert_eq!(
            resolver
                .resolve(&app, "#internal/math", ResolveMode::Import)
                .unwrap(),
            expected
        );
        assert_eq!(
            resolver
                .resolve(&app, "@lib/math", ResolveMode::Import)
                .unwrap(),
            expected
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn resolves_symlinks_to_canonical_path() {
        let dir = tmpdir("symlink");
        std::fs::write(dir.join("real.ts"), "export const v = 42;").unwrap();
        std::os::unix::fs::symlink(dir.join("real.ts"), dir.join("link.ts")).unwrap();
        std::fs::write(dir.join("entry.ts"), "").unwrap();

        let resolver = CachedResolver::new();
        let res = resolver
            .resolve(&dir.join("entry.ts"), "./link", ResolveMode::Import)
            .unwrap();
        assert_eq!(
            res,
            ResolvedModule::File(resolver.canonicalize(&dir.join("real.ts")))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
