//! `xmas compile`: a program, bundled, appended to a runtime binary. See runtime/docs/compile.md.
//!
//! What is packed is what `xmas bundle` writes (or wrote: `--from`), plus `--assets`, plus, when
//! packages were left as imports, the installed copies of those packages and what they depend on.
//! A payload of one file runs from memory; anything more is unpacked once (runtime/src/pack.rs).
//!
//! What it is appended to is a "stub": by default the full-embed build of this xmas's release for
//! the target, downloaded and checked once (runtime/src/stubs.rs), never this binary, which carries
//! the bundler.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use xmas_runtime::bundle;
use xmas_runtime::pack::{self, PackFile};
use xmas_runtime::stubs::{self, Build};

use crate::{BundleFormat, BundlePackages, BundleSourcemap};

/// `xmas compile`'s flags: what to pack, what onto, and the bundle's own flags.
#[derive(clap::Args)]
pub struct CompileArgs {
    /// Entry module (.ts, .tsx, .js ...). With --from, the entry file inside that directory
    /// (default: its only top-level .js/.mjs/.cjs, else main.js or index.js)
    #[arg(value_name = "ENTRY")]
    entry: Option<PathBuf>,

    /// Output file (default: the entry's name; `.exe` is added for a windows target)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Pack an existing `xmas bundle` output directory, every chunk in it, instead of bundling
    #[arg(long, value_name = "DIR")]
    from: Option<PathBuf>,

    /// A directory carried beside the program, under its own name: `--assets public` is read as
    /// `new URL('./public/x', import.meta.url)`
    #[arg(long, value_name = "DIR")]
    assets: Option<PathBuf>,

    /// The runtime to append to: `full` (the full-embed build, the default), `small` (small-embed:
    /// no xmas:ffi, xmas:sqlite or xmas:image), or the path of a binary
    #[arg(long, value_name = "full|small|PATH")]
    stub: Option<String>,

    /// The platform to build for, as a target triple; its stub is downloaded from the release
    #[arg(long, value_name = "TRIPLE")]
    target: Option<String>,

    /// The release to download stubs from (default: this xmas's own)
    #[arg(long, value_name = "TAG")]
    release: Option<String>,

    /// Minify
    #[arg(long)]
    minify: bool,

    /// Split shared and dynamically imported code into chunks (the default: a chunk is read from
    /// the embedded file system when it is first imported, so a start compiles only what it reaches)
    #[arg(long, overrides_with = "no_split")]
    split: bool,

    /// One file instead of chunks: every module is compiled at the start
    #[arg(long, overrides_with = "split")]
    no_split: bool,

    /// Also carry the files this glob matches, at their place in the source tree (repeatable); see
    /// `xmas bundle --asset`
    #[arg(long = "asset", value_name = "GLOB")]
    asset: Vec<String>,

    /// Output format of the bundle
    #[arg(long, value_enum, default_value_t = BundleFormat::Esm)]
    format: BundleFormat,

    /// Carry source maps (linked, inline or hidden)
    #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "linked", value_name = "KIND")]
    sourcemap: Option<BundleSourcemap>,

    /// Replace a global expression with a value (repeatable)
    #[arg(long, value_name = "K=V")]
    define: Vec<String>,

    /// The tsconfig.json to read
    #[arg(long, value_name = "PATH")]
    tsconfig: Option<PathBuf>,

    /// Which packages stay imports: bundle (none, the default), deps or external. Those that do are
    /// carried in a node_modules of their own, with their production dependencies
    #[arg(long, value_enum, default_value_t = BundlePackages::Bundle)]
    packages: BundlePackages,

    /// Keep this specifier as an import (repeatable); its package is carried in node_modules
    #[arg(long, value_name = "PATTERN")]
    external: Vec<String>,

    /// Put this specifier inside the bundle (repeatable)
    #[arg(long, value_name = "PATTERN")]
    no_external: Vec<String>,

    /// With --packages deps, keep workspace packages as imports too
    #[arg(long)]
    external_workspace: bool,
}

/// Which stub, as asked.
enum StubChoice {
    Build(Build),
    Path(PathBuf),
}

pub fn run(args: CompileArgs, own_build: Option<Build>) -> anyhow::Result<()> {
    let version = env!("CARGO_PKG_VERSION");
    let explicit_stub = args.stub.is_some();
    let choice = match args.stub.as_deref() {
        None | Some("full") | Some("full-embed") => StubChoice::Build(Build::FullEmbed),
        Some("small") | Some("small-embed") => StubChoice::Build(Build::SmallEmbed),
        Some(path) => StubChoice::Path(PathBuf::from(path)),
    };
    let host = stubs::host_target();
    let target = match (&args.target, &choice) {
        (Some(target), _) => {
            if !stubs::TARGETS.contains(&target.as_str()) {
                bail!("--target {target}: a release has stubs for {}", stubs::TARGETS.join(", "));
            }
            target.clone()
        }
        // A binary given by path is for whatever its header says.
        (None, StubChoice::Path(path)) => {
            let head = read_head(path)?;
            stubs::target_of(&head).map(str::to_owned).or(host.map(str::to_owned)).unwrap_or_default()
        }
        (None, StubChoice::Build(_)) => host
            .map(str::to_owned)
            .context("this platform has no release stubs; give one with --stub <path>")?,
    };

    // 1. The program: the files of a bundle.
    let cwd = std::env::current_dir()?;
    let scratch = std::env::temp_dir().join(format!("xmas-compile-{}", std::process::id()));
    let _cleanup = RemoveOnDrop(scratch.clone());
    let (bundle_dir, entry_name, project) = match &args.from {
        Some(dir) => {
            if !dir.is_dir() {
                bail!("--from {}: not a directory", dir.display());
            }
            let entry = match &args.entry {
                Some(entry) => entry.to_string_lossy().replace('\\', "/"),
                None => find_entry(dir)?,
            };
            if !dir.join(&entry).is_file() {
                bail!("--from {}: there is no {entry} in it", dir.display());
            }
            (dir.clone(), entry, xmas_runtime::paths::canonicalize(dir)?)
        }
        None => {
            let Some(entry) = &args.entry else {
                bail!("name the entry module, as in `xmas compile src/main.ts`, or pack a bundle with --from dist/");
            };
            if !entry.is_file() {
                bail!("entry file not found: {}", entry.display());
            }
            let output = bundle_into(&args, entry, &scratch)?;
            let name = output.entries[0]
                .strip_prefix(&scratch)
                .unwrap_or(&output.entries[0])
                .to_string_lossy()
                .replace('\\', "/");
            let project = xmas_runtime::paths::canonicalize(entry)?
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| cwd.clone());
            (scratch.clone(), name, project)
        }
    };
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    collect(&bundle_dir, &bundle_dir, "", &mut files, &mut dirs)?;

    // 2. What the bundle still imports: builtins are the runtime's; packages are carried.
    let mut specifiers = Vec::new();
    for file in files.iter().filter(|f| is_js(&f.name)) {
        let source = String::from_utf8_lossy(&file.data);
        specifiers.extend(bundle::imported_specifiers(Path::new(&file.name), &source));
    }
    let uses_ffi = specifiers.iter().any(|s| s == "xmas:ffi" || s == "bun:ffi");
    let mut packages: Vec<String> = specifiers
        .iter()
        .filter(|s| !bundle::is_builtin(s))
        .filter_map(|s| bundle::package_name(s))
        .map(str::to_owned)
        .collect();
    packages.sort();
    packages.dedup();
    if !packages.is_empty() {
        let before = files.len();
        let carried = node_modules(&project, &packages, &mut files)?;
        if !carried.is_empty() {
            println!(
                "Carrying {} package{} in node_modules ({} files): {}",
                carried.len(),
                if carried.len() == 1 { "" } else { "s" },
                files.len() - before,
                carried.join(", ")
            );
        }
    }

    // 3. Assets, under the directory's own name.
    if let Some(assets) = &args.assets {
        if !assets.is_dir() {
            bail!("--assets {}: not a directory", assets.display());
        }
        let name = xmas_runtime::paths::canonicalize(assets)?
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "assets".into());
        let before = files.len();
        collect(assets, assets, &name, &mut files, &mut dirs)?;
        println!("Carrying {} asset files under {name}/", files.len() - before);
    }

    if uses_ffi && matches!(choice, StubChoice::Build(Build::SmallEmbed)) {
        bail!("the program imports xmas:ffi (or bun:ffi), which the small-embed build does not have; use --stub full");
    }

    let payload = pack::make_payload_with_dirs(version, &entry_name, &files, &dirs).map_err(anyhow::Error::msg)?;

    // 4. The stub.
    let tag = args
        .release
        .clone()
        .unwrap_or_else(|| stubs::release_tag(version, option_env!("XMAS_RELEASE_TAG")));
    let say = |message: &str| println!("{message}");
    let stub = match &choice {
        StubChoice::Path(path) => {
            if !path.is_file() {
                bail!("--stub {}: no such file (the builds are `full` and `small`)", path.display());
            }
            path.clone()
        }
        StubChoice::Build(build) if Some(*build) == own_build && Some(target.as_str()) == host => {
            std::env::current_exe()?
        }
        StubChoice::Build(build) => match stubs::fetch(*build, &target, &tag, &say) {
            Ok(path) => path,
            Err(error) if !explicit_stub && args.target.is_none() => {
                let own = std::env::current_exe()?;
                eprintln!();
                eprintln!("warning: could not get the {} stub for {target} ({tag}):", build.name());
                eprintln!("warning:   {error}");
                eprintln!("warning: packing onto this xmas instead, which carries the bundler (rolldown, tokio):");
                eprintln!(
                    "warning: THE EXECUTABLE WILL BE LARGER than it needs to be ({} of runtime).",
                    human(std::fs::metadata(&own).map(|m| m.len()).unwrap_or(0))
                );
                eprintln!(
                    "warning: download xmas-{}-<tag>-{target} from a release and pass it with --stub <path>,",
                    build.name()
                );
                eprintln!("warning: or name the release with --release <tag>.");
                eprintln!();
                own
            }
            Err(error) => bail!("{error}"),
        },
    };
    let stub_bytes = std::fs::read(&stub).with_context(|| format!("read {}", stub.display()))?;
    let stub_target = stubs::target_of(&stub_bytes);
    if let Some(found) = stub_target.filter(|found| *found != target) {
        bail!("the stub {} is for {found}, not {target}", stub.display());
    }
    if pack::read_trailer(&stub)?.is_some() {
        bail!("the stub {} already carries a program", stub.display());
    }

    // 5. The executable.
    let windows = stubs::is_windows(&target);
    let out_path = match &args.output {
        // Windows runs nothing without its extension.
        Some(path) if windows && path.extension().is_none() => path.with_extension("exe"),
        Some(path) => path.clone(),
        None => {
            let stem = Path::new(&entry_name)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "main".into());
            PathBuf::from(if windows { format!("{stem}.exe") } else { stem })
        }
    };
    let temp = out_path.with_file_name(format!(
        ".{}.{}.tmp",
        out_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        std::process::id()
    ));
    if let Some(dir) = out_path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("mkdir {}", dir.display()))?;
    }
    std::fs::write(&temp, &stub_bytes).with_context(|| format!("write {}", temp.display()))?;
    let written = pack::append_payload_to_exe(&temp, &payload).map_err(anyhow::Error::msg).and_then(|()| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&temp, &out_path).with_context(|| format!("write {}", out_path.display()))
    });
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written?;

    let total = std::fs::metadata(&out_path)?.len();
    println!(
        "  stub     {}  {} ({})",
        human(stub_bytes.len() as u64),
        stub.display(),
        stub_target.unwrap_or("unknown target")
    );
    println!(
        "  payload  {}  {} file{} ({} of them), read in place from the executable",
        human(payload.len() as u64),
        files.len(),
        if files.len() == 1 { "" } else { "s" },
        human(files.iter().map(|f| f.data.len() as u64).sum())
    );
    println!("✓ {}  {}  ({target})", out_path.display(), human(total));
    Ok(())
}

/// Bundle `entry` into `dir` with the flags `xmas compile` passes on.
fn bundle_into(args: &CompileArgs, entry: &Path, dir: &Path) -> anyhow::Result<bundle::Output> {
    let mut define = Vec::new();
    for pair in &args.define {
        let Some((key, value)) = pair.split_once('=') else {
            bail!("--define {pair}: expected KEY=VALUE");
        };
        define.push((key.trim().to_owned(), value.to_owned()));
    }
    let options = bundle::Options {
        entries: vec![entry.to_path_buf()],
        out_dir: dir.to_path_buf(),
        outfile: None,
        clean: false,
        minify: args.minify,
        split: Some(!args.no_split),
        assets: args.asset.clone(),
        format: match args.format {
            BundleFormat::Esm => bundle::Format::Esm,
            BundleFormat::Cjs => bundle::Format::Cjs,
        },
        sourcemap: args.sourcemap.map(|kind| match kind {
            BundleSourcemap::Linked => bundle::Sourcemap::Linked,
            BundleSourcemap::Inline => bundle::Sourcemap::Inline,
            BundleSourcemap::Hidden => bundle::Sourcemap::Hidden,
        }),
        define,
        tsconfig: args.tsconfig.clone(),
        packages: match args.packages {
            BundlePackages::Bundle => bundle::Packages::Bundle,
            BundlePackages::Deps => bundle::Packages::Deps,
            BundlePackages::External => bundle::Packages::External,
        },
        external: args.external.clone(),
        no_external: args.no_external.clone(),
        external_workspace: args.external_workspace,
    };
    println!("Bundling {}...", entry.display());
    let output = xmas_runtime::run_bundle(&options).map_err(|message| anyhow::anyhow!("{message}\nerror: the bundle failed"))?;
    for warning in &output.warnings {
        eprintln!("{warning}");
    }
    Ok(output)
}

/// The entry of a bundle directory: its only top-level script, else `main.js` or `index.js`.
fn find_entry(dir: &Path) -> anyhow::Result<String> {
    let mut scripts = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_file() && is_js(&name) {
            scripts.push(name);
        }
    }
    scripts.sort();
    if scripts.len() == 1 {
        return Ok(scripts.remove(0));
    }
    for name in ["main.js", "main.mjs", "main.cjs", "index.js", "index.mjs", "index.cjs"] {
        if scripts.iter().any(|s| s == name) {
            return Ok(name.to_owned());
        }
    }
    bail!(
        "--from {}: which file is the entry? There are {}; name it, as in `xmas compile --from {} main.js`",
        dir.display(),
        scripts.join(", "),
        dir.display()
    )
}

fn is_js(name: &str) -> bool {
    [".js", ".mjs", ".cjs"].iter().any(|ext| name.ends_with(ext))
}

/// Every file under `dir`, named `<prefix>/<path from root>`; a directory with nothing in it goes
/// into `dirs`.
fn collect(root: &Path, dir: &Path, prefix: &str, out: &mut Vec<PackFile>, dirs: &mut Vec<String>) -> anyhow::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    if entries.is_empty() && dir != root {
        let rel = dir.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
        dirs.push(if prefix.is_empty() { rel } else { format!("{prefix}/{rel}") });
    }
    for entry in entries {
        let path = entry.path();
        let meta = std::fs::metadata(&path)?;
        if meta.is_dir() {
            collect(root, &path, prefix, out, dirs)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
            let name = if prefix.is_empty() { rel } else { format!("{prefix}/{rel}") };
            out.push(PackFile { name, data: std::fs::read(&path)?, executable: is_executable(&meta) });
        }
    }
    Ok(())
}

#[cfg(unix)]
fn is_executable(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_meta: &std::fs::Metadata) -> bool {
    false
}

/// The packages a bundle left as imports, and the production dependencies of each, as installed
/// above `project` (which is what its lockfile installed), laid out in a `node_modules` of the
/// payload's own: each package at the top when the name is free there, else inside the package that
/// needs that other copy. Never a devDependency, never a package nothing imports.
fn node_modules(project: &Path, packages: &[String], files: &mut Vec<PackFile>) -> anyhow::Result<Vec<String>> {
    // Where each name sits at the top, and which real directory it is.
    let mut top: BTreeMap<String, PathBuf> = BTreeMap::new();
    // Real directories already carried, and where.
    let mut placed: BTreeMap<PathBuf, String> = BTreeMap::new();
    // (name, the directory to look for it from, the payload directory of the package that needs it)
    let mut queue: VecDeque<(String, PathBuf, Option<String>, bool)> =
        packages.iter().map(|name| (name.clone(), project.to_path_buf(), None, false)).collect();
    let mut carried = Vec::new();
    while let Some((name, from, parent, optional)) = queue.pop_front() {
        let Some(real) = bundle::installed_copy(&from, &name) else {
            if !optional {
                eprintln!(
                    "warning: the bundle imports {name}, which is not installed above {}; it is not carried, \
                     and importing it will fail where the program runs",
                    from.display()
                );
            }
            continue;
        };
        if placed.contains_key(&real) {
            continue;
        }
        let place = match top.get(&name) {
            None => {
                top.insert(name.clone(), real.clone());
                format!("node_modules/{name}")
            }
            Some(other) if *other == real => continue,
            // Another version already has the top: this one goes inside the package that wants it.
            Some(_) => match &parent {
                Some(parent) => format!("{parent}/node_modules/{name}"),
                None => format!("node_modules/{name}"),
            },
        };
        placed.insert(real.clone(), place.clone());
        carried.push(place.trim_start_matches("node_modules/").to_owned());
        collect_package(&real, &real, &place, files)?;

        let manifest = std::fs::read_to_string(real.join("package.json")).unwrap_or_default();
        let manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap_or_default();
        for (field, optional) in [("dependencies", false), ("optionalDependencies", true), ("peerDependencies", true)] {
            if let Some(map) = manifest.get(field).and_then(|v| v.as_object()) {
                for dep in map.keys() {
                    queue.push_back((dep.clone(), real.clone(), Some(place.clone()), optional));
                }
            }
        }
    }
    Ok(carried)
}

/// A package's files, without its own `node_modules` (what it needs from there is carried on its
/// own, by [`node_modules`]).
fn collect_package(root: &Path, dir: &Path, prefix: &str, out: &mut Vec<PackFile>) -> anyhow::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        if entry.file_name() == "node_modules" {
            continue;
        }
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if meta.is_dir() {
            collect_package(root, &path, prefix, out)?;
        } else if meta.is_file() {
            let rel = path.strip_prefix(root)?.to_string_lossy().replace('\\', "/");
            out.push(PackFile {
                name: format!("{prefix}/{rel}"),
                data: std::fs::read(&path)?,
                executable: is_executable(&meta),
            });
        }
    }
    Ok(())
}

fn read_head(path: &Path) -> anyhow::Result<Vec<u8>> {
    use std::io::Read;
    let mut head = vec![0u8; 4096];
    let mut file = std::fs::File::open(path).with_context(|| format!("--stub {}", path.display()))?;
    let read = file.read(&mut head)?;
    head.truncate(read);
    Ok(head)
}

pub fn human(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
