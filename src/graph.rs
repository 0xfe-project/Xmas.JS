//! Multi-threaded parallel module graph scanner using `rayon` and per-file
//! `tsrs_core::arena::Region::new_scratch`, backed by `BuildCache` keyed by
//! `(content_hash, export_sig_hash)`.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{bail, Context};
use rayon::prelude::*;
use rustc_hash::FxHashMap;
use sha2::{Digest, Sha256};
use tachyon_aot::SourceKind;
use tsrs_ast::{Kind as K, ModifierFlags, Node, SourceFileParseOptions};
use tsrs_core::{ScriptKind, P};

use crate::cache::{hash_export_signature, sha256_hex, BuildCache, ModuleScan};
use crate::resolver::{CachedResolver, ResolveMode, ResolvedModule};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedTarget {
    Builtin(String),
    Local(String),
    External(String),
}

#[derive(Clone, Debug)]
pub struct ScannedModule {
    pub id: String,
    pub path: PathBuf,
    pub source: String,
    pub raw_bytes: Option<Vec<u8>>,
    pub kind: SourceKind,
    pub is_cjs: bool,
    pub is_json: bool,
    pub is_wasm: bool,
    pub content_hash: String,
    pub scan: ModuleScan,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ScanStats {
    pub total_modules: usize,
    pub cache_hits: usize,
    #[allow(dead_code)]
    pub cache_misses: usize,
    #[allow(dead_code)]
    pub sig_changed: usize,
}

#[derive(Clone, Debug)]
pub struct ScannedGraph {
    pub entry_id: String,
    pub modules: FxHashMap<String, ScannedModule>,
    pub static_resolutions: FxHashMap<(String, String), ResolvedTarget>,
    pub cjs_resolutions: FxHashMap<(String, String), ResolvedTarget>,
    pub dynamic_resolutions: FxHashMap<(String, String), ResolvedTarget>,
    pub stats: ScanStats,
}

impl ScannedGraph {
    /// Computes a deterministic SHA-256 fingerprint for the entire module graph + build options.
    pub fn fingerprint(&self, opt_level: u8, script_mode: bool) -> String {
        let mut hasher = Sha256::new();
        hasher.update(
            b"xmas-graph-v1
",
        );
        hasher.update(self.entry_id.as_bytes());
        hasher.update([opt_level, u8::from(script_mode)]);

        let mut ordered: Vec<&ScannedModule> = self.modules.values().collect();
        ordered.sort_by(|a, b| a.id.cmp(&b.id));
        for m in ordered {
            hasher.update(m.id.as_bytes());
            hasher.update(b":");
            hasher.update(m.content_hash.as_bytes());
            hasher.update(b":");
            hasher.update(m.scan.export_sig_hash.as_bytes());
            hasher.update(
                b"
",
            );
        }

        let mut res_sorted: Vec<(&(String, String), &ResolvedTarget)> =
            self.static_resolutions.iter().collect();
        res_sorted.sort_by(|a, b| a.0.cmp(b.0));
        for ((imp, spec), tgt) in res_sorted {
            hasher.update(imp.as_bytes());
            hasher.update(b"->");
            hasher.update(spec.as_bytes());
            hasher.update(b"=");
            match tgt {
                ResolvedTarget::Builtin(b) => {
                    hasher.update(b"B:");
                    hasher.update(b.as_bytes());
                }
                ResolvedTarget::Local(l) => {
                    hasher.update(b"L:");
                    hasher.update(l.as_bytes());
                }
                ResolvedTarget::External(e) => {
                    hasher.update(b"E:");
                    hasher.update(e.as_bytes());
                }
            }
            hasher.update(
                b"
",
            );
        }

        let digest = hasher.finalize();
        let mut out = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(&mut out, "{b:02x}");
        }
        out
    }

    /// Returns whether the entire graph is pure static ESM compatible with direct AOT linking
    /// (no CJS modules, no JSON/Wasm modules, no namespace/star re-exports, no dynamic imports).
    #[allow(dead_code)]
    pub fn is_pure_static_esm(&self) -> bool {
        for m in self.modules.values() {
            if m.is_cjs
                || m.is_json
                || m.is_wasm
                || !m.scan.cjs_requires.is_empty()
                || !m.scan.dynamic_imports.is_empty()
                || m.scan.has_dynamic_expr_import
                || m.scan.has_namespace_or_star
                || (m.scan.uses_cjs_globals && !m.scan.has_esm_syntax)
            {
                return false;
            }
        }
        true
    }

    /// Returns whether any module uses `//@tachyon struct` or `//@tachyon kernel`.
    #[allow(dead_code)]
    pub fn has_tachyon_extensions(&self) -> bool {
        self.modules
            .values()
            .any(|m| m.scan.has_tachyon_struct || m.scan.has_tachyon_kernel)
    }
}

pub fn source_kind_for(path: &Path) -> SourceKind {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "ts" | "mts" | "cts" => SourceKind::TypeScript,
        "tsx" => SourceKind::Tsx,
        "jsx" => SourceKind::Jsx,
        _ => SourceKind::JavaScript,
    }
}

fn tsrs_script_kind(kind: SourceKind) -> ScriptKind {
    match kind {
        SourceKind::JavaScript => ScriptKind::JS,
        SourceKind::TypeScript => ScriptKind::TS,
        SourceKind::Tsx => ScriptKind::TSX,
        SourceKind::Jsx => ScriptKind::JSX,
    }
}

fn virtual_filename(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::JavaScript => "/input.js",
        SourceKind::TypeScript => "/input.ts",
        SourceKind::Tsx => "/input.tsx",
        SourceKind::Jsx => "/input.jsx",
    }
}

/// Scans a single source file using a dedicated thread-local `Region::new_scratch` arena.
pub fn scan_module_source(path: &Path, source: &str, kind: SourceKind) -> ModuleScan {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "json" || ext == "wasm" {
        let export_signature = vec!["default".to_owned()];
        let export_sig_hash = hash_export_signature(&export_signature);
        return ModuleScan {
            static_imports: Vec::new(),
            cjs_requires: Vec::new(),
            dynamic_imports: Vec::new(),
            has_dynamic_expr_import: false,
            has_esm_syntax: false,
            uses_cjs_globals: false,
            has_namespace_or_star: false,
            has_tachyon_struct: false,
            has_tachyon_kernel: false,
            export_signature,
            export_sig_hash,
        };
    }

    let has_tachyon_struct =
        source.contains("@tachyon struct") || source.contains("@tachyon-struct");
    let has_tachyon_kernel = source.contains("@tachyon kernel");

    let region = tsrs_core::arena::Region::new_scratch(65536);
    let _scope = region.enter();
    let file = tsrs_parser::parse_source_file(
        SourceFileParseOptions {
            file_name: virtual_filename(kind).into(),
            ..Default::default()
        },
        source,
        tsrs_script_kind(kind),
    );

    let mut visitor = ScanVisitor::default();
    for &stmt in file.statements().nodes() {
        visitor.visit_top_level(stmt);
    }
    visitor.visit_exprs(file.as_node());

    visitor.export_signature.sort();
    visitor.export_signature.dedup();
    let export_sig_hash = hash_export_signature(&visitor.export_signature);

    ModuleScan {
        static_imports: visitor.static_imports,
        cjs_requires: visitor.cjs_requires,
        dynamic_imports: visitor.dynamic_imports,
        has_dynamic_expr_import: visitor.has_dynamic_expr_import,
        has_esm_syntax: visitor.has_esm_syntax,
        uses_cjs_globals: visitor.uses_cjs_globals,
        has_namespace_or_star: visitor.has_namespace_or_star,
        has_tachyon_struct,
        has_tachyon_kernel,
        export_signature: visitor.export_signature,
        export_sig_hash,
    }
}

#[derive(Default)]
struct ScanVisitor {
    static_imports: Vec<String>,
    cjs_requires: Vec<String>,
    dynamic_imports: Vec<String>,
    has_dynamic_expr_import: bool,
    has_esm_syntax: bool,
    uses_cjs_globals: bool,
    has_namespace_or_star: bool,
    export_signature: Vec<String>,
}

impl ScanVisitor {
    fn push_unique(vec: &mut Vec<String>, val: String) {
        if !vec.contains(&val) {
            vec.push(val);
        }
    }

    fn visit_top_level(&mut self, stmt: P<Node>) {
        match stmt.kind() {
            K::ImportDeclaration => {
                self.has_esm_syntax = true;
                if stmt.is_type_only() {
                    return;
                }
                if let Some(clause_node) = stmt.import_clause() {
                    let clause = clause_node.as_import_clause();
                    if let Some(nb) = clause.named_bindings {
                        if nb.kind() == K::NamespaceImport {
                            self.has_namespace_or_star = true;
                        }
                    }
                }
                if let Some(spec) = stmt.module_specifier().and_then(string_literal_value) {
                    Self::push_unique(&mut self.static_imports, spec);
                }
            }
            K::ExportDeclaration => {
                self.has_esm_syntax = true;
                if stmt.is_type_only() {
                    return;
                }
                let mod_spec = stmt.module_specifier().and_then(string_literal_value);
                if let Some(ref spec) = mod_spec {
                    Self::push_unique(&mut self.static_imports, spec.clone());
                }
                let decl = stmt.as_export_declaration();
                match decl.export_clause {
                    None => {
                        self.has_namespace_or_star = true;
                        if let Some(spec) = mod_spec {
                            self.export_signature.push(format!("*:{spec}"));
                        }
                    }
                    Some(clause) if clause.kind() == K::NamespaceExport => {
                        self.has_namespace_or_star = true;
                        let name = clause.as_namespace_export().name().text();
                        if let Some(spec) = mod_spec {
                            self.export_signature.push(format!("ns:{name}:{spec}"));
                        } else {
                            self.export_signature.push(format!("ns:{name}"));
                        }
                    }
                    Some(clause) if clause.kind() == K::NamedExports => {
                        for &el in clause.as_named_exports().elements.nodes() {
                            if el.is_type_only() {
                                continue;
                            }
                            let es = el.as_export_specifier();
                            let exported = es.name().text();
                            self.export_signature.push(format!("named:{exported}"));
                        }
                    }
                    _ => {}
                }
            }
            K::ExportAssignment => {
                self.has_esm_syntax = true;
                self.export_signature.push("default".to_owned());
            }
            _ => {
                if tsrs_ast::has_modifier(stmt, ModifierFlags::Export) {
                    self.has_esm_syntax = true;
                    if tsrs_ast::has_modifier(stmt, ModifierFlags::Default) {
                        self.export_signature.push("default".to_owned());
                    }
                    self.collect_exported_decl_names(stmt);
                }
            }
        }
    }

    fn collect_exported_decl_names(&mut self, stmt: P<Node>) {
        match stmt.kind() {
            K::FunctionDeclaration | K::ClassDeclaration | K::EnumDeclaration => {
                if let Some(name) = stmt.name() {
                    self.export_signature.push(format!("named:{}", name.text()));
                }
            }
            K::VariableStatement => {
                let vs = stmt.as_variable_statement();
                for &decl in vs
                    .declaration_list
                    .as_variable_declaration_list()
                    .declarations
                    .nodes()
                {
                    if let Some(name) = decl.name() {
                        self.collect_binding_names(name);
                    }
                }
            }
            K::ModuleDeclaration => {
                if let Some(name) = stmt.name() {
                    self.export_signature.push(format!("named:{}", name.text()));
                }
            }
            _ => {}
        }
    }

    fn collect_binding_names(&mut self, node: P<Node>) {
        match node.kind() {
            K::Identifier => {
                self.export_signature.push(format!("named:{}", node.text()));
            }
            K::ObjectBindingPattern | K::ArrayBindingPattern => {
                node.for_each_child(&mut |child| {
                    if child.kind() == K::BindingElement {
                        if let Some(name) = child.name() {
                            self.collect_binding_names(name);
                        }
                    }
                    false
                });
            }
            _ => {}
        }
    }

    fn visit_exprs(&mut self, node: P<Node>) {
        match node.kind() {
            K::CallExpression => {
                let call = node.as_call_expression();
                let callee = unwrap_parens(call.expression);
                let args = call.arguments.nodes();
                if callee.kind() == K::ImportKeyword {
                    if let Some(&first) = args.first() {
                        if let Some(spec) = string_literal_value(first) {
                            Self::push_unique(&mut self.dynamic_imports, spec);
                        } else {
                            self.has_dynamic_expr_import = true;
                        }
                    }
                } else if callee.kind() == K::Identifier && callee.text() == "require" {
                    self.uses_cjs_globals = true;
                    if args.len() == 1 {
                        if let Some(spec) = string_literal_value(args[0]) {
                            Self::push_unique(&mut self.cjs_requires, spec);
                        }
                    }
                }
            }
            K::Identifier => {
                let text = node.text();
                if matches!(text, "module" | "exports" | "__filename" | "__dirname") {
                    self.uses_cjs_globals = true;
                }
            }
            _ => {}
        }
        node.for_each_child(&mut |child| {
            self.visit_exprs(child);
            false
        });
    }
}

fn unwrap_parens(mut n: P<Node>) -> P<Node> {
    while n.kind() == K::ParenthesizedExpression {
        n = n.as_parenthesized_expression().expression();
    }
    n
}

fn string_literal_value(n: P<Node>) -> Option<String> {
    let n = unwrap_parens(n);
    match n.kind() {
        K::StringLiteral | K::NoSubstitutionTemplateLiteral => Some(n.text().to_owned()),
        _ => None,
    }
}

struct WaveResult {
    module: ScannedModule,
    static_edges: Vec<(String, ResolvedTarget)>,
    cjs_edges: Vec<(String, ResolvedTarget)>,
    dynamic_edges: Vec<(String, ResolvedTarget)>,
    new_files: Vec<PathBuf>,
}

/// Builds the complete module dependency graph starting from `entry` in parallel waves.
pub fn build_module_graph(
    entry: &Path,
    resolver: &CachedResolver,
    cache: &BuildCache,
) -> anyhow::Result<ScannedGraph> {
    let entry_canon = resolver.canonicalize(entry);
    if !entry_canon.is_file() {
        bail!("entry file not found: {}", entry.display());
    }
    let entry_id = libxmasrt::paths::specifier(&entry_canon);

    let mut modules: FxHashMap<String, ScannedModule> = FxHashMap::default();
    let mut static_resolutions: FxHashMap<(String, String), ResolvedTarget> = FxHashMap::default();
    let mut cjs_resolutions: FxHashMap<(String, String), ResolvedTarget> = FxHashMap::default();
    let mut dynamic_resolutions: FxHashMap<(String, String), ResolvedTarget> = FxHashMap::default();

    let mut seen: HashSet<PathBuf> = HashSet::new();
    seen.insert(entry_canon.clone());
    let mut frontier: Vec<PathBuf> = vec![entry_canon];

    let cache_hits = AtomicUsize::new(0);
    let cache_misses = AtomicUsize::new(0);
    let sig_changed = AtomicUsize::new(0);

    while !frontier.is_empty() {
        let wave_results: Vec<anyhow::Result<WaveResult>> = frontier
            .into_par_iter()
            .map(|path| {
                let id = libxmasrt::paths::specifier(&path);
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let is_wasm = ext == "wasm";
                let is_json = ext == "json";

                let (source, raw_bytes, content_hash) = if is_wasm {
                    let bytes = std::fs::read(&path)
                        .with_context(|| format!("failed to read {}", path.display()))?;
                    let hash = sha256_hex(&bytes);
                    (String::new(), Some(bytes), hash)
                } else {
                    let text = std::fs::read_to_string(&path)
                        .with_context(|| format!("failed to read {}", path.display()))?;
                    let hash = sha256_hex(text.as_bytes());
                    (text, None, hash)
                };

                let kind = source_kind_for(&path);
                let scan = if let Some(hit) = cache.get_scan(&id, &content_hash) {
                    cache_hits.fetch_add(1, Ordering::Relaxed);
                    hit
                } else {
                    cache_misses.fetch_add(1, Ordering::Relaxed);
                    let scanned = scan_module_source(&path, &source, kind);
                    if cache.put_scan(id.clone(), content_hash.clone(), scanned.clone()) {
                        sig_changed.fetch_add(1, Ordering::Relaxed);
                    }
                    scanned
                };

                let is_cjs = !is_wasm
                    && !is_json
                    && !scan.has_esm_syntax
                    && (resolver.is_cjs_file(&path) || scan.uses_cjs_globals);

                let mut static_edges = Vec::new();
                let mut cjs_edges = Vec::new();
                let mut dynamic_edges = Vec::new();
                let mut new_files = Vec::new();

                // Static ESM imports
                for spec in &scan.static_imports {
                    match resolver.resolve(&path, spec, ResolveMode::Import) {
                        Ok(ResolvedModule::Builtin(b)) => {
                            static_edges.push((spec.clone(), ResolvedTarget::Builtin(b)));
                        }
                        Ok(ResolvedModule::External(e)) => {
                            static_edges.push((spec.clone(), ResolvedTarget::External(e)));
                        }
                        Ok(ResolvedModule::File(target_path)) => {
                            let target_id = libxmasrt::paths::specifier(&target_path);
                            static_edges.push((spec.clone(), ResolvedTarget::Local(target_id)));
                            new_files.push(target_path);
                        }
                        Err(err) => {
                            bail!(
                                "failed to resolve '{}' from {}: {}",
                                spec,
                                path.display(),
                                err
                            );
                        }
                    }
                }

                // If TSX/JSX with automatic jsxImportSource in tsconfig, also include runtime
                if matches!(kind, SourceKind::Tsx | SourceKind::Jsx) {
                    if let Some(dir) = path.parent() {
                        if let Some(ts) = resolver.find_nearest_tsconfig(dir) {
                            if let Some(ref jis) = ts.jsx_import_source {
                                let jsx_spec = format!("{jis}/jsx-runtime");
                                if let Ok(ResolvedModule::File(target_path)) =
                                    resolver.resolve(&path, &jsx_spec, ResolveMode::Import)
                                {
                                    let target_id = libxmasrt::paths::specifier(&target_path);
                                    static_edges.push((jsx_spec, ResolvedTarget::Local(target_id)));
                                    new_files.push(target_path);
                                }
                            }
                        }
                    }
                }

                // CJS require() calls (best-effort for optional/conditional requires)
                for spec in &scan.cjs_requires {
                    match resolver.resolve(&path, spec, ResolveMode::Require) {
                        Ok(ResolvedModule::Builtin(b)) => {
                            cjs_edges.push((spec.clone(), ResolvedTarget::Builtin(b)));
                        }
                        Ok(ResolvedModule::External(e)) => {
                            cjs_edges.push((spec.clone(), ResolvedTarget::External(e)));
                        }
                        Ok(ResolvedModule::File(target_path)) => {
                            let target_id = libxmasrt::paths::specifier(&target_path);
                            cjs_edges.push((spec.clone(), ResolvedTarget::Local(target_id)));
                            new_files.push(target_path);
                        }
                        Err(_) => {
                            // Conditional / optional require() inside try/catch in npm packages
                        }
                    }
                }

                // Dynamic import("...") string literals (best-effort)
                for spec in &scan.dynamic_imports {
                    match resolver.resolve(&path, spec, ResolveMode::Import) {
                        Ok(ResolvedModule::Builtin(b)) => {
                            dynamic_edges.push((spec.clone(), ResolvedTarget::Builtin(b)));
                        }
                        Ok(ResolvedModule::External(e)) => {
                            dynamic_edges.push((spec.clone(), ResolvedTarget::External(e)));
                        }
                        Ok(ResolvedModule::File(target_path)) => {
                            let target_id = libxmasrt::paths::specifier(&target_path);
                            dynamic_edges.push((spec.clone(), ResolvedTarget::Local(target_id)));
                            new_files.push(target_path);
                        }
                        Err(_) => {}
                    }
                }

                Ok(WaveResult {
                    module: ScannedModule {
                        id,
                        path,
                        source,
                        raw_bytes,
                        kind,
                        is_cjs,
                        is_json,
                        is_wasm,
                        content_hash,
                        scan,
                    },
                    static_edges,
                    cjs_edges,
                    dynamic_edges,
                    new_files,
                })
            })
            .collect();

        // Sort wave results deterministically by module id before merging.
        let mut sorted_wave: BTreeMap<String, WaveResult> = BTreeMap::new();
        for res in wave_results {
            let wr = res?;
            sorted_wave.insert(wr.module.id.clone(), wr);
        }

        let mut next_frontier = Vec::new();
        for (mod_id, wr) in sorted_wave {
            for (spec, tgt) in wr.static_edges {
                static_resolutions.insert((mod_id.clone(), spec), tgt);
            }
            for (spec, tgt) in wr.cjs_edges {
                cjs_resolutions.insert((mod_id.clone(), spec), tgt);
            }
            for (spec, tgt) in wr.dynamic_edges {
                dynamic_resolutions.insert((mod_id.clone(), spec), tgt);
            }
            for nf in wr.new_files {
                if seen.insert(nf.clone()) {
                    next_frontier.push(nf);
                }
            }
            modules.insert(mod_id, wr.module);
        }
        frontier = next_frontier;
    }

    let stats = ScanStats {
        total_modules: modules.len(),
        cache_hits: cache_hits.load(Ordering::Relaxed),
        cache_misses: cache_misses.load(Ordering::Relaxed),
        sig_changed: sig_changed.load(Ordering::Relaxed),
    };

    Ok(ScannedGraph {
        entry_id,
        modules,
        static_resolutions,
        cjs_resolutions,
        dynamic_resolutions,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    fn tmpdir(label: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let n = SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "xmas-graph-test-{}-{}-{}",
            label,
            std::process::id(),
            n
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parallel_scan_and_incremental_export_sig_cache() {
        let dir = tmpdir("inc");
        let cache_dir = dir.join(".cache");
        std::fs::write(
            dir.join("math.ts"),
            "export function add(a: number, b: number): number { return a + b; }
export const BASE = 10;
",
        )
        .unwrap();
        std::fs::write(
            dir.join("lazy.ts"),
            "export const lazyVal = 99;
",
        )
        .unwrap();
        std::fs::write(
            dir.join("entry.ts"),
            "import { add, BASE } from './math';
import fs from 'node:fs';
export async function main() { const m = await import('./lazy'); return add(BASE, m.lazyVal); }
",
        )
        .unwrap();

        let resolver = CachedResolver::new();
        let cache = BuildCache::open(cache_dir.clone());
        let g1 = build_module_graph(&dir.join("entry.ts"), &resolver, &cache).unwrap();
        assert_eq!(g1.stats.total_modules, 3);
        assert_eq!(g1.stats.cache_hits, 0);
        assert_eq!(g1.stats.cache_misses, 3);
        assert_eq!(g1.stats.sig_changed, 3);
        cache.save().unwrap();

        // Hot rebuild with no changes: 100% cache hit
        let resolver2 = CachedResolver::new();
        let cache2 = BuildCache::open(cache_dir.clone());
        let g2 = build_module_graph(&dir.join("entry.ts"), &resolver2, &cache2).unwrap();
        assert_eq!(g2.stats.total_modules, 3);
        assert_eq!(g2.stats.cache_hits, 3);
        assert_eq!(g2.stats.cache_misses, 0);
        assert_eq!(g2.fingerprint(2, false), g1.fingerprint(2, false));

        // Edit body of math.ts without changing export signature
        std::fs::write(
            dir.join("math.ts"),
            "export function add(a: number, b: number): number { return a + b + 1; }
export const BASE = 10;
",
        )
        .unwrap();
        let resolver3 = CachedResolver::new();
        let cache3 = BuildCache::open(cache_dir.clone());
        let g3 = build_module_graph(&dir.join("entry.ts"), &resolver3, &cache3).unwrap();
        assert_eq!(g3.stats.cache_hits, 2);
        assert_eq!(g3.stats.cache_misses, 1);
        assert_eq!(g3.stats.sig_changed, 0);
        assert_ne!(g3.fingerprint(2, false), g1.fingerprint(2, false));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
