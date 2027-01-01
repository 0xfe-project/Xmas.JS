//! Module-level incremental build cache keyed by `(content_hash, export_sig_hash)`.
//!
//! Persists per-file AST scan results (imports, exports, CJS requires, dynamic imports,
//! export signature hash) and compiled image entries under `.xmas-cache/build-v1/`.
//! On hot rebuilds, untouched files hit the cache by SHA-256 content hash without
//! invoking `tsrs_parser`; changed files whose `export_sig_hash` is unchanged preserve
//! downstream signature validity.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use dashmap::DashMap;
use rustc_hash::FxBuildHasher;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

type FxDashMap<K, V> = DashMap<K, V, FxBuildHasher>;

const CACHE_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModuleScan {
    /// Static ESM import / export-from specifiers (excluding type-only).
    pub static_imports: Vec<String>,
    /// Static `require("...")` specifiers.
    pub cjs_requires: Vec<String>,
    /// String-literal dynamic `import("...")` specifiers.
    pub dynamic_imports: Vec<String>,
    /// Whether any dynamic `import(expr)` uses a non-literal specifier.
    pub has_dynamic_expr_import: bool,
    /// Whether the file uses ESM `import`/`export` syntax.
    pub has_esm_syntax: bool,
    /// Whether the file uses CommonJS globals (`require`/`module`/`exports`/`__filename`/`__dirname`).
    pub uses_cjs_globals: bool,
    /// Whether the file has `export * from ...` or `import * as ...`.
    pub has_namespace_or_star: bool,
    /// Whether the file declares `//@tachyon struct` or `//@tachyon-struct`.
    pub has_tachyon_struct: bool,
    /// Whether the file declares `//@tachyon kernel`.
    pub has_tachyon_kernel: bool,
    /// Canonical sorted export signature tokens (used to compute `export_sig_hash`).
    pub export_signature: Vec<String>,
    /// SHA-256 hex digest of the export signature.
    pub export_sig_hash: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CachedModuleEntry {
    pub content_hash: String,
    pub export_sig_hash: String,
    pub scan: ModuleScan,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PersistedScanCache {
    version: u32,
    entries: Vec<(String, CachedModuleEntry)>,
}

/// Thread-safe incremental build cache backed by a project-local cache directory.
pub struct BuildCache {
    dir: PathBuf,
    entries: FxDashMap<String, CachedModuleEntry>,
    dirty: AtomicBool,
}

impl BuildCache {
    /// Opens (or initializes) the build cache under `cache_dir`.
    pub fn open(cache_dir: PathBuf) -> Self {
        let entries = FxDashMap::with_hasher(FxBuildHasher);
        let index_path = cache_dir.join("module-scans.json");
        if let Ok(text) = std::fs::read_to_string(&index_path) {
            if let Ok(persisted) = serde_json::from_str::<PersistedScanCache>(&text) {
                if persisted.version == CACHE_VERSION {
                    for (path, entry) in persisted.entries {
                        entries.insert(path, entry);
                    }
                }
            }
        }
        Self {
            dir: cache_dir,
            entries,
            dirty: AtomicBool::new(false),
        }
    }

    /// Default cache directory for a project entry file.
    pub fn default_dir_for(entry: &Path) -> PathBuf {
        if let Ok(env_dir) = std::env::var("XMAS_BUILD_CACHE_DIR") {
            if !env_dir.is_empty() {
                return PathBuf::from(env_dir);
            }
        }
        let start = entry
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut cur = Some(start.to_path_buf());
        let mut root = start.to_path_buf();
        while let Some(dir) = cur {
            if dir.join("package.json").is_file() || dir.join(".git").exists() {
                root = dir;
                break;
            }
            cur = dir.parent().map(Path::to_path_buf);
        }
        root.join(".xmas-cache").join("build-v1")
    }

    /// Look up a cached scan by canonical path and content hash.
    pub fn get_scan(&self, canonical_path: &str, content_hash: &str) -> Option<ModuleScan> {
        let hit = self.entries.get(canonical_path)?;
        if hit.content_hash == content_hash {
            Some(hit.scan.clone())
        } else {
            None
        }
    }

    /// Returns the previously recorded export signature hash for `canonical_path`, if any.
    #[allow(dead_code)]
    pub fn prev_export_sig(&self, canonical_path: &str) -> Option<String> {
        self.entries
            .get(canonical_path)
            .map(|e| e.export_sig_hash.clone())
    }

    /// Insert or update a module scan entry. Returns `true` if the export signature changed
    /// compared to the previous cached entry (or if there was no previous entry).
    pub fn put_scan(&self, canonical_path: String, content_hash: String, scan: ModuleScan) -> bool {
        let prev_sig = self
            .entries
            .get(&canonical_path)
            .map(|e| e.export_sig_hash.clone());
        let sig_changed = prev_sig.as_deref() != Some(scan.export_sig_hash.as_str());
        let entry = CachedModuleEntry {
            content_hash,
            export_sig_hash: scan.export_sig_hash.clone(),
            scan,
        };
        self.entries.insert(canonical_path, entry);
        self.dirty.store(true, Ordering::Relaxed);
        sig_changed
    }

    /// Flush dirty scan entries to disk atomically (write temp + rename).
    pub fn save(&self) -> std::io::Result<()> {
        if !self.dirty.load(Ordering::Relaxed) {
            return Ok(());
        }
        std::fs::create_dir_all(&self.dir)?;
        let mut entries: Vec<(String, CachedModuleEntry)> = self
            .entries
            .iter()
            .map(|kv| (kv.key().clone(), kv.value().clone()))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        let persisted = PersistedScanCache {
            version: CACHE_VERSION,
            entries,
        };
        let bytes = serde_json::to_vec(&persisted)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;
        let index_path = self.dir.join("module-scans.json");
        let tmp_path = self
            .dir
            .join(format!("module-scans.{}.tmp", std::process::id()));
        std::fs::write(&tmp_path, &bytes)?;
        std::fs::rename(&tmp_path, &index_path)?;
        self.dirty.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Look up a cached compiled AOT image by full graph fingerprint.
    pub fn get_image(&self, graph_key: &str) -> Option<Vec<u8>> {
        let p = self.dir.join("images").join(format!("{graph_key}.timg"));
        std::fs::read(p).ok()
    }

    /// Persist a compiled AOT image under `graph_key`.
    pub fn put_image(&self, graph_key: &str, image_bytes: &[u8]) -> std::io::Result<()> {
        let images_dir = self.dir.join("images");
        std::fs::create_dir_all(&images_dir)?;
        let target = images_dir.join(format!("{graph_key}.timg"));
        let tmp = images_dir.join(format!("{graph_key}.{}.tmp", std::process::id()));
        std::fs::write(&tmp, image_bytes)?;
        std::fs::rename(&tmp, &target)?;
        Ok(())
    }
}

/// Computes lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

/// Computes the deterministic export signature hash from sorted export tokens.
pub fn hash_export_signature(tokens: &[String]) -> String {
    let mut hasher = Sha256::new();
    for tok in tokens {
        hasher.update(tok.as_bytes());
        hasher.update(b"
");
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}
