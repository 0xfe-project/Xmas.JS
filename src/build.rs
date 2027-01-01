//! `xmas build`: compile a JS/TS/JSX/TSX entry file into a standalone native executable via
//! `tachyon-aot` (`Tachyon Image v1` + `TACHEND1` trailer appended to `xmas-stub`).
//!
//! Default path is linkerless (zero `clang` / `ld` invocation). Pass `--linker`
//! to fall back to the system C linker when linking extra native libraries.

use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use codegen_core::OptimizationLevel;
use tachyon_aot::{
    NativeBuildConfig, ParseGoal, SourceKind, compile_source_to_image, compile_source_to_native,
    image::pack_standalone_executable,
};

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
}

fn source_kind_for(path: &Path) -> SourceKind {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "ts" | "mts" | "cts" => SourceKind::TypeScript,
        "tsx" => SourceKind::Tsx,
        "jsx" => SourceKind::Jsx,
        _ => SourceKind::JavaScript,
    }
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
    let exe_name = if cfg!(windows) { "xmas-stub.exe" } else { "xmas-stub" };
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
    let entry = &args.entry;
    if !entry.is_file() {
        bail!("entry file not found: {}", entry.display());
    }

    let source = std::fs::read_to_string(entry)
        .with_context(|| format!("failed to read {}", entry.display()))?;
    let filename = entry
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("entry.js")
        .to_owned();
    let source_kind = source_kind_for(entry);

    let mut output_exe = match args.output {
        Some(p) => p,
        None => {
            let stem = entry
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("app");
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

    let goal = if args.script {
        ParseGoal::Script
    } else {
        ParseGoal::Module
    };
    let opt_level = opt_level_from_u8(args.opt_level);

    if args.linker {
        let mut cfg = NativeBuildConfig::for_workspace(Path::new("."), args.opt_level >= 2);
        cfg.force_linker = true;
        cfg.opt_level = opt_level;
        let artifact = compile_source_to_native(
            &filename,
            &source,
            source_kind,
            goal,
            &output_exe,
            &cfg,
        )
        .map_err(|e| anyhow::anyhow!("AOT native build failed: {e}"))?;
        println!(
            "built {} (linker mode, {} compiled, {} fallback)",
            artifact.executable.display(),
            artifact.njvm_output.compiled_functions,
            artifact.njvm_output.fallback_functions,
        );
        return Ok(());
    }

    let stub_path = find_xmas_stub(args.stub.as_deref())?;
    let (image_bytes, njvm_out) = compile_source_to_image(
        &filename,
        &source,
        source_kind,
        goal,
        opt_level,
        0,
    )
    .map_err(|e| anyhow::anyhow!("AOT image compilation failed: {e}"))?;

    let stub_bytes = std::fs::read(&stub_path)
        .with_context(|| format!("failed to read stub {}", stub_path.display()))?;
    let packed = pack_standalone_executable(&stub_bytes, &image_bytes);
    std::fs::write(&output_exe, packed)
        .with_context(|| format!("failed to write {}", output_exe.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&output_exe, std::fs::Permissions::from_mode(0o755));
    }

    println!(
        "built {} (linkerless, stub={}, image={} B, {} compiled, {} fallback)",
        output_exe.display(),
        stub_path.display(),
        image_bytes.len(),
        njvm_out.compiled_functions,
        njvm_out.fallback_functions,
    );
    Ok(())
}
