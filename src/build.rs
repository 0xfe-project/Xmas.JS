//! `xmas build`: compile a JS/TS/JSX/TSX project into a standalone native executable via
//! `tachyon-aot` (`Tachyon Image v1` + `TACHEND1` trailer appended to `xmas-stub`).
//!
//! Pipeline:
//! 1. Concurrent cached module resolution (`CachedResolver`, zero `oxc_resolver`).
//! 2. Multi-threaded parallel module graph scan (`rayon` + per-file `tsrs` `Region::new_scratch`)
//!    with `(content_hash, export_sig_hash)` incremental cache (`BuildCache`).
//! 3. Direct multi-module AOT linking (`tachyon_aot::compile_modules_to_image`) for pure static
//!    ESM / `//@tachyon struct` / `//@tachyon kernel` graphs, plus companion `XMASPK3` embedded VFS
//!    for dynamic `import()` chunks, CJS/ESM `node_modules`, JSON/Wasm assets, and automatic JSX.
//! 4. Zero-linker packing onto prebuilt `xmas-stub` (pass `--linker` for system `cc`/`ld`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Context};
use codegen_core::OptimizationLevel;
use libxmasrt::pack::{make_payload_fast, PackFile, MAGIC as PACK_MAGIC};
use tachyon_aot::{
    compile_modules_to_image, compile_source_to_image, compile_source_to_native,
    image::pack_standalone_executable, ModuleGraph, ModuleInput, NativeBuildConfig, ParseGoal,
};

use crate::cache::BuildCache;
use crate::graph::{build_module_graph, source_kind_for, ResolvedTarget, ScannedGraph};
use crate::resolver::CachedResolver;

#[derive(clap::Args)]
pub struct BuildArgs {
    /// Entry JS/TS/JSX/TSX module to compile
    #[arg(value_name = "ENTRY")]
    pub entry: PathBuf,

    /// Output executable path (defaults to entry stem in current directory)
    #[arg(short, long, value_name = "FILE")]
    pub output: Option<PathBuf>,

    /// Path to prebuilt `xmas-stub` binary (defaults to sibling of current executable)
    #[arg(long, value_name = "PATH")]
    pub stub: Option<PathBuf>,

    /// Optimization level: 0, 1, 2, or 3
    #[arg(short = 'O', long, default_value_t = 2)]
    pub opt_level: u8,

    /// Force system linker (`clang`/`cc`) instead of linkerless `xmas-stub` packing
    #[arg(long)]
    pub linker: bool,

    /// Compile as script instead of ES module
    #[arg(long)]
    pub script: bool,

    /// Disable incremental build cache
    #[arg(long)]
    pub no_cache: bool,
}

fn opt_level_from_u8(level: u8) -> OptimizationLevel {
    match level {
        0 => OptimizationLevel::O0,
        1 => OptimizationLevel::O1,
        3 => OptimizationLevel::O3,
        _ => OptimizationLevel::O2,
    }
}

fn find_xmas_stub(explicit: Option<&Path>) -> anyhow::Result<PathBuf> {
    if let Some(p) = explicit {
        if !p.is_file() {
            bail!("xmas-stub not found at {}", p.display());
        }
        return Ok(p.to_path_buf());
    }
    let exe_name = if cfg!(windows) {
        "xmas-stub.exe"
    } else {
        "xmas-stub"
    };
    if let Ok(cur) = std::env::current_exe() {
        if let Some(dir) = cur.parent() {
            let sibling = dir.join(exe_name);
            if sibling.is_file() {
                return Ok(sibling);
            }
        }
    }
    for candidate in ["target/release", "target/debug"] {
        let p = Path::new(candidate).join(exe_name);
        if p.is_file() {
            return Ok(p);
        }
    }
    bail!(
        "could not find {exe_name}; build it with `cargo build -p libxmasrt --bin xmas-stub` or pass --stub <path>"
    )
}

pub fn run(args: BuildArgs) -> anyhow::Result<()> {
    let t0 = Instant::now();
    let entry = &args.entry;
    if !entry.is_file() {
        bail!("entry file not found: {}", entry.display());
    }

    let mut output_exe = match args.output {
        Some(p) => p,
        None => {
            let stem = entry.file_stem().and_then(|s| s.to_str()).unwrap_or("app");
            PathBuf::from(stem)
        }
    };
    if cfg!(windows) && output_exe.extension().is_none() {
        output_exe.set_extension("exe");
    }
    if let Some(parent) = output_exe.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
        }
    }

    let opt_level = opt_level_from_u8(args.opt_level);

    // Explicit --linker mode (legacy single-file C linker path)
    if args.linker {
        let source = std::fs::read_to_string(entry)
            .with_context(|| format!("failed to read {}", entry.display()))?;
        let filename = entry
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("entry.js")
            .to_owned();
        let goal = if args.script {
            ParseGoal::Script
        } else {
            ParseGoal::Module
        };
        let mut cfg = NativeBuildConfig::for_workspace(Path::new("."), args.opt_level >= 2);
        cfg.force_linker = true;
        cfg.opt_level = opt_level;
        let artifact = compile_source_to_native(
            &filename,
            &source,
            source_kind_for(entry),
            goal,
            &output_exe,
            &cfg,
        )
        .map_err(|e| anyhow::anyhow!("AOT native build failed: {e}"))?;
        println!(
            "built {} (linker mode, {} compiled, {} fallback, {:.1}ms)",
            artifact.executable.display(),
            artifact.njvm_output.compiled_functions,
            artifact.njvm_output.fallback_functions,
            t0.elapsed().as_secs_f64() * 1000.0,
        );
        return Ok(());
    }

    let stub_path = find_xmas_stub(args.stub.as_deref())?;

    // Script mode: compile single file directly as ParseGoal::Script
    if args.script {
        let source = std::fs::read_to_string(entry)
            .with_context(|| format!("failed to read {}", entry.display()))?;
        let filename = entry
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("entry.js")
            .to_owned();
        let (image_bytes, njvm_out) = compile_source_to_image(
            &filename,
            &source,
            source_kind_for(entry),
            ParseGoal::Script,
            opt_level,
            0,
        )
        .map_err(|e| anyhow::anyhow!("AOT image compilation failed: {e}"))?;
        write_packed_exe(&stub_path, None, &image_bytes, &output_exe)?;
        println!(
            "built {} (script, image={} B, {} compiled, {} fallback, {:.1}ms)",
            output_exe.display(),
            image_bytes.len(),
            njvm_out.compiled_functions,
            njvm_out.fallback_functions,
            t0.elapsed().as_secs_f64() * 1000.0,
        );
        return Ok(());
    }

    // 1. Concurrent cached resolution + parallel module graph scan
    let resolver = CachedResolver::new();
    let cache_dir = BuildCache::default_dir_for(entry);
    let cache = if args.no_cache {
        BuildCache::open(std::env::temp_dir().join(format!("xmas-nocache-{}", std::process::id())))
    } else {
        BuildCache::open(cache_dir)
    };
    let scanned = build_module_graph(entry, &resolver, &cache)?;

    // Determine whether we can use direct multi-module AOT linking for the static closure
    let static_closure = collect_static_closure(&scanned);
    let has_custom_jsx = has_custom_tsconfig_jsx(&scanned, &static_closure, &resolver);
    let static_pure_esm = !has_custom_jsx && is_closure_pure_static_esm(&scanned, &static_closure);
    let has_dynamic_chunks =
        scanned.modules.len() > static_closure.len() || !scanned.dynamic_resolutions.is_empty();

    // Skip direct multi-module AOT when any static module is a large bundled npm dist file (> 64KB)
    // so we avoid unnecessary NJVM lowering work on large third-party libraries.
    let has_large_vendor = static_closure.iter().any(|id| {
        scanned.modules.get(id).is_some_and(|m| {
            m.source.len() > 65_536 && m.path.components().any(|c| c.as_os_str() == "node_modules")
        })
    });
    let direct_aot_attempt = if static_pure_esm && !has_large_vendor {
        let aot_graph = build_tachyon_module_graph(&scanned, &static_closure);
        let graph_key = format!("aot-{}", scanned.fingerprint(args.opt_level, false));
        if !args.no_cache {
            if let Some(cached_img) = cache.get_image(&graph_key) {
                if cached_img.is_empty() {
                    None
                } else {
                    Some((cached_img, 0usize, 0usize))
                }
            } else {
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    compile_modules_to_image(&aot_graph, opt_level, 0)
                })) {
                    Ok(Ok((img, out))) => {
                        let _ = cache.put_image(&graph_key, &img);
                        Some((img, out.compiled_functions, out.fallback_functions))
                    }
                    _ => {
                        let _ = cache.put_image(&graph_key, &[]);
                        None
                    }
                }
            }
        } else {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                compile_modules_to_image(&aot_graph, opt_level, 0)
            })) {
                Ok(Ok((img, out))) => Some((img, out.compiled_functions, out.fallback_functions)),
                _ => None,
            }
        }
    } else {
        None
    };

    let (vfs_payload, image_bytes, compiled_funcs, fallback_funcs, mode_label) =
        if let Some((image_bytes, compiled_funcs, fallback_funcs)) = direct_aot_attempt {
            let vfs_payload = if has_dynamic_chunks {
                Some(build_companion_vfs(&scanned, &resolver)?)
            } else {
                None
            };
            let label = if has_dynamic_chunks {
                "multi-aot+chunks"
            } else {
                "multi-aot"
            };
            (
                vfs_payload,
                image_bytes,
                compiled_funcs,
                fallback_funcs,
                label,
            )
        } else {
            // Hybrid module graph (CJS/ESM interop, node_modules, export *, namespace imports,
            // JSON/Wasm, or automatic tsconfig JSX): pack real module files into companion XMASPK3
            // VFS (zero JS text-level Scope Hoisting) and boot via an AOT-compiled Tachyon Image v1.
            let vfs_payload = build_companion_vfs(&scanned, &resolver)?;
            let launcher_key = format!("launcher-O{}", args.opt_level);
            let (image_bytes, compiled_funcs, fallback_funcs) = if !args.no_cache {
                if let Some(cached_img) = cache.get_image(&launcher_key) {
                    (cached_img, 1usize, 0usize)
                } else {
                    let (img, out) = compile_source_to_image(
                        "__xmas_launcher__.mjs",
                        "import '__xmas_entry__';\n",
                        tachyon_aot::SourceKind::JavaScript,
                        ParseGoal::Module,
                        opt_level,
                        0,
                    )
                    .map_err(|e| anyhow::anyhow!("AOT launcher compilation failed: {e}"))?;
                    let _ = cache.put_image(&launcher_key, &img);
                    (img, out.compiled_functions, out.fallback_functions)
                }
            } else {
                let (img, out) = compile_source_to_image(
                    "__xmas_launcher__.mjs",
                    "import '__xmas_entry__';\n",
                    tachyon_aot::SourceKind::JavaScript,
                    ParseGoal::Module,
                    opt_level,
                    0,
                )
                .map_err(|e| anyhow::anyhow!("AOT launcher compilation failed: {e}"))?;
                (img, out.compiled_functions, out.fallback_functions)
            };
            (
                Some(vfs_payload),
                image_bytes,
                compiled_funcs,
                fallback_funcs,
                "aot-vfs",
            )
        };

    if !args.no_cache {
        let _ = cache.save();
    }

    write_packed_exe(
        &stub_path,
        vfs_payload.as_deref(),
        &image_bytes,
        &output_exe,
    )?;

    println!(
        "built {} ({mode_label}, modules={}, cache={}/{}, image={} B, vfs={} B, {} compiled, {} fallback, {:.1}ms)",
        output_exe.display(),
        scanned.stats.total_modules,
        scanned.stats.cache_hits,
        scanned.stats.total_modules,
        image_bytes.len(),
        vfs_payload.as_ref().map_or(0, Vec::len),
        compiled_funcs,
        fallback_funcs,
        t0.elapsed().as_secs_f64() * 1000.0,
    );
    Ok(())
}

/// Collects module IDs statically reachable from `scanned.entry_id` via `static_resolutions`.
fn collect_static_closure(scanned: &ScannedGraph) -> HashSet<String> {
    let mut visited = HashSet::new();
    let mut stack = vec![scanned.entry_id.clone()];
    while let Some(id) = stack.pop() {
        if !visited.insert(id.clone()) {
            continue;
        }
        for ((imp, _spec), tgt) in &scanned.static_resolutions {
            if imp == &id {
                if let ResolvedTarget::Local(target_id) = tgt {
                    if !visited.contains(target_id) {
                        stack.push(target_id.clone());
                    }
                }
            }
        }
    }
    visited
}

fn is_closure_pure_static_esm(scanned: &ScannedGraph, closure: &HashSet<String>) -> bool {
    for id in closure {
        let Some(m) = scanned.modules.get(id) else {
            return false;
        };
        if m.is_cjs
            || m.is_json
            || m.is_wasm
            || !m.scan.cjs_requires.is_empty()
            || m.scan.has_namespace_or_star
            || (m.scan.uses_cjs_globals && !m.scan.has_esm_syntax)
        {
            return false;
        }
    }
    true
}

fn has_custom_tsconfig_jsx(
    scanned: &ScannedGraph,
    closure: &HashSet<String>,
    resolver: &CachedResolver,
) -> bool {
    for id in closure {
        let Some(m) = scanned.modules.get(id) else {
            continue;
        };
        if matches!(
            m.kind,
            tachyon_aot::SourceKind::Tsx | tachyon_aot::SourceKind::Jsx
        ) {
            if let Some(dir) = m.path.parent() {
                if let Some(ts) = resolver.find_nearest_tsconfig(dir) {
                    if matches!(
                        ts.jsx.as_deref(),
                        Some("react-jsx" | "react-jsxdev" | "react")
                    ) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn build_tachyon_module_graph(scanned: &ScannedGraph, closure: &HashSet<String>) -> ModuleGraph {
    let mut modules = HashMap::with_capacity(closure.len());
    for id in closure {
        if let Some(m) = scanned.modules.get(id) {
            let filename = m
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("module.ts")
                .to_owned();
            modules.insert(
                id.clone(),
                ModuleInput {
                    id: id.clone(),
                    filename,
                    source: m.source.clone(),
                    kind: m.kind,
                },
            );
        }
    }
    let mut resolutions = HashMap::new();
    for ((imp, spec), tgt) in &scanned.static_resolutions {
        if closure.contains(imp) {
            if let ResolvedTarget::Local(target_id) = tgt {
                if closure.contains(target_id) {
                    resolutions.insert((imp.clone(), spec.clone()), target_id.clone());
                }
            }
        }
    }
    ModuleGraph {
        entry: scanned.entry_id.clone(),
        modules,
        resolutions,
    }
}

/// Builds the companion `XMASPK3` VFS payload containing all discovered modules,
/// their enclosing `package.json` / `tsconfig.json` manifests, sibling `.wasm` assets,
/// and `.xmas-aot-manifest.json` with pre-resolved aliases + dynamic chunk mappings.
fn build_companion_vfs(
    scanned: &ScannedGraph,
    resolver: &CachedResolver,
) -> anyhow::Result<Vec<u8>> {
    let mut all_paths: Vec<PathBuf> = scanned.modules.values().map(|m| m.path.clone()).collect();

    // Collect ancestor package.json & tsconfig.json files for all modules
    let mut extra_files: HashSet<PathBuf> = HashSet::new();
    let mut seen_dirs: HashSet<PathBuf> = HashSet::new();
    for m in scanned.modules.values() {
        if let Some(dir) = m.path.parent() {
            if seen_dirs.insert(dir.to_path_buf()) {
                if let Some(pkg) = resolver.find_nearest_package(dir) {
                    let pj = pkg.root.join("package.json");
                    if pj.is_file() {
                        extra_files.insert(resolver.canonicalize(&pj));
                    }
                }
                if let Some(ts) = resolver.find_nearest_tsconfig(dir) {
                    let tj = ts.dir.join("tsconfig.json");
                    if tj.is_file() {
                        extra_files.insert(resolver.canonicalize(&tj));
                    }
                }
                // Auto-embed sibling .wasm assets in module directories (e.g. sql.js / resvg-wasm)
                if let Ok(rd) = std::fs::read_dir(dir) {
                    for ent in rd.flatten() {
                        let p = ent.path();
                        if p.extension().and_then(|e| e.to_str()) == Some("wasm") && p.is_file() {
                            extra_files.insert(resolver.canonicalize(&p));
                        }
                    }
                }
            }
        }
    }
    all_paths.extend(extra_files.iter().cloned());

    let common_root = common_ancestor(&all_paths);

    let rel_of = |p: &Path| -> String {
        let rel = p.strip_prefix(&common_root).unwrap_or(p);
        let s = rel.to_string_lossy().replace('\\', "/");
        s.trim_start_matches('/').to_owned()
    };

    let mut id_to_rel: HashMap<String, String> = HashMap::with_capacity(scanned.modules.len());
    let mut pack_files: Vec<PackFile> =
        Vec::with_capacity(scanned.modules.len() + extra_files.len() + 1);
    let mut packed_names: HashSet<String> = HashSet::new();

    for m in scanned.modules.values() {
        let rel = rel_of(&m.path);
        id_to_rel.insert(m.id.clone(), rel.clone());
        if packed_names.insert(rel.clone()) {
            let data = if let Some(ref raw) = m.raw_bytes {
                raw.clone()
            } else {
                m.source.as_bytes().to_vec()
            };
            pack_files.push(PackFile {
                name: rel,
                data,
                executable: false,
            });
        }
    }

    for extra in &extra_files {
        let rel = rel_of(extra);
        if packed_names.insert(rel.clone()) {
            if let Ok(data) = std::fs::read(extra) {
                pack_files.push(PackFile {
                    name: rel,
                    data,
                    executable: false,
                });
            }
        }
    }

    // Build .xmas-aot-manifest.json: pre-resolved aliases + dynamic chunk map
    let mut aliases: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut dynamic_chunks: BTreeMap<String, String> = BTreeMap::new();

    for ((imp_id, spec), tgt) in scanned
        .static_resolutions
        .iter()
        .chain(scanned.cjs_resolutions.iter())
        .chain(scanned.dynamic_resolutions.iter())
    {
        if let ResolvedTarget::Local(target_id) = tgt {
            if let (Some(imp_rel), Some(tgt_rel)) =
                (id_to_rel.get(imp_id), id_to_rel.get(target_id))
            {
                aliases
                    .entry(imp_rel.clone())
                    .or_default()
                    .insert(spec.clone(), tgt_rel.clone());
            }
        }
    }

    for ((imp_id, spec), tgt) in &scanned.dynamic_resolutions {
        if let ResolvedTarget::Local(target_id) = tgt {
            if let Some(tgt_rel) = id_to_rel.get(target_id) {
                if imp_id == &scanned.entry_id {
                    dynamic_chunks.insert(spec.clone(), tgt_rel.clone());
                } else {
                    dynamic_chunks
                        .entry(spec.clone())
                        .or_insert_with(|| tgt_rel.clone());
                }
            }
        }
    }

    let manifest = serde_json::json!({
        "version": 1,
        "aliases": aliases,
        "dynamic_chunks": dynamic_chunks,
    });
    let manifest_bytes =
        serde_json::to_vec(&manifest).context("failed to serialize .xmas-aot-manifest.json")?;
    pack_files.push(PackFile {
        name: ".xmas-aot-manifest.json".to_owned(),
        data: manifest_bytes,
        executable: false,
    });

    let entry_rel = id_to_rel
        .get(&scanned.entry_id)
        .cloned()
        .context("entry module missing from VFS map")?;

    make_payload_fast(env!("CARGO_PKG_VERSION"), &entry_rel, &pack_files)
        .map_err(|e| anyhow::anyhow!("failed to build companion VFS payload: {e}"))
}

fn common_ancestor(paths: &[PathBuf]) -> PathBuf {
    let Some(first) = paths.first() else {
        return PathBuf::from(".");
    };
    let mut prefix: Vec<Component<'_>> = first.parent().unwrap_or(first).components().collect();
    for p in paths.iter().skip(1) {
        let comps: Vec<Component<'_>> = p.parent().unwrap_or(p).components().collect();
        let mut common = 0;
        while common < prefix.len() && common < comps.len() && prefix[common] == comps[common] {
            common += 1;
        }
        prefix.truncate(common);
    }
    let mut out = PathBuf::new();
    for c in prefix {
        out.push(c.as_os_str());
    }
    if out.as_os_str().is_empty() {
        out.push("/");
    }
    out
}

/// Packs `[ xmas-stub ][ optional XMASPK3 VFS + 16B trailer ][ Tachyon Image v1 ][ 16B TACHEND1 trailer ]`
/// using kernel-level file copy (`std::fs::copy`) + append to avoid duplicating the stub in RAM.
fn write_packed_exe(
    stub_path: &Path,
    vfs_payload: Option<&[u8]>,
    image_bytes: &[u8],
    output_exe: &Path,
) -> anyhow::Result<()> {
    use std::io::Write;
    std::fs::copy(stub_path, output_exe).with_context(|| {
        format!(
            "failed to copy stub {} to {}",
            stub_path.display(),
            output_exe.display()
        )
    })?;
    let mut out = std::fs::OpenOptions::new()
        .append(true)
        .open(output_exe)
        .with_context(|| format!("failed to open {} for append", output_exe.display()))?;
    if let Some(vfs) = vfs_payload {
        out.write_all(vfs)?;
        out.write_all(&(vfs.len() as u64).to_le_bytes())?;
        out.write_all(PACK_MAGIC)?;
    }
    let trailer = pack_standalone_executable(&[], image_bytes);
    out.write_all(&trailer)?;
    out.flush()?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(output_exe, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}
