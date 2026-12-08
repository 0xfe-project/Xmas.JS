//! The one command line this project has.
//!
//! The package manager used to parse its own argv with its own copy of these subcommands, and the
//! binary then translated one parser's types into the other's. It is a module of the runtime now,
//! so what is below is the only parser: a subcommand either goes to `xmas_runtime::package` or to
//! the runtime itself, and the command functions take plain values.

use std::ffi::OsString;
#[cfg(feature = "compile")]
use std::path::Path;
use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};
use compact_str::CompactString;
use xmas_runtime::package::{self, commands, Options};

/// What `xmas --version` prints after the name: a release build names itself (see the features in
/// Cargo.toml), so a binary tells which of the release builds it is. A build that is none of them
/// says "(libc)" when it has xmas:ffi.
#[cfg(feature = "standalone")]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (standalone)");
#[cfg(all(feature = "full-embed", not(feature = "standalone")))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (full-embed)");
#[cfg(all(feature = "small-embed", not(any(feature = "standalone", feature = "full-embed"))))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (small-embed)");
#[cfg(all(feature = "libc", not(any(feature = "standalone", feature = "full-embed", feature = "small-embed"))))]
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " (libc)");
#[cfg(not(any(feature = "libc", feature = "standalone", feature = "full-embed", feature = "small-embed")))]
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Xmas.JS - A Modern System Scripting Runtime for the JavaScript Era
#[derive(Parser)]
#[command(name = "xmas", author, version = VERSION, about, long_about = None)]
#[command(propagate_version = true)]
struct Cli {
    /// Print verbose logs
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Refuse to modify the lockfile
    #[arg(long, global = true)]
    immutable: bool,

    /// Run in a custom working directory
    #[arg(long, global = true, alias = "cwd")]
    working_dir: Option<PathBuf>,

    /// Load this module before the entry script or each test file, in order (repeatable)
    #[arg(long, global = true, value_name = "FILE")]
    preload: Vec<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    // ==================== Package Manager ====================
    /// Install packages defined in package.json
    #[command(alias = "i")]
    Install,

    /// Add package to package.json
    #[command(alias = "a")]
    Add {
        /// Package names to add
        names: Vec<CompactString>,
        /// Add to `devDependencies` instead of `dependencies`
        #[arg(short = 'D', long)]
        dev: bool,
        /// Pin dependencies to a specific version
        #[arg(long, alias = "exact")]
        pin: bool,
    },

    /// Remove package from package.json
    #[command(alias = "rm")]
    Remove {
        /// Package names to remove
        names: Vec<CompactString>,
        /// Remove from `devDependencies` instead of `dependencies`
        #[arg(short = 'D', long)]
        dev: bool,
    },

    /// Run a script defined in package.json
    Run {
        /// Script name
        name: CompactString,
        /// Watch files for changes
        #[arg(long)]
        watch: Vec<PathBuf>,
    },

    /// Prepare and save a newly planned lockfile
    Update,

    /// Update packages to the latest available version
    Upgrade {
        /// Pin dependencies to a specific version
        #[arg(long)]
        pin: bool,
    },

    /// Clean node_modules and cache
    Clean,

    /// Execute a command (not a script)
    Exec {
        /// Executable to run
        exe: OsString,
        /// Arguments to pass
        args: Vec<OsString>,
    },

    /// Find all uses of a given package
    Why {
        /// Package name
        name: CompactString,
        /// Package version
        // The id cannot be "version": clap already has one, from the --version flag.
        #[arg(id = "package_version")]
        version: Option<node_semver::Version>,
    },

    /// Create new project from a starter kit
    Create {
        /// Starter kit name (e.g., vite, next)
        name: CompactString,
    },

    /// Download and execute a package (like npx)
    #[command(name = "x")]
    Dlx {
        /// Package name
        name: OsString,
        /// Arguments to pass
        args: Vec<OsString>,
    },

    /// Run the tests (files named *.test.ts, *_test.ts, *.spec.ts and the like)
    Test {
        /// Only the files whose path contains one of these
        filters: Vec<String>,

        /// Per-test timeout in milliseconds
        #[arg(long, default_value_t = 5000)]
        timeout: u64,

        /// Stop after the first failure
        #[arg(long)]
        bail: bool,

        /// Only run tests whose full name matches this regular expression
        #[arg(short = 't', long)]
        test_name_pattern: Option<String>,

        /// Number of test files to run in parallel (0 selects automatically up to 4)
        #[arg(short = 'j', long)]
        concurrency: Option<usize>,

        /// Internal worker mode for running one file cleanly in a subprocess
        #[arg(long, hide = true)]
        worker: bool,
    },

    /// Bundle a program and what it imports into one JavaScript file (or a few)
    ///
    /// The output runs as `xmas dist/main.js`. See runtime/docs/bundle.md.
    Bundle(BundleArgs),

    /// Compile a module into a standalone executable
    Compile {
        /// Entry module (.ts, .tsx or .js)
        entry: PathBuf,

        /// Output file (default: ./xmas-compiled)
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Assets directory to include (e.g. public/)
        #[arg(long)]
        assets: Option<PathBuf>,
    },

    /// `xmas <file> [args]`: run a module as a program
    #[command(external_subcommand)]
    Script(Vec<OsString>),

    // ==================== Server ====================
    /// Serve a module as an HTTP app
    Serve {
        /// Entry module (.ts, .tsx or .js)
        entry: PathBuf,

        /// Port to listen on
        #[arg(short, long, default_value_t = 8000)]
        port: u16,

        /// Address to bind
        #[arg(long, default_value = "0.0.0.0")]
        host: String,

        /// How many worker threads, and so how many realms; defaults to one per core
        #[arg(short, long)]
        workers: Option<usize>,
    },
}

/// `xmas bundle`'s flags, after tsdown's.
#[cfg(feature = "compile")]
#[derive(clap::Args)]
struct BundleArgs {
    /// Entry modules (.ts, .tsx, .js, .mjs ...); each becomes `<out-dir>/<file stem>.js`
    #[arg(required = true, value_name = "ENTRIES")]
    entries: Vec<PathBuf>,

    /// Output directory
    #[arg(short = 'o', long, value_name = "DIR", default_value = "dist")]
    out_dir: PathBuf,

    /// One entry only: write the entry chunk to exactly this file
    #[arg(long, value_name = "FILE", conflicts_with = "clean")]
    outfile: Option<PathBuf>,

    /// Empty the output directory before writing
    #[arg(long)]
    clean: bool,

    /// Minify (off by default: dead code is still dropped, names and lines are kept)
    #[arg(long)]
    minify: bool,

    /// Split shared and dynamically imported code into chunks (the default with several entries)
    #[arg(long, overrides_with = "no_split")]
    split: bool,

    /// Put everything, dynamic imports included, into one file (the default with one entry)
    #[arg(long, overrides_with = "split")]
    no_split: bool,

    /// Output format
    #[arg(long, value_enum, default_value_t = BundleFormat::Esm)]
    format: BundleFormat,

    /// Write source maps: linked (a .map file beside each chunk, the default), inline or hidden
    #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "linked", value_name = "KIND")]
    sourcemap: Option<BundleSourcemap>,

    /// Replace a global expression with a value, as in `--define process.env.NODE_ENV='"production"'` (repeatable)
    #[arg(long, value_name = "K=V")]
    define: Vec<String>,

    /// The tsconfig.json to read (default: the nearest one to each file)
    #[arg(long, value_name = "PATH")]
    tsconfig: Option<PathBuf>,

    /// Which packages stay imports: bundle (none), deps (package.json dependencies,
    /// peerDependencies and optionalDependencies) or external (all)
    #[arg(long, value_enum, default_value_t = BundlePackages::Bundle)]
    packages: BundlePackages,

    /// Keep this specifier (and its subpaths; `*` globs) as an import, over --packages (repeatable)
    #[arg(long, value_name = "PATTERN")]
    external: Vec<String>,

    /// Put this specifier inside the bundle, over --packages and --external (repeatable)
    #[arg(long, value_name = "PATTERN")]
    no_external: Vec<String>,

    /// With --packages deps, keep workspace packages as imports too (by default they are bundled)
    #[arg(long)]
    external_workspace: bool,
}

/// A build without the bundler takes `xmas bundle` with anything after it, only to say where the
/// bundler is: the flags above would be dead weight in the embed builds.
#[cfg(not(feature = "compile"))]
#[derive(clap::Args)]
struct BundleArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
    _args: Vec<std::ffi::OsString>,
}

#[cfg(feature = "compile")]
#[derive(Clone, Copy, clap::ValueEnum)]
enum BundleFormat {
    Esm,
    Cjs,
}

#[cfg(feature = "compile")]
#[derive(Clone, Copy, clap::ValueEnum)]
enum BundleSourcemap {
    Linked,
    Inline,
    Hidden,
}

#[cfg(feature = "compile")]
#[derive(Clone, Copy, clap::ValueEnum)]
enum BundlePackages {
    Bundle,
    Deps,
    External,
}

struct EvalArgs {
    working_dir: Option<PathBuf>,
    preloads: Vec<PathBuf>,
    code: String,
    script_args: Vec<String>,
}

/// Detect `xmas -e <code> [args...]` / `--eval` before `Cli::parse()` so flags inside `args`
/// (e.g. `--env-prefix` or `--` forwarded to `process.argv`) are never swallowed by clap.
fn parse_eval_args() -> Option<Result<EvalArgs, String>> {
    let mut args = std::env::args_os().skip(1).peekable();
    let mut working_dir: Option<PathBuf> = None;
    let mut preloads: Vec<PathBuf> = Vec::new();
    while let Some(arg) = args.peek() {
        let text = arg.to_str()?;
        if text == "-e" || text == "--eval" {
            args.next();
            let code = match args.next() {
                Some(value) => value.to_string_lossy().into_owned(),
                None => return Some(Err("error: -e/--eval requires a script string".to_string())),
            };
            let mut script_args: Vec<String> =
                args.map(|value| value.to_string_lossy().into_owned()).collect();
            if script_args.first().is_some_and(|value| value == "--") {
                script_args.remove(0);
            }
            return Some(Ok(EvalArgs {
                working_dir,
                preloads,
                code,
                script_args,
            }));
        }
        if let Some(code) = text.strip_prefix("--eval=") {
            let code = code.to_owned();
            args.next();
            let mut script_args: Vec<String> =
                args.map(|value| value.to_string_lossy().into_owned()).collect();
            if script_args.first().is_some_and(|value| value == "--") {
                script_args.remove(0);
            }
            return Some(Ok(EvalArgs {
                working_dir,
                preloads,
                code,
                script_args,
            }));
        }
        if text == "--working-dir" || text == "--cwd" {
            args.next();
            let dir = args.next()?;
            working_dir = Some(PathBuf::from(dir));
            continue;
        }
        if let Some(dir) = text
            .strip_prefix("--working-dir=")
            .or_else(|| text.strip_prefix("--cwd="))
        {
            let dir = dir.to_owned();
            args.next();
            working_dir = Some(PathBuf::from(dir));
            continue;
        }
        if text == "--preload" {
            args.next();
            let file = args.next()?;
            preloads.push(PathBuf::from(file));
            continue;
        }
        if let Some(file) = text.strip_prefix("--preload=") {
            preloads.push(PathBuf::from(file.to_owned()));
            args.next();
            continue;
        }
        if text == "-v" || text == "--verbose" || text == "--immutable" {
            args.next();
            continue;
        }
        return None;
    }
    None
}

fn main() -> anyhow::Result<()> {
    #[cfg(windows)]
    xmas_runtime::host::exec::clear_stdio_inheritance();

    // If this binary carries an embedded app, extract and run it immediately
    if let Some(result) = xmas_runtime::pack::try_run_embedded() {
        return match result {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(e) => Err(anyhow::anyhow!(e)),
        };
    }

    if let Some(eval) = parse_eval_args() {
        let eval = match eval {
            Ok(eval) => eval,
            Err(message) => {
                eprintln!("{message}");
                std::process::exit(2);
            }
        };
        if let Some(cwd) = &eval.working_dir {
            std::env::set_current_dir(cwd)?;
        }
        return match xmas_runtime::entry::run_eval_with_preloads_exit(
            &eval.code,
            &eval.preloads,
            &eval.script_args,
        ) {
            Ok(0) => Ok(()),
            Ok(code) => std::process::exit(code),
            Err(message) => {
                eprintln!("error: {message}");
                std::process::exit(1);
            }
        };
    }

    let cli = Cli::parse();

    if let Some(cwd) = &cli.working_dir {
        std::env::set_current_dir(cwd)?;
    }

    let options = Options::new().verbose(cli.verbose).immutable(cli.immutable);

    let Some(command) = cli.command else {
        Cli::command().print_help()?;
        return Ok(());
    };

    match command {
        Commands::Serve {
            entry,
            port,
            host,
            workers,
        } => serve(&entry, &host, port, workers),

        #[cfg(feature = "compile")]
        Commands::Bundle(args) => cmd_bundle(args),

        #[cfg(not(feature = "compile"))]
        Commands::Bundle(_) => {
            eprintln!(
                "error: xmas {VERSION} has no bundler; `xmas bundle` is in the standalone build (the \
                 xmas-<tag>-<target> release assets), or build with --features compile"
            );
            std::process::exit(2)
        }

        #[cfg(feature = "compile")]
        Commands::Compile { entry, output, assets } => cmd_compile(&entry, output.as_deref(), assets.as_deref()),

        #[cfg(not(feature = "compile"))]
        Commands::Compile { .. } => {
            eprintln!(
                "error: xmas {VERSION} has no bundler; `xmas compile` is in the standalone build (the \
                 xmas-<tag>-<target> release assets), or build with --features compile"
            );
            std::process::exit(2)
        }

        Commands::Script(words) => {
            let file = PathBuf::from(&words[0]);
            if !file.is_file() {
                eprintln!("error: unrecognized subcommand or missing file '{}'", file.display());
                std::process::exit(2);
            }
            let script_args: Vec<String> = words
                .iter()
                .map(|word| word.to_string_lossy().into_owned())
                .collect();
            match xmas_runtime::entry::run_file_with_preloads_exit(
                &file,
                &cli.preload,
                (!cli.preload.is_empty()).then_some(script_args.as_slice()),
            ) {
                Ok(0) => Ok(()),
                Ok(code) => std::process::exit(code),
                Err(message) => {
                    eprintln!("error: {message}");
                    std::process::exit(1)
                }
            }
        }

        Commands::Test {
            filters,
            timeout,
            bail,
            test_name_pattern,
            concurrency,
            worker,
        } => {
            let concurrency = concurrency
                .or_else(|| {
                    std::env::var("XMAS_TEST_CONCURRENCY")
                        .ok()
                        .and_then(|s| s.parse::<usize>().ok())
                })
                .unwrap_or(0);
            let options = xmas_runtime::testrun::Options {
                timeout_ms: timeout,
                bail,
                name_pattern: test_name_pattern,
                preload: cli.preload,
                concurrency,
                parallel_exe: if worker { None } else { std::env::current_exe().ok() },
                worker,
            };
            let root = std::env::current_dir()?;
            if xmas_runtime::testrun::run(&root, &filters, &options) {
                Ok(())
            } else {
                std::process::exit(1)
            }
        }

        // The package manager: one call per command, and the trace and the progress bars are put
        // away afterwards whatever the command did.
        command => package_command(command, options),
    }
}

/// Run one package manager command, and put away what it left behind.
fn package_command(command: Commands, options: Options) -> anyhow::Result<()> {
    package::install_error_reporter().map_err(anyhow::Error::msg)?;
    xmas_runtime::package::progress::set_verbose(options.verbose);

    let done = match command {
        Commands::Compile { .. } | Commands::Bundle(_) => {
            unreachable!("compile and bundle are handled before package_command")
        }
        Commands::Install => commands::cmd_install(&options),
        Commands::Update => commands::cmd_update(&options),
        Commands::Add { names, dev, pin } => commands::cmd_add(&names, dev, pin, &options),
        Commands::Run { name, watch } => commands::cmd_run(&options, &name, &watch),
        Commands::Clean => commands::cmd_clean(),
        Commands::Upgrade { pin } => commands::cmd_upgrade(pin),
        Commands::Exec { exe, args } => commands::cmd_exec(&options, &exe, &args),
        Commands::Remove { names, dev } => commands::cmd_remove(&names, dev, &options),
        Commands::Why { name, version } => commands::cmd_why(&name, version.as_ref()),
        Commands::Create { name } => commands::cmd_create(&options, &name),
        Commands::Dlx { name, args } => commands::exec::cmd_download_and_exec(&options, &name, &args),
        Commands::Serve { .. } | Commands::Test { .. } | Commands::Script(_) => {
            unreachable!("serve and test are handled before this")
        }
    };

    package::finish();

    done.map_err(|error| anyhow::anyhow!("{error:#}"))
}


#[cfg(feature = "compile")]
fn cmd_compile(entry: &Path, output: Option<&Path>, assets: Option<&Path>) -> anyhow::Result<()> {
    use std::env::consts::EXE_SUFFIX;
    use xmas_runtime::{bundle, pack};

    let out_path = output.unwrap_or_else(|| {
        Path::new(if EXE_SUFFIX.is_empty() { "xmas-compiled" } else { "xmas-compiled.exe" })
    });

    if !entry.exists() {
        anyhow::bail!("entry file not found: {}", entry.display());
    }

    println!("Bundling {}...", entry.display());
    let temp_dir = std::env::temp_dir().join(format!("xmas-compile-{}", std::process::id()));
    std::fs::create_dir_all(&temp_dir)?;
    // One file: the payload carries main.js and nothing beside it, so no chunk may be split off.
    let options = bundle::Options {
        entries: vec![entry.to_path_buf()],
        outfile: Some(temp_dir.join("main.js")),
        split: Some(false),
        ..Default::default()
    };
    let output = bundle::bundle(&options).map_err(|e| anyhow::anyhow!(e))?;
    for warning in &output.warnings {
        eprintln!("{warning}");
    }
    let bundle_path = &output.entries[0];
    let bundle_bytes = std::fs::read(bundle_path)?;
    println!("  → {} ({} bytes)", bundle_path.display(), bundle_bytes.len());

    let mut asset_files = Vec::new();
    if let Some(assets_dir) = assets {
        if assets_dir.is_dir() {
            println!("Collecting assets from {}...", assets_dir.display());
            collect_assets_recursive(assets_dir, assets_dir, &mut asset_files)?;
            println!("  → {} files", asset_files.len());
        }
    }

    println!("Creating payload...");
    let payload = pack::make_payload(&bundle_bytes, &asset_files).map_err(|e| anyhow::anyhow!(e))?;
    println!("  → {} bytes compressed", payload.len());

    let exe_src = std::env::current_exe()?;
    println!("Copying runtime from {}...", exe_src.display());
    std::fs::copy(&exe_src, out_path)?;

    println!("Appending payload to {}...", out_path.display());
    pack::append_payload_to_exe(out_path, &payload).map_err(|e| anyhow::anyhow!(e))?;

    // Make executable on Unix
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(out_path)?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(out_path, perms)?;
    }

    std::fs::remove_dir_all(&temp_dir).ok();
    println!("✓ Created {}", out_path.display());
    Ok(())
}

#[cfg(feature = "compile")]
fn cmd_bundle(args: BundleArgs) -> anyhow::Result<()> {
    use xmas_runtime::bundle;

    let mut define = Vec::new();
    for pair in &args.define {
        let Some((key, value)) = pair.split_once('=') else {
            anyhow::bail!("--define {pair}: expected KEY=VALUE, as in --define process.env.NODE_ENV='\"production\"'");
        };
        define.push((key.trim().to_owned(), value.to_owned()));
    }
    let options = bundle::Options {
        entries: args.entries,
        out_dir: args.out_dir,
        outfile: args.outfile,
        clean: args.clean,
        minify: args.minify,
        split: if args.split {
            Some(true)
        } else if args.no_split {
            Some(false)
        } else {
            None
        },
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
        tsconfig: args.tsconfig,
        packages: match args.packages {
            BundlePackages::Bundle => bundle::Packages::Bundle,
            BundlePackages::Deps => bundle::Packages::Deps,
            BundlePackages::External => bundle::Packages::External,
        },
        external: args.external,
        no_external: args.no_external,
        external_workspace: args.external_workspace,
    };
    let started = std::time::Instant::now();
    let output = match bundle::bundle(&options) {
        Ok(output) => output,
        Err(message) => {
            eprintln!("{message}");
            eprintln!("error: the bundle failed");
            std::process::exit(1)
        }
    };
    for warning in &output.warnings {
        eprintln!("{warning}");
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let mut total = 0;
    for file in &output.files {
        let size = std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
        total += size;
        let shown = file.strip_prefix(&cwd).unwrap_or(file);
        println!("  {}  {}", shown.display(), human_size(size));
    }
    println!(
        "{} file{}, {} in {} ms",
        output.files.len(),
        if output.files.len() == 1 { "" } else { "s" },
        human_size(total),
        started.elapsed().as_millis()
    );
    Ok(())
}

#[cfg(feature = "compile")]
fn human_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(feature = "compile")]
fn collect_assets_recursive(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, Vec<u8>)>,
) -> anyhow::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_assets_recursive(root, &path, out)?;
        } else if path.is_file() {
            let rel = path.strip_prefix(root)?.to_string_lossy().into_owned();
            let data = std::fs::read(&path)?;
            out.push((rel, data));
        }
    }
    Ok(())
}

/// Serve an app until the process is stopped.
///
/// The runtime runs its own worker threads and its own executor, so there is nothing here to
/// drive: this is a plain blocking call, and the process ends on a signal.
fn serve(
    entry: &std::path::Path,
    host: &str,
    port: u16,
    workers: Option<usize>,
) -> anyhow::Result<()> {
    let workers = workers.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map(|count| count.get())
            .unwrap_or(1)
    });
    let addr = format!("{host}:{port}");
    // Bound, not dropped: the handle owns the workers, and the loop below never ends to release it.
    let _server =
        xmas_runtime::entry::serve_app(&addr, workers, entry).map_err(|e| anyhow::anyhow!("{e}"))?;
    eprintln!("xmas: listening on http://{addr} ({workers} workers)");

    // The runtime runs its own threads; this one has nothing left to do but wait for a signal.
    loop {
        std::thread::park();
    }
}
