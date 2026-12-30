//! `xmas bundle`: a program and what it imports, put into one JavaScript file (or a few) by rolldown.
//!
//! This module only exists when the `compile` feature is enabled. It drives rolldown
//! synchronously: a tokio runtime is created here, used for the bundle, then dropped. Nothing the
//! runtime itself does goes through it, so a build without the feature has neither rolldown nor
//! tokio in it.
//!
//! What stays an `import` in the output, and what is put inside it, is decided in one place,
//! [`Externals::is_external`], which rolldown calls for every specifier it meets. See
//! `runtime/docs/bundle.md` for the rules as a user reads them.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use rolldown::{
    Bundler, BundlerOptions, CodeSplittingMode, InputItem, IsExternal, OutputFormat, Platform, RawMinifyOptions,
    ResolveOptions, SourceMapType, TsConfig,
};

/// Which third-party packages stay imports: tsdown's and esbuild's `--packages`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Packages {
    /// Every package is put inside; only the runtime's own modules stay imports.
    #[default]
    Bundle,
    /// The packages the nearest package.json lists as `dependencies`, `peerDependencies` or
    /// `optionalDependencies` stay imports; `devDependencies`, workspace packages and the program's
    /// own files are put inside.
    Deps,
    /// Every bare package name stays an import.
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Format {
    #[default]
    Esm,
    Cjs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sourcemap {
    /// A `.map` file beside each chunk, named by a `//# sourceMappingURL` comment.
    Linked,
    /// The map inside the chunk, as a data URL.
    Inline,
    /// A `.map` file and no comment.
    Hidden,
}

/// Everything `xmas bundle` takes.
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub entries: Vec<PathBuf>,
    /// Where the files go. Relative to the working directory.
    pub out_dir: PathBuf,
    /// One entry only: the entry chunk is written to exactly this file (its directory takes any
    /// other chunk).
    pub outfile: Option<PathBuf>,
    /// Empty the output directory first.
    pub clean: bool,
    /// Full minification. Off, the output still loses dead code, but keeps its names and lines.
    pub minify: bool,
    /// `None` is the default: no splitting for one entry, splitting for several.
    pub split: Option<bool>,
    pub format: Format,
    pub sourcemap: Option<Sourcemap>,
    pub define: Vec<(String, String)>,
    /// `None` finds the tsconfig.json nearest to each file, as rolldown does by default.
    pub tsconfig: Option<PathBuf>,
    pub packages: Packages,
    /// Patterns that stay imports, over `packages`.
    pub external: Vec<String>,
    /// Patterns that are put inside, over `packages` and over `external`.
    pub no_external: Vec<String>,
    /// In `deps` mode, keep workspace packages as imports too, instead of putting them inside.
    pub external_workspace: bool,
    /// `--asset` globs: more files for the asset tree, at their place in the source tree.
    pub assets: Vec<String>,
}

/// What a bundle wrote.
#[derive(Debug)]
pub struct Output {
    /// The entry chunks, in the order of the entries.
    pub entries: Vec<PathBuf>,
    /// Every chunk and source map written (workers' too).
    pub files: Vec<PathBuf>,
    /// Every file copied into `<out>/_assets/`.
    pub assets: Vec<PathBuf>,
    /// Rolldown's warnings, each already a readable message with its place in the source.
    pub warnings: Vec<String>,
}

/// The modules node ships, as node names them in `require('module').builtinModules`. A bare
/// `import 'fs'` of one of these is the runtime's (or, for one xmas does not have, an error the
/// runtime reports where the program runs): never something to look for in node_modules.
///
/// The list is node's rather than the subset xmas ships (runtime/src/modules), on purpose: a
/// module xmas lacks cannot be put inside a bundle either, and leaving it an import keeps the
/// error the same as running the sources.
pub const NODE_BUILTINS: &[&str] = &[
    "_http_agent", "_http_client", "_http_common", "_http_incoming", "_http_outgoing", "_http_server",
    "_stream_duplex", "_stream_passthrough", "_stream_readable", "_stream_transform", "_stream_wrap",
    "_stream_writable", "_tls_common", "_tls_wrap", "assert", "assert/strict", "async_hooks", "buffer",
    "child_process", "cluster", "console", "constants", "crypto", "dgram", "diagnostics_channel", "dns",
    "dns/promises", "domain", "events", "fs", "fs/promises", "http", "http2", "https", "inspector",
    "inspector/promises", "module", "net", "os", "path", "path/posix", "path/win32", "perf_hooks",
    "process", "punycode", "querystring", "readline", "readline/promises", "repl", "stream",
    "stream/consumers", "stream/promises", "stream/web", "string_decoder", "sys", "timers",
    "timers/promises", "tls", "trace_events", "tty", "url", "util", "util/types", "v8", "vm", "wasi",
    "worker_threads", "zlib",
];

/// The node modules this runtime ships (runtime/src/modules), as node names them. A test in
/// runtime/tests/bundle.rs imports every name in [`NODE_BUILTINS`] and holds this list to what the
/// runtime actually answers.
pub const SHIPPED_NODE_BUILTINS: &[&str] = &[
    "assert", "assert/strict", "async_hooks", "buffer", "child_process", "console", "crypto",
    "diagnostics_channel", "dns", "dns/promises", "events", "fs", "fs/promises", "http", "http2", "https", "module",
    "net", "os", "path", "path/posix", "path/win32", "perf_hooks", "process", "querystring", "readline",
    "readline/promises", "stream", "stream/promises", "stream/web", "string_decoder", "timers",
    "timers/promises", "tls", "tty", "url", "util", "util/types", "worker_threads", "zlib",
];

/// Node modules that are prefix-only (`node:sqlite` is never bare `sqlite`) and shipped by this build.
pub const SHIPPED_PREFIX_ONLY_NODE_BUILTINS: &[&str] = &[
    #[cfg(feature = "sqlite")]
    "sqlite",
];

/// A node module the runtime does not ship, by the name it was asked for: `node:vm`, `vm`,
/// `node:inspector`, or `node:sqlite` when compiled without the `sqlite` feature. `None` for one
/// it ships, and for anything that is not a node module.
pub fn missing_node_builtin(specifier: &str) -> Option<&str> {
    match specifier.strip_prefix("node:") {
        Some(name) => {
            let shipped = SHIPPED_NODE_BUILTINS.contains(&name)
                || SHIPPED_PREFIX_ONLY_NODE_BUILTINS.contains(&name);
            (!shipped).then_some(name)
        }
        None if NODE_BUILTINS.contains(&specifier) => {
            (!SHIPPED_NODE_BUILTINS.contains(&specifier)).then_some(specifier)
        }
        None => None,
    }
}

/// The id of the module that stands in for a node module the runtime does not ship.
const MISSING_PREFIX: &str = "\0xmas-missing-builtin:";

/// Stands in for a node module this runtime does not ship.
///
/// Left an import, `node:vm` would be linked when the bundle starts, and in a single file every
/// import is at the top: a module the program only reaches through `import()` -- an optional module
/// some SDK loads on demand -- would stop the whole program before its first line, where running
/// the sources only fails if that path is taken. So the module is a CommonJS file inside the bundle
/// whose evaluation throws the error the runtime would have thrown, `ERR_UNKNOWN_BUILTIN_MODULE`:
/// rolldown evaluates it where the importing module is first evaluated (lazily, for a module behind
/// an `import()`, so that `import()` rejects), and a `try { require('node:vm') } catch {}` still
/// lands in its `catch`.
#[derive(Debug)]
struct MissingBuiltins;

impl rolldown::plugin::Plugin for MissingBuiltins {
    fn name(&self) -> std::borrow::Cow<'static, str> {
        "xmas:missing-builtins".into()
    }

    fn register_hook_usage(&self) -> rolldown::plugin::HookUsage {
        rolldown::plugin::HookUsage::ResolveId | rolldown::plugin::HookUsage::Load
    }

    async fn resolve_id(
        &self,
        _ctx: &rolldown::plugin::PluginContext,
        args: &rolldown::plugin::HookResolveIdArgs<'_>,
    ) -> rolldown::plugin::HookResolveIdReturn {
        Ok(missing_node_builtin(args.specifier)
            .map(|name| rolldown::plugin::HookResolveIdOutput::from_id(format!("{MISSING_PREFIX}{name}"))))
    }

    async fn load(
        &self,
        _ctx: rolldown::plugin::SharedLoadPluginContext,
        args: &rolldown::plugin::HookLoadArgs<'_>,
    ) -> rolldown::plugin::HookLoadReturn {
        let Some(name) = args.id.strip_prefix(MISSING_PREFIX) else { return Ok(None) };
        let message = serde_json::to_string(&format!(
            "'node:{name}' is not a module this runtime ships (see docs/modules.md)"
        ))
        .unwrap_or_default();
        // Rolldown keeps a CommonJS module's exports from the first evaluation on, even when that
        // evaluation threw, so a second `require` would get `{}`. The exports are a proxy that throws
        // the same error whatever is asked of it -- `__toESM` lists its keys, so an `import` of it
        // throws too. A symbol read is let through: that is a debugger or `util.inspect` looking.
        let code = format!(
            "const error = new Error({message});\n\
             error.code = 'ERR_UNKNOWN_BUILTIN_MODULE';\n\
             const fail = () => {{ throw error; }};\n\
             module.exports = new Proxy({{}}, {{\n\
             \tget: (_, key) => typeof key === 'symbol' ? undefined : fail(),\n\
             \thas: fail, ownKeys: fail, getOwnPropertyDescriptor: fail, getPrototypeOf: fail,\n\
             \tset: fail, defineProperty: fail, deleteProperty: fail,\n\
             }});\n\
             fail();\n"
        );
        Ok(Some(rolldown::plugin::HookLoadOutput { code: code.into(), ..Default::default() }))
    }
}

/// The names of a shipped node module a chunk imports become reads off its namespace.
///
/// An ESM chunk imports what it uses of `node:fs` by name, at its top: `import { globSync } from
/// "node:fs"`. A name the runtime's `node:fs` does not have is a link error, and the whole bundle
/// stops before its first line -- where the sources only failed if the module that asked for it was
/// ever loaded (in one file every import is at the top, those behind an `import()` too). So the
/// import is taken as a namespace and the names are read off it,
/// `import * as __xmas_builtin_0 from "node:fs"; const { globSync } = __xmas_builtin_0;`, and a
/// missing one is `undefined` where it is used, as it is in the sources' own lazy path.
#[derive(Debug)]
struct BuiltinNamespaces;

/// Whether an import of `source` is of a node module this runtime ships.
fn is_shipped_builtin(source: &str) -> bool {
    if let Some(name) = source.strip_prefix("node:") {
        SHIPPED_NODE_BUILTINS.contains(&name)
            || SHIPPED_PREFIX_ONLY_NODE_BUILTINS.contains(&name)
    } else {
        NODE_BUILTINS.contains(&source) && SHIPPED_NODE_BUILTINS.contains(&source)
    }
}

/// The edits [`BuiltinNamespaces`] makes to a chunk: each a span of an import declaration and what
/// replaces it, on one line, so no line below it moves.
pub fn builtin_namespace_edits(code: &str) -> Vec<(u32, u32, String)> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::{ImportDeclarationSpecifier, ModuleExportName, Statement};
    use oxc::parser::{ParseOptions, Parser};
    use oxc::span::SourceType;

    if !NODE_BUILTINS.iter().any(|name| code.contains(name))
        && !SHIPPED_PREFIX_ONLY_NODE_BUILTINS
            .iter()
            .any(|name| code.contains(name))
    {
        return Vec::new();
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, code, SourceType::mjs())
        .with_options(ParseOptions { parse_regular_expression: false, ..ParseOptions::default() })
        .parse();
    if parsed.panicked {
        return Vec::new();
    }
    let mut edits = Vec::new();
    for statement in &parsed.program.body {
        let Statement::ImportDeclaration(import) = statement else { continue };
        let Some(specifiers) = &import.specifiers else { continue };
        if !is_shipped_builtin(import.source.value.as_str())
            || import.with_clause.is_some()
            || specifiers.is_empty()
            || specifiers.iter().any(|s| matches!(s, ImportDeclarationSpecifier::ImportNamespaceSpecifier(_)))
        {
            continue;
        }
        let namespace = format!("__xmas_builtin_{}", edits.len());
        let mut bindings = Vec::new();
        let mut named = Vec::new();
        for specifier in specifiers {
            match specifier {
                ImportDeclarationSpecifier::ImportDefaultSpecifier(default) => {
                    bindings.push(format!("{} = {namespace}.default", default.local.name));
                }
                ImportDeclarationSpecifier::ImportSpecifier(named_import) => {
                    let imported = match &named_import.imported {
                        ModuleExportName::IdentifierName(name) => name.name.to_string(),
                        ModuleExportName::IdentifierReference(name) => name.name.to_string(),
                        ModuleExportName::StringLiteral(text) => serde_json::to_string(text.value.as_str()).unwrap_or_default(),
                    };
                    let local = named_import.local.name.as_str();
                    named.push(if imported == local { imported } else { format!("{imported}: {local}") });
                }
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(_) => unreachable!(),
            }
        }
        if !named.is_empty() {
            bindings.insert(0, format!("{{ {} }} = {namespace}", named.join(", ")));
        }
        let source = serde_json::to_string(import.source.value.as_str()).unwrap_or_default();
        edits.push((
            import.span.start,
            import.span.end,
            format!("import * as {namespace} from {source}; const {};", bindings.join(", ")),
        ));
    }
    edits
}

impl rolldown::plugin::Plugin for BuiltinNamespaces {
    fn name(&self) -> std::borrow::Cow<'static, str> {
        "xmas:builtin-namespaces".into()
    }

    fn register_hook_usage(&self) -> rolldown::plugin::HookUsage {
        rolldown::plugin::HookUsage::RenderChunk
    }

    async fn render_chunk(
        &self,
        _ctx: &rolldown::plugin::PluginContext,
        args: &rolldown::plugin::HookRenderChunkArgs<'_>,
    ) -> rolldown::plugin::HookRenderChunkReturn {
        if !matches!(args.options.format, OutputFormat::Esm) {
            return Ok(None);
        }
        let edits = builtin_namespace_edits(&args.code);
        if edits.is_empty() {
            return Ok(None);
        }
        let mut magic = string_wizard::MagicString::new(args.code.as_str());
        for (start, end, text) in edits {
            magic.update(start, end, text).map_err(anyhow_error)?;
        }
        let code = magic.to_string();
        // A map only when one is asked for: at boundary resolution, so every name below the imports
        // still maps where it did.
        let map = if args.options.sourcemap.is_some() {
            rolldown::plugin::HookTransformOutputMap::Sourcemap(Box::new(magic.source_map(
                string_wizard::SourceMapOptions {
                    hires: string_wizard::Hires::Boundary,
                    source: args.chunk.filename.as_str().into(),
                    include_content: false,
                },
            )))
        } else {
            rolldown::plugin::HookTransformOutputMap::Null
        };
        Ok(Some(rolldown::plugin::HookRenderChunkOutput { code, map }))
    }
}

fn anyhow_error(message: String) -> anyhow::Error {
    anyhow::Error::msg(message)
}

/// Schemes whose modules the runtime (or the program's host) provides: never bundled.
const BUILTIN_SCHEMES: &[&str] = &["node:", "xmas:", "bun:", "cloudflare:", "tachyon:"];

/// Whether `specifier` names a module the runtime provides.
pub fn is_builtin(specifier: &str) -> bool {
    BUILTIN_SCHEMES.iter().any(|scheme| specifier.starts_with(scheme)) || NODE_BUILTINS.contains(&specifier)
}

/// The package a bare specifier names: `foo` of `foo/sub/x`, `@scope/foo` of `@scope/foo/x`.
/// `None` for anything that is not a bare package name: relative and absolute paths, URLs,
/// `#imports`.
pub fn package_name(specifier: &str) -> Option<&str> {
    if specifier.is_empty()
        || specifier.starts_with('.')
        || specifier.starts_with('/')
        || specifier.starts_with('#')
        || specifier.starts_with('\\')
        || specifier.contains(':')
    {
        return None;
    }
    let mut parts = specifier.splitn(3, '/');
    let first = parts.next()?;
    if first.starts_with('@') {
        let second = parts.next().filter(|s| !s.is_empty())?;
        Some(&specifier[..first.len() + 1 + second.len()])
    } else {
        Some(first)
    }
}

/// Whether a `--external` / `--no-external` pattern matches `specifier`.
///
/// A pattern without `*` is a name: it matches itself and everything under it (`foo` matches
/// `foo/sub/x`, never `foobar`). A pattern with `*` is a glob over the whole specifier, where `*`
/// stands for any run of characters (`@eta/*`, `*.node`).
pub fn pattern_matches(pattern: &str, specifier: &str) -> bool {
    if !pattern.contains('*') {
        return specifier == pattern
            || specifier.strip_prefix(pattern).is_some_and(|rest| rest.starts_with('/'));
    }
    glob(pattern.as_bytes(), specifier.as_bytes())
}

fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skip| glob(rest, &text[skip..])),
        Some((c, rest)) => text.split_first().is_some_and(|(t, text)| t == c && glob(rest, text)),
    }
}

/// The packages `deps` mode keeps as imports, read once from the nearest package.json.
#[derive(Debug, Default, Clone)]
pub struct Manifest {
    /// `dependencies`, `peerDependencies` and `optionalDependencies`, with the version each asks
    /// for. A name also in `devDependencies` is here: it is installed beside the program either way.
    pub runtime: Vec<(String, String)>,
    /// The directory of the package.json.
    pub dir: PathBuf,
}

impl Manifest {
    /// The package.json nearest to `from` (a file or a directory), going up.
    pub fn nearest(from: &Path) -> Result<Option<Manifest>, String> {
        let start = if from.is_dir() { from.to_path_buf() } else { from.parent().unwrap_or(Path::new(".")).to_path_buf() };
        for dir in start.ancestors() {
            let file = dir.join("package.json");
            if !file.is_file() {
                continue;
            }
            let text = std::fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let json: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| format!("{} is not valid JSON: {e}", file.display()))?;
            let mut runtime = Vec::new();
            for field in ["dependencies", "peerDependencies", "optionalDependencies"] {
                if let Some(map) = json.get(field).and_then(|v| v.as_object()) {
                    for (name, version) in map {
                        if !runtime.iter().any(|(seen, _): &(String, String)| seen == name) {
                            runtime.push((name.clone(), version.as_str().unwrap_or("").to_owned()));
                        }
                    }
                }
            }
            return Ok(Some(Manifest { runtime, dir: dir.to_path_buf() }));
        }
        Ok(None)
    }

    /// Whether `name` is a workspace package: asked for with the `workspace:` protocol, or installed
    /// as a link to sources outside any node_modules (how npm, yarn and bun lay out a workspace
    /// member asked for as `*`).
    fn is_workspace(&self, name: &str, version: &str) -> bool {
        if version.starts_with("workspace:") {
            return true;
        }
        for dir in self.dir.ancestors() {
            let installed = dir.join("node_modules").join(name);
            if installed.exists() {
                let Ok(real) = crate::paths::canonicalize(&installed) else { return false };
                return !real.components().any(|c| c == Component::Normal("node_modules".as_ref()));
            }
        }
        false
    }
}

/// The directory `node_modules/<name>` is in, looked for from `from` upwards as node looks, with
/// its links followed. `None` when no node_modules above `from` has it.
pub fn installed_copy(from: &Path, name: &str) -> Option<PathBuf> {
    from.ancestors()
        .filter(|dir| dir.file_name().is_none_or(|last| last != "node_modules"))
        .map(|dir| dir.join("node_modules").join(name))
        .find(|candidate| candidate.is_dir())
        .map(|found| crate::paths::canonicalize(&found).unwrap_or(found))
}

/// The one rule for what stays an import.
#[derive(Debug)]
pub struct Externals {
    packages: Packages,
    external: Vec<String>,
    no_external: Vec<String>,
    /// For `deps`: the names kept as imports, workspace packages already taken out (or not, with
    /// `--external-workspace`), each with the copy the program itself has installed.
    kept: Vec<(String, Option<PathBuf>)>,
    /// The copy of a package a directory sees, by (directory, name): asked once per pair.
    seen: std::sync::Mutex<std::collections::HashMap<(PathBuf, String), Option<PathBuf>>>,
}

impl Externals {
    pub fn new(options: &Options, manifest: Option<&Manifest>) -> Externals {
        let kept = match (options.packages, manifest) {
            (Packages::Deps, Some(manifest)) => manifest
                .runtime
                .iter()
                .filter(|(name, version)| options.external_workspace || !manifest.is_workspace(name, version))
                .map(|(name, _)| (name.clone(), installed_copy(&manifest.dir, name)))
                .collect(),
            _ => Vec::new(),
        };
        Externals {
            packages: options.packages,
            external: options.external.clone(),
            no_external: options.no_external.clone(),
            kept,
            seen: Default::default(),
        }
    }

    /// Whether `specifier`, as written in `importer` (a path, when rolldown knows it), stays an
    /// import.
    pub fn is_external(&self, specifier: &str, importer: Option<&str>) -> bool {
        // A node module the runtime does not ship is a stand-in inside the bundle (`MissingBuiltins`).
        if missing_node_builtin(specifier).is_some() {
            return false;
        }
        // The runtime's own modules cannot be put inside anything.
        if is_builtin(specifier) {
            return true;
        }
        if self.no_external.iter().any(|p| pattern_matches(p, specifier)) {
            return false;
        }
        if self.external.iter().any(|p| pattern_matches(p, specifier)) {
            return true;
        }
        let Some(name) = package_name(specifier) else { return false };
        match self.packages {
            Packages::Bundle => false,
            Packages::External => true,
            Packages::Deps => {
                let Some((_, own)) = self.kept.iter().find(|(kept, _)| kept == name) else { return false };
                // The import stays only if it means the copy that will be installed beside the
                // program. A package put inside the bundle may have its own, other version of a
                // dependency the program also has (`node_modules/a/node_modules/b`, or a sibling
                // in bun's and pnpm's store): left an import, it would load the program's copy,
                // which may not have what it asks for. That one goes inside too.
                let (Some(own), Some(importer)) = (own, importer.map(Path::new)) else { return true };
                let Some(dir) = importer.parent().filter(|_| importer.is_absolute()) else { return true };
                let key = (dir.to_path_buf(), name.to_owned());
                let mut seen = self.seen.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let theirs = seen.entry(key).or_insert_with(|| installed_copy(dir, name));
                theirs.as_ref().is_none_or(|theirs| theirs == own)
            }
        }
    }
}

/// Bundle `options.entries` and write the result.
pub fn bundle(options: &Options) -> Result<Output, String> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start the bundler's threads: {e}"))?;
    rt.block_on(run(options))
}

fn absolute(path: &Path, cwd: &Path) -> PathBuf {
    if path.is_absolute() { path.to_path_buf() } else { cwd.join(path) }
}

/// What `--clean` may empty: not the working directory or anything above it, and not a directory
/// any entry lives in.
fn check_clean(dir: &Path, cwd: &Path, entries: &[PathBuf]) -> Result<(), String> {
    let dir = crate::paths::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let cwd = crate::paths::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    if cwd.starts_with(&dir) {
        return Err(format!(
            "--clean would empty {}, which holds the working directory; pick an --out-dir of its own",
            dir.display()
        ));
    }
    for entry in entries {
        if entry.starts_with(&dir) {
            return Err(format!(
                "--clean would empty {}, which holds the entry {}; pick an --out-dir of its own",
                dir.display(),
                entry.display()
            ));
        }
    }
    Ok(())
}

async fn run(options: &Options) -> Result<Output, String> {
    if options.entries.is_empty() {
        return Err("no entry: name the module to bundle, as in `xmas bundle src/main.ts`".into());
    }
    let cwd = std::env::current_dir().map_err(|e| format!("cannot read the working directory: {e}"))?;
    let cwd = crate::paths::canonicalize(&cwd).unwrap_or(cwd);

    let mut entries = Vec::new();
    for entry in &options.entries {
        let path = absolute(entry, &cwd);
        if !path.is_file() {
            return Err(format!("entry not found: {}", entry.display()));
        }
        entries.push(crate::paths::canonicalize(&path).unwrap_or(path));
    }

    let split = options.split.unwrap_or(entries.len() > 1);
    if !split && entries.len() > 1 {
        return Err(format!(
            "--no-split takes one entry, and {} were given: several entries share their common code \
             through chunks",
            entries.len()
        ));
    }
    if options.outfile.is_some() && entries.len() > 1 {
        return Err("--outfile takes one entry; with several, use --out-dir".into());
    }

    // Where the files go, and what the entry chunk is called.
    let (dir, entry_name) = match &options.outfile {
        Some(file) => {
            let file = absolute(file, &cwd);
            let name = file
                .file_name()
                .ok_or_else(|| format!("--outfile {} names no file", file.display()))?
                .to_string_lossy()
                .into_owned();
            (file.parent().unwrap_or(&cwd).to_path_buf(), Some(name))
        }
        None => (absolute(&options.out_dir, &cwd), None),
    };
    if options.clean {
        check_clean(&dir, &cwd, &entries)?;
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;

    // Entries are named after their files, as tsdown names them: src/main.ts is main.js. Two
    // entries with one stem are told apart by a number.
    let mut names: Vec<String> = Vec::new();
    let input: Vec<InputItem> = entries
        .iter()
        .map(|entry| {
            let stem = entry.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "main".into());
            let mut name = stem.clone();
            let mut n = 2;
            while names.contains(&name) {
                name = format!("{stem}{n}");
                n += 1;
            }
            names.push(name.clone());
            InputItem { name: Some(name), import: entry.to_string_lossy().into_owned() }
        })
        .collect();

    let manifest = if options.packages == Packages::Deps {
        Some(Manifest::nearest(&entries[0])?.ok_or_else(|| {
            format!("--packages deps reads the nearest package.json, and there is none above {}", entries[0].display())
        })?)
    } else {
        None
    };
    let externals = Arc::new(Externals::new(options, manifest.as_ref()));

    // A CommonJS bundle is `.cjs`, so it is read as one inside a `"type": "module"` package too.
    let ext = if options.format == Format::Cjs { "cjs" } else { "js" };
    let entry_filenames = match &entry_name {
        // A literal file name; `[` would start a placeholder.
        Some(name) => name.replace(['[', ']'], "_"),
        None => format!("[name].{ext}"),
    };
    let state = Arc::new(crate::bundle_assets::State::new(
        crate::bundle_assets::layout_root(&entries),
        cwd.clone(),
        options.format,
        &entries,
    ));
    let build = |input: Vec<InputItem>, entry_filenames: String, split: bool, clean: bool| {
        let externals = externals.clone();
        let external = IsExternal::Fn(Some(Arc::new(move |specifier: &str, importer: Option<&str>, is_resolved: bool| {
            // A resolved id is a path: what it was written as has already been asked about.
            let answer = !is_resolved && externals.is_external(specifier, importer);
            Box::pin(std::future::ready(Ok(answer)))
        })));
        let rolldown_options = BundlerOptions {
            input: Some(input),
            cwd: Some(cwd.clone()),
            external: Some(external),
            dir: Some(dir.to_string_lossy().into_owned()),
            format: Some(match options.format {
                Format::Esm => OutputFormat::Esm,
                Format::Cjs => OutputFormat::Cjs,
            }),
            // The runtime resolves with node's conditions; the bundle has to pick the same branch of an
            // `exports` or `imports` map (chalk's '#supports-color' has a node and a browser one).
            platform: Some(Platform::Node),
            resolve: Some(ResolveOptions {
                // What runtime/src/resolve.rs reads: `node`, then `import` or `require`, then `default`.
                // Left unset, rolldown would add `module`, which the runtime never picks.
                condition_names: Some(Vec::new()),
                // An import prefers a package's `module` to its `main`, as resolve.rs does.
                main_fields: Some(vec!["module".into(), "main".into()]),
                ..Default::default()
            }),
            entry_filenames: Some(entry_filenames.into()),
            chunk_filenames: Some(format!("[name]-[hash].{ext}").into()),
            code_splitting: Some(CodeSplittingMode::Bool(split)),
            // Off, dead code still goes (that is the tree shaking), but names and lines stay, so a
            // stack trace from the bundle still reads.
            minify: Some(if options.minify { RawMinifyOptions::Bool(true) } else { RawMinifyOptions::DeadCodeEliminationOnly }),
            sourcemap: options.sourcemap.map(|kind| match kind {
                Sourcemap::Linked => SourceMapType::File,
                Sourcemap::Inline => SourceMapType::Inline,
                Sourcemap::Hidden => SourceMapType::Hidden,
            }),
            define: (!options.define.is_empty()).then(|| options.define.iter().cloned().collect()),
            tsconfig: Some(match &options.tsconfig {
                Some(path) => TsConfig::Manual(absolute(path, &cwd)),
                None => TsConfig::Auto(true),
            }),
            clean_dir: Some(clean),
            ..Default::default()
        };
        let plugins = vec![
            rolldown::plugin::Pluginable::new_shared(MissingBuiltins),
            rolldown::plugin::Pluginable::new_shared(crate::bundle_assets::ModulePaths(state.clone())),
            rolldown::plugin::Pluginable::new_shared(BuiltinNamespaces),
        ];
        let cwd = cwd.clone();
        async move {
            let mut bundler =
                Bundler::with_plugins(rolldown_options, plugins).map_err(|errors| render(errors.into_vec(), &cwd))?;
            let output = bundler.write().await.map_err(|errors| render(errors.into_vec(), &cwd))?;
            bundler.close().await.ok();
            Ok::<_, String>(output)
        }
    };
    let workers_now = || state.workers.lock().unwrap_or_else(|p| p.into_inner()).clone();
    let mark_entries = |workers: &std::collections::BTreeMap<PathBuf, String>| {
        state.entries.lock().unwrap_or_else(|p| p.into_inner()).extend(workers.keys().cloned());
    };

    // A worker a `new URL` names is bundled too. With chunks, it is one more entry of the same build,
    // so it shares the program's chunks: a build that finds a new one is done again with it. In one
    // file (or with --outfile) each worker is a bundle of its own, in one file too.
    let mut outputs = Vec::new();
    if split && entry_name.is_none() {
        let mut first = true;
        loop {
            let workers = workers_now();
            mark_entries(&workers);
            let mut all: Vec<InputItem> = input.clone();
            all.extend(workers.iter().map(|(path, name)| InputItem {
                name: Some(name.clone()),
                import: path.to_string_lossy().into_owned(),
            }));
            let output = build(all, entry_filenames.clone(), true, options.clean && first).await?;
            first = false;
            if workers_now().len() == workers.len() {
                outputs.push(output);
                break;
            }
            // Found another: what this build wrote is written again, with it.
            for asset in &output.assets {
                let _ = std::fs::remove_file(dir.join(asset.filename()));
            }
        }
    } else {
        outputs.push(build(input, entry_filenames.clone(), split, options.clean).await?);
        let mut built = std::collections::BTreeSet::new();
        loop {
            let workers = workers_now();
            let pending: Vec<_> = workers.iter().filter(|(path, _)| !built.contains(*path)).collect();
            if pending.is_empty() {
                break;
            }
            mark_entries(&workers);
            for (path, name) in pending {
                built.insert(path.clone());
                let input = vec![InputItem { name: Some(name.clone()), import: path.to_string_lossy().into_owned() }];
                outputs.push(build(input, format!("{name}.{ext}"), split, false).await?);
            }
        }
    }

    let mut warnings: Vec<String> = outputs
        .iter()
        .flat_map(|output| output.warnings.iter())
        .map(|warning| warning.to_diagnostic_with(&diagnostic_options(&cwd)).convert_to_string(false))
        .collect();

    let mut files = Vec::new();
    let mut entry_files = vec![PathBuf::new(); entries.len()];
    let mut modules: Vec<PathBuf> = Vec::new();
    for asset in outputs.iter().flat_map(|output| output.assets.iter()) {
        let path = dir.join(asset.filename());
        if let rolldown_common::Output::Chunk(chunk) = asset {
            for id in &chunk.module_ids {
                let id = Path::new(id.as_str());
                // Rolldown's own runtime and the stand-ins have ids that are not files.
                if id.is_absolute() && !modules.iter().any(|seen| seen == id) {
                    modules.push(id.to_path_buf());
                }
            }
        }
        if let rolldown_common::Output::Chunk(chunk) = asset
            && chunk.is_entry
            && let Some(index) = chunk
                .facade_module_id
                .as_ref()
                .and_then(|id| entries.iter().position(|entry| Path::new(id.as_str()) == entry))
        {
            entry_files[index] = path.clone();
        }
        if !files.contains(&path) {
            files.push(path);
        }
    }
    // A chunk is matched to its entry by module id; should that ever fail, the names still say.
    for (index, file) in entry_files.iter_mut().enumerate() {
        if file.as_os_str().is_empty() {
            *file = match &entry_name {
                Some(name) => dir.join(name),
                None => dir.join(format!("{}.{ext}", names[index])),
            };
        }
    }
    warnings.extend(state.warnings.lock().unwrap_or_else(|p| p.into_inner()).iter().cloned());
    let extra = crate::bundle_assets::expand_globs(&options.assets, &cwd)?;
    let assets = crate::bundle_assets::copy_assets(&state, &dir, &extra)?;
    let mut warnings: Vec<String> = warnings;
    for module in &modules {
        if let Ok(source) = std::fs::read_to_string(module) {
            let shown = module.strip_prefix(&cwd).unwrap_or(module);
            warnings.extend(portability(&shown.to_string_lossy(), module, &source));
        }
    }
    Ok(Output { entries: entry_files, files, assets, warnings })
}

/// Every module name `source` asks for by a literal: `import` and `export .. from`, `import("x")`,
/// and `require("x")` (or rolldown's `__require("x")`). What a bundle still imports, for `xmas
/// compile` to know which packages to carry beside it.
pub fn imported_specifiers(path: &Path, source: &str) -> Vec<String> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::{CallExpression, Expression, ImportExpression};
    use oxc::ast_visit::{Visit, walk};
    use oxc::parser::{ParseOptions, Parser};
    use oxc::span::SourceType;

    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::unambiguous());
    let allocator = Allocator::default();
    let parse = |source_type: SourceType, allow_return: bool| {
        Parser::new(&allocator, source, source_type)
            .with_options(ParseOptions { allow_return_outside_function: allow_return, ..ParseOptions::default() })
            .parse()
    };
    let mut parsed = parse(source_type, !source_type.is_module());
    if parsed.panicked || !parsed.errors.is_empty() {
        parsed = parse(source_type.with_module(true), false);
    }
    if parsed.panicked {
        return Vec::new();
    }
    let mut out: Vec<String> = parsed
        .module_record
        .requested_modules
        .keys()
        .map(|name| name.to_string())
        .collect();

    fn literal(expression: &Expression) -> Option<String> {
        match expression.get_inner_expression() {
            Expression::StringLiteral(s) => Some(s.value.to_string()),
            Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
                t.quasis.first().map(|q| q.value.raw.to_string())
            }
            _ => None,
        }
    }
    struct Found(Vec<String>);
    impl<'a> Visit<'a> for Found {
        fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
            if (call.callee.is_specific_id("require") || call.callee.is_specific_id("__require"))
                && let Some(name) = call.arguments.first().and_then(|a| a.as_expression()).and_then(literal)
            {
                self.0.push(name);
            }
            walk::walk_call_expression(self, call);
        }
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if let Some(name) = literal(&it.source) {
                self.0.push(name);
            }
            walk::walk_import_expression(self, it);
        }
    }
    let mut found = Found(Vec::new());
    found.visit_program(&parsed.program);
    out.extend(found.0);
    out.sort();
    out.dedup();
    out
}

/// What in a module the bundle carries cannot be known until it runs, and so may not survive being
/// moved into the bundle: a `require` or `import()` of a computed name (in an ESM bundle a `require`
/// is resolved by static scan, so a computed one finds nothing). Each one is a line with its file,
/// line and column. (What a module reads beside itself is crate::bundle_assets's.)
pub fn portability(shown: &str, path: &Path, source: &str) -> Vec<String> {
    use oxc::allocator::Allocator;
    use oxc::ast::ast::{Argument, CallExpression, Expression, ImportExpression};
    use oxc::ast_visit::{Visit, walk};
    use oxc::parser::{ParseOptions, Parser};
    use oxc::span::SourceType;

    if !["require", "import"].iter().any(|word| source.contains(word)) {
        return Vec::new();
    }
    let source_type = SourceType::from_path(path).unwrap_or_else(|_| SourceType::unambiguous());
    let allocator = Allocator::default();
    let parse = |source_type: SourceType, allow_return: bool| {
        Parser::new(&allocator, source, source_type)
            .with_options(ParseOptions { allow_return_outside_function: allow_return, ..ParseOptions::default() })
            .parse()
    };
    let mut parsed = parse(source_type, !source_type.is_module());
    if parsed.panicked || !parsed.errors.is_empty() {
        parsed = parse(source_type.with_module(true), false);
    }
    if parsed.panicked {
        return Vec::new();
    }

    struct Found<'s> {
        source: &'s str,
        shown: &'s str,
        out: Vec<String>,
    }
    impl Found<'_> {
        fn at(&mut self, offset: u32, what: &str) {
            let before = &self.source[..(offset as usize).min(self.source.len())];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) + 1;
            self.out.push(format!("warning: {}:{line}:{column}: {what}", self.shown));
        }
    }
    fn is_literal(expression: &Expression) -> bool {
        match expression.get_inner_expression() {
            Expression::StringLiteral(_) => true,
            Expression::TemplateLiteral(template) => template.expressions.is_empty(),
            _ => false,
        }
    }
    impl<'a> Visit<'a> for Found<'_> {
        fn visit_call_expression(&mut self, call: &CallExpression<'a>) {
            if call.callee.is_specific_id("require")
                && let Some(first) = call.arguments.first()
                && first.as_expression().is_some_and(|e| !is_literal(e))
                && !matches!(first, Argument::SpreadElement(_))
            {
                self.at(
                    call.span.start,
                    "require() of a computed name is left to run time, where a require in an ESM bundle \
                     only finds the names it was written with; give it a literal, or keep the package \
                     it loads external",
                );
            }
            walk::walk_call_expression(self, call);
        }
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if !is_literal(&it.source) {
                self.at(
                    it.span.start,
                    "import() of a computed name is left to run time, and a relative name is then \
                     resolved from the bundle's directory, not from this file's",
                );
            }
            walk::walk_import_expression(self, it);
        }
    }
    let mut found = Found { source, shown, out: Vec::new() };
    found.visit_program(&parsed.program);
    found.out
}

fn diagnostic_options(cwd: &Path) -> rolldown_error::DiagnosticOptions {
    rolldown_error::DiagnosticOptions { cwd: cwd.to_path_buf() }
}

/// Rolldown's errors as a person reads them: each with its message and, where it has one, the
/// file, line and the source around it. Never the Debug form.
fn render(errors: Vec<rolldown_error::BuildDiagnostic>, cwd: &Path) -> String {
    let options = diagnostic_options(cwd);
    let rendered: Vec<String> =
        errors.iter().map(|error| error.to_diagnostic_with(&options).convert_to_string(false)).collect();
    rendered.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_names() {
        assert_eq!(package_name("foo"), Some("foo"));
        assert_eq!(package_name("foo/sub/x"), Some("foo"));
        assert_eq!(package_name("@s/foo"), Some("@s/foo"));
        assert_eq!(package_name("@s/foo/x.js"), Some("@s/foo"));
        assert_eq!(package_name("@s"), None);
        assert_eq!(package_name("./x"), None);
        assert_eq!(package_name("/x"), None);
        assert_eq!(package_name("#x"), None);
        assert_eq!(package_name("node:fs"), None);
    }

    #[test]
    fn patterns() {
        assert!(pattern_matches("foo", "foo"));
        assert!(pattern_matches("foo", "foo/sub/x"));
        assert!(!pattern_matches("foo", "foobar"));
        assert!(pattern_matches("@eta/*", "@eta/core"));
        assert!(pattern_matches("@eta/*", "@eta/core/x"));
        assert!(!pattern_matches("@eta/*", "@other/core"));
        assert!(pattern_matches("*.node", "./addon.node"));
    }

    #[test]
    fn builtins() {
        for name in ["fs", "fs/promises", "node:fs", "node:anything", "xmas:ffi", "bun:sqlite", "path/posix", "node:sqlite"] {
            assert!(is_builtin(name), "{name}");
        }
        for name in ["fsx", "fs/other", "lodash", "./fs", "sqlite"] {
            assert!(!is_builtin(name), "{name}");
        }
    }

    #[test]
    fn sqlite_prefix_only_matches_feature() {
        assert_eq!(missing_node_builtin("sqlite"), None);
        assert!(!is_shipped_builtin("sqlite"));
        #[cfg(feature = "sqlite")]
        {
            assert_eq!(missing_node_builtin("node:sqlite"), None);
            assert!(is_shipped_builtin("node:sqlite"));
            let edits = builtin_namespace_edits(r#"import { DatabaseSync } from "node:sqlite";"#);
            assert_eq!(edits.len(), 1);
        }
        #[cfg(not(feature = "sqlite"))]
        {
            assert_eq!(missing_node_builtin("node:sqlite"), Some("sqlite"));
            assert!(!is_shipped_builtin("node:sqlite"));
        }
    }
}
