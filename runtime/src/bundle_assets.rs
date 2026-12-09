//! What a module finds beside itself, carried into the bundle.
//!
//! A module that reads a file next to it -- `new URL('./x', import.meta.url)`, `join(__dirname,
//! 'x')` -- finds it next to *itself*. Once bundled, its code runs from a chunk somewhere else, so
//! this plugin does three things to every module, in its `transform` hook:
//!
//! 1. **Where it was.** `__dirname`, `__filename` and `import.meta.dirname|filename|url` become
//!    the module's place in the output's **asset tree**: `<out>/_assets/<its path in the source
//!    tree>`, the source tree starting at the project's root ([`layout_root`]). `node_modules/pkg/
//!    lib/x.js` asks for `__dirname` and gets `<out>/_assets/node_modules/pkg/lib`. The new values
//!    are made at run time, from where the chunk is (`__xmas_asset_path` and `__xmas_asset_url`,
//!    defined at the end of the chunks that use them), so the output can move, and in a compiled
//!    executable the tree is the embedded file system.
//! 2. **What it reads.** Each file or directory named by a literal through those values --
//!    `new URL('lit', import.meta.url)`, `path.join|resolve(<dir>, 'lit', ...)`, `<dir> + '/lit'`,
//!    `` `${<dir>}/lit` ``, `require.resolve('lit')` -- is copied into the asset tree at its own
//!    place, so it is where the rewritten value says. `<dir>` is `__dirname`, `import.meta.dirname`,
//!    `dirname(__filename)`, `dirname(fileURLToPath(import.meta.url))` or a variable set to one of
//!    those. Anything else that uses them is reported, with its place in the source.
//! 3. **What it starts.** A `new URL('lit', import.meta.url)` that names a JavaScript or TypeScript
//!    module is a worker (or a script to run): that module is bundled too, as an entry of its own
//!    with the same flags, and the literal becomes the URL of its output file.
//!
//! One exception: an entry module's `import.meta.url`, `import.meta.filename` and `__filename` are
//! left as they are -- they name the entry's output file, which is what `process.argv[1]` names, so
//! an "am I the main module" check or a program that starts itself again still works -- except as
//! the base of a `new URL('lit', import.meta.url)`. Its directory (`import.meta.dirname`,
//! `__dirname`, `dirname(fileURLToPath(import.meta.url))`) is moved like any other module's.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use oxc::allocator::Allocator;
use oxc::ast::ast::{
    Argument, BinaryExpression, BinaryOperator, CallExpression, Expression, IdentifierReference,
    NewExpression, ObjectProperty, TemplateLiteral, UnaryOperator, VariableDeclarator,
};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::{ParseOptions, Parser};
use oxc::span::{GetSpan, SourceType, Span};

use crate::bundle::Format;

/// The asset tree's directory in the output.
pub const ASSETS: &str = "_assets";

/// What the modules of one `xmas bundle` asked to have beside them.
#[derive(Debug)]
pub struct State {
    /// The source tree's root: a module's place in the asset tree is its path from here.
    pub root: PathBuf,
    /// For the warnings.
    pub cwd: PathBuf,
    pub format: Format,
    /// The modules that are entries (their own `import.meta.url` is left alone).
    pub entries: Mutex<HashSet<PathBuf>>,
    /// The modules to bundle as entries of their own, with the name their output is given (no
    /// extension).
    pub workers: Mutex<BTreeMap<PathBuf, String>>,
    /// Files and directories to copy into the asset tree.
    pub assets: Mutex<BTreeMap<PathBuf, ()>>,
    pub warnings: Mutex<Vec<String>>,
}

impl State {
    pub fn new(root: PathBuf, cwd: PathBuf, format: Format, entries: &[PathBuf]) -> State {
        State {
            root,
            cwd,
            format,
            entries: Mutex::new(entries.iter().cloned().collect()),
            workers: Mutex::default(),
            assets: Mutex::default(),
            warnings: Mutex::default(),
        }
    }

    /// The output file extension of a chunk.
    pub fn ext(&self) -> &'static str {
        if self.format == Format::Cjs {
            "cjs"
        } else {
            "js"
        }
    }

    /// `path`'s place in the asset tree, `/`-separated: its path from the root, with each `..` of a
    /// path outside it spelled `_up`.
    pub fn rel(&self, path: &Path) -> String {
        relative(&self.root, path)
    }

    /// The name a worker's output gets: its file's stem and a hash of where it is.
    fn worker_name(&self, source: &Path) -> String {
        let mut workers = self.workers.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(name) = workers.get(source) {
            return name.clone();
        }
        let stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "worker".into());
        let stem: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let hash = crate::pack::sha256_hex(self.rel(source).as_bytes());
        let name = format!("{stem}-{}", &hash[..8]);
        workers.insert(source.to_path_buf(), name.clone());
        name
    }

    fn asset(&self, path: &Path) {
        self.assets
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .insert(path.to_path_buf(), ());
    }

    fn warn(&self, message: String) {
        let mut warnings = self.warnings.lock().unwrap_or_else(|p| p.into_inner());
        if !warnings.contains(&message) {
            warnings.push(message);
        }
    }
}

/// `path` from `root`, `/`-separated; the `..` of a path outside `root` are `_up`.
pub fn relative(root: &Path, path: &Path) -> String {
    let root: Vec<Component> = root.components().collect();
    let path_parts: Vec<Component> = path.components().collect();
    let common = root
        .iter()
        .zip(&path_parts)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..root.len() {
        parts.push("_up".into());
    }
    for part in &path_parts[common..] {
        match part {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::Prefix(prefix) => {
                parts.push(prefix.as_os_str().to_string_lossy().replace(':', ""))
            }
            _ => {}
        }
    }
    parts.join("/")
}

/// The source tree's root, for `entries`: the nearest directory above the first entry with a
/// lockfile or a `workspaces` package.json (the project, a monorepo's root), else the nearest one
/// with a package.json, else the entry's own directory; widened to hold every entry.
pub fn layout_root(entries: &[PathBuf]) -> PathBuf {
    let first = entries[0].parent().unwrap_or(Path::new("/")).to_path_buf();
    const LOCKS: &[&str] = &[
        "bun.lock",
        "bun.lockb",
        "package-lock.json",
        "yarn.lock",
        "pnpm-lock.yaml",
        "pnpm-workspace.yaml",
    ];
    let is_workspace = |dir: &Path| {
        std::fs::read_to_string(dir.join("package.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|json| json.get("workspaces").is_some())
    };
    let mut root = first
        .ancestors()
        .find(|dir| LOCKS.iter().any(|lock| dir.join(lock).is_file()) || is_workspace(dir))
        .or_else(|| {
            first
                .ancestors()
                .find(|dir| dir.join("package.json").is_file())
        })
        .unwrap_or(&first)
        .to_path_buf();
    for entry in entries {
        while !entry.starts_with(&root) {
            match root.parent() {
                Some(parent) => root = parent.to_path_buf(),
                None => break,
            }
        }
    }
    root
}

/// The extensions of a module a `new URL` makes a worker of.
const MODULE_EXTENSIONS: &[&str] = &["js", "mjs", "cjs", "ts", "mts", "cts", "tsx", "jsx"];

fn is_module_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| MODULE_EXTENSIONS.contains(&e))
}

/// A literal: a string, or a template with nothing in it.
fn literal(expression: &Expression) -> Option<(String, Span)> {
    match expression.get_inner_expression() {
        Expression::StringLiteral(s) => Some((s.value.to_string(), s.span)),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
            .quasis
            .first()
            .and_then(|q| q.value.cooked.as_ref())
            .map(|c| (c.to_string(), t.span)),
        _ => None,
    }
}

fn is_import_meta(expression: &Expression, property: &str) -> bool {
    matches!(expression.get_inner_expression(), Expression::StaticMemberExpression(member)
        if member.property.name == property
            && matches!(&member.object, Expression::MetaProperty(meta) if meta.meta.name == "import"))
}

/// The name a call is to: `f` of `f(..)` and of `a.b.f(..)`.
fn callee_name<'a>(call: &'a CallExpression) -> Option<&'a str> {
    match call.callee.get_inner_expression() {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(member) => Some(member.property.name.as_str()),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Dir,
    File,
}

/// The names a module gives its own directory and file (`const __dirname = dirname(..)`), and the
/// names it binds `__dirname` / `__filename` to itself (which are then not the free ones).
#[derive(Default)]
struct Names {
    aliases: HashMap<String, Kind>,
    declared: HashSet<String>,
}

impl Names {
    /// What `expression` is: this module's directory, its file, or neither.
    fn kind(&self, expression: &Expression) -> Option<Kind> {
        let expression = expression.get_inner_expression();
        if is_import_meta(expression, "dirname") {
            return Some(Kind::Dir);
        }
        if is_import_meta(expression, "filename") {
            return Some(Kind::File);
        }
        match expression {
            Expression::Identifier(id) => match id.name.as_str() {
                name if self.aliases.contains_key(name) => self.aliases.get(name).copied(),
                "__dirname" if !self.declared.contains("__dirname") => Some(Kind::Dir),
                "__filename" if !self.declared.contains("__filename") => Some(Kind::File),
                _ => None,
            },
            Expression::CallExpression(call) if call.arguments.len() == 1 => {
                let argument = call.arguments[0].as_expression()?;
                match callee_name(call)? {
                    "fileURLToPath" if is_import_meta(argument, "url") => Some(Kind::File),
                    "dirname" if self.kind(argument) == Some(Kind::File) => Some(Kind::Dir),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// The first pass: names bound to `__dirname`/`__filename`, and variables set to the module's own
/// directory or file.
struct Collect<'n> {
    names: &'n mut Names,
}

impl<'a> Visit<'a> for Collect<'_> {
    fn visit_binding_identifier(&mut self, it: &oxc::ast::ast::BindingIdentifier<'a>) {
        if it.name == "__dirname" || it.name == "__filename" {
            self.names.declared.insert(it.name.to_string());
        }
    }
    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        if let Some(id) = it.id.get_binding_identifier()
            && let Some(init) = &it.init
            && let Some(kind) = self.names.kind(init)
        {
            self.names.aliases.insert(id.name.to_string(), kind);
        }
        walk::walk_variable_declarator(self, it);
    }
    fn visit_simple_assignment_target(&mut self, it: &oxc::ast::ast::SimpleAssignmentTarget<'a>) {
        // `__dirname = ..` makes it a name of the module's own.
        if let oxc::ast::ast::SimpleAssignmentTarget::AssignmentTargetIdentifier(id) = it
            && (id.name == "__dirname" || id.name == "__filename")
        {
            self.names.declared.insert(id.name.to_string());
        }
        walk::walk_simple_assignment_target(self, it);
    }
}

/// The second pass: the edits, the assets, the workers, the warnings.
struct Rewrite<'s> {
    state: &'s State,
    names: Names,
    source: &'s str,
    shown: String,
    module: &'s Path,
    dir: &'s Path,
    is_entry: bool,
    edits: Vec<(u32, u32, String)>,
    /// Uses of the module's directory, file or URL that are part of something followed (by start).
    followed: HashSet<u32>,
    /// Spans not to rewrite (by start).
    keep: HashSet<u32>,
    /// Inside the value of an alias (`const here = dirname(..)`): followed through the alias.
    in_alias: u32,
    /// Inside a `typeof`, a comparison or a string test: a value looked at, not a file read.
    looked_at: u32,
    /// The `import.meta.url` of each `new URL('lit', import.meta.url)` (by start): moved in an entry
    /// too.
    url_bases: HashSet<u32>,
}

impl Rewrite<'_> {
    fn at(&self, offset: u32) -> String {
        let before = &self.source[..(offset as usize).min(self.source.len())];
        let line = before.matches('\n').count() + 1;
        let column = before
            .rsplit('\n')
            .next()
            .map(|l| l.chars().count())
            .unwrap_or(0)
            + 1;
        format!("{}:{line}:{column}", self.shown)
    }

    /// In an entry, its URL and file name name its output file, as `process.argv[1]` does: left as
    /// they are, but for the base of a `new URL('lit', import.meta.url)`.
    fn identity(&self, kind: Option<Kind>, start: u32) -> bool {
        self.is_entry && kind != Some(Kind::Dir) && !self.url_bases.contains(&start)
    }

    fn warn(&self, offset: u32, what: &str) {
        self.state
            .warn(format!("warning: {}: {what}", self.at(offset)));
    }

    fn rel_dir(&self) -> String {
        self.state.rel(self.dir)
    }

    fn rel_file(&self) -> String {
        self.state.rel(self.module)
    }

    fn quote(text: &str) -> String {
        serde_json::to_string(text).unwrap_or_default()
    }

    /// What replaces a use of the module's directory (`url == false`) or file.
    fn path_value(&self, kind: Kind) -> String {
        let rel = if kind == Kind::Dir {
            self.rel_dir()
        } else {
            self.rel_file()
        };
        format!("__xmas_asset_path({})", Self::quote(&rel))
    }

    fn url_value(&self) -> String {
        format!("__xmas_asset_url({})", Self::quote(&self.rel_file()))
    }

    /// A file or directory a literal names from the module's directory, collected; `optional` for
    /// one branch of a choice, which may well not exist.
    fn collect(&mut self, target: PathBuf, offset: u32, optional: bool) -> bool {
        let target = normalize(&target);
        if !target.exists() {
            if !optional {
                self.warn(
                    offset,
                    &format!(
                        "{} does not exist where the bundle is made; nothing is copied for it",
                        shown(&self.state.cwd, &target)
                    ),
                );
            }
            return false;
        }
        if target.is_dir() && self.module.starts_with(&target) {
            self.warn(
                offset,
                &format!(
                    "{} holds this module itself, so it is not copied whole; give the files read from it with --asset",
                    shown(&self.state.cwd, &target)
                ),
            );
            return true;
        }
        self.state.asset(&target);
        true
    }

    /// `new URL(<literal>, import.meta.url)`: a module is a worker, anything else an asset.
    fn url_literal(&mut self, text: &str, span: Span, optional: bool) {
        if has_scheme(text)
            || text.starts_with('/')
            || text.starts_with('#')
            || text.starts_with('?')
        {
            return;
        }
        let clean = text.split(['?', '#']).next().unwrap_or(text);
        let mut target = normalize(&self.dir.join(clean));
        if !target.exists()
            && target.extension().is_none()
            && !clean.ends_with('/')
            && let Some(found) = MODULE_EXTENSIONS
                .iter()
                .map(|e| target.with_extension(e))
                .find(|p| p.is_file())
        {
            target = found;
        }
        if target.is_file() && is_module_file(&target) {
            let target = crate::paths::canonicalize(&target).unwrap_or(target);
            let name = self.state.worker_name(&target);
            let file = format!("{name}.{}", self.state.ext());
            self.edits.push((
                span.start,
                span.end,
                format!("__xmas_chunk_url({})", Self::quote(&file)),
            ));
            return;
        }
        self.collect(target, span.start, optional);
    }

    /// The directory a `join(<dir>, 'a', 'b')`-shaped call names, if every part is known.
    fn joined(&self, arguments: &[Argument]) -> Option<PathBuf> {
        let (first, rest) = arguments.split_first()?;
        let first = first.as_expression()?;
        let mut path = match self.names.kind(first)? {
            Kind::Dir => self.dir.to_path_buf(),
            Kind::File => return None,
        };
        for argument in rest {
            let (text, _) = literal(argument.as_expression()?)?;
            path.push(text);
        }
        Some(path)
    }

    /// Mark every use of the module's directory, file or URL inside `span` as followed.
    fn follow(&mut self, expression: &Expression) {
        struct Mark<'r, 's>(&'r mut Rewrite<'s>);
        impl<'a> Visit<'a> for Mark<'_, '_> {
            fn visit_expression(&mut self, it: &Expression<'a>) {
                if self.0.names.kind(it).is_some() || is_import_meta(it, "url") {
                    self.0.followed.insert(it.span().start);
                }
                walk::walk_expression(self, it);
            }
            fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
                self.0.followed.insert(it.span.start);
            }
        }
        Mark(self).visit_expression(expression);
    }
}

/// A place in the asset tree, as a warning shows it.
fn in_tree(rel: &str) -> String {
    if rel.is_empty() {
        ASSETS.to_owned()
    } else {
        format!("{ASSETS}/{rel}")
    }
}

fn has_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// `path` with `.` and `..` taken out, without touching the disk.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

fn shown(cwd: &Path, path: &Path) -> String {
    match path.strip_prefix(cwd) {
        Ok(rel) if rel.as_os_str().is_empty() => ".".into(),
        Ok(rel) => rel.to_string_lossy().into_owned(),
        Err(_) => path.to_string_lossy().into_owned(),
    }
}

impl<'a> Visit<'a> for Rewrite<'_> {
    fn visit_new_expression(&mut self, it: &NewExpression<'a>) {
        if it.callee.is_specific_id("URL")
            && it.arguments.len() == 2
            && it.arguments[1]
                .as_expression()
                .is_some_and(|e| is_import_meta(e, "url"))
        {
            let base = it.arguments[1].as_expression().expect("checked");
            self.followed.insert(base.span().start);
            self.url_bases.insert(base.span().start);
            match it.arguments[0].as_expression().map(|e| e.get_inner_expression()) {
                Some(Expression::ConditionalExpression(choice)) => {
                    // `cond ? './worker.ts' : './worker.js'`: each branch on its own, either may be
                    // missing.
                    for branch in [&choice.consequent, &choice.alternate] {
                        if let Some((text, span)) = literal(branch) {
                            self.url_literal(&text, span, true);
                        }
                    }
                }
                Some(expression) => match literal(expression) {
                    Some((text, span)) => self.url_literal(&text, span, false),
                    None => self.warn(
                        it.span.start,
                        "new URL(<computed>, import.meta.url): the file it names is not known until the program \
                         runs, and is looked for in the asset tree; carry it with --asset",
                    ),
                },
                None => {}
            }
        }
        walk::walk_new_expression(self, it);
    }

    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        let name = callee_name(it);
        // dirname(<this module's file>) is this module's directory: replaced whole, so an entry's file
        // name (left naming its output) does not drag its directory along.
        if name == Some("dirname")
            && it.arguments.len() == 1
            && it.arguments[0]
                .as_expression()
                .is_some_and(|a| self.names.kind(a) == Some(Kind::File))
        {
            if self.in_alias == 0 && !self.followed.contains(&it.span.start) && self.looked_at == 0
            {
                self.warn(
                    it.span.start,
                    &format!(
                        "this module's directory is used in a way `xmas bundle` cannot follow; in the bundle it is \
                         {}, where only files named by a literal are copied; carry what it reads with --asset",
                        in_tree(&self.rel_dir())
                    ),
                );
            }
            self.edits
                .push((it.span.start, it.span.end, self.path_value(Kind::Dir)));
            return;
        }
        // createRequire(import.meta.url): rolldown's own pattern; the URL is left as it is.
        if name == Some("createRequire")
            && let Some(first) = it.arguments.first().and_then(|a| a.as_expression())
            && (is_import_meta(first, "url") || self.names.kind(first).is_some())
        {
            self.followed.insert(first.span().start);
            self.keep.insert(first.span().start);
        }
        // require.resolve('x') / createRequire(..).resolve('x'): a file found by name.
        if name == Some("resolve")
            && it.arguments.len() == 1
            && let Expression::StaticMemberExpression(member) = it.callee.get_inner_expression()
            && (member.object.is_specific_id("require")
                || matches!(member.object.get_inner_expression(), Expression::CallExpression(c) if callee_name(c) == Some("createRequire")))
            && let Some((text, _)) = it.arguments[0].as_expression().and_then(literal)
        {
            let module = self.module.to_string_lossy().replace('\\', "/");
            if let Ok(found) = crate::resolve::resolve(&module, &text) {
                let found = PathBuf::from(found);
                if found.is_file() {
                    self.state.asset(&found);
                    let rel = self.state.rel(&found);
                    self.edits.push((
                        it.span.start,
                        it.span.end,
                        format!("__xmas_asset_path({})", Self::quote(&rel)),
                    ));
                    // Nothing inside is rewritten: the whole call is replaced.
                    return;
                }
            }
        }
        // join(<dir>, 'a', 'b') / resolve(<dir>, 'a').
        if matches!(name, Some("join") | Some("resolve"))
            && it.arguments.len() >= 2
            && let Some(target) = self.joined(&it.arguments)
        {
            if let Some(first) = it.arguments[0].as_expression() {
                self.follow(first);
            }
            self.collect(target, it.span.start, false);
        }
        // A string test of the module's URL or path (`import.meta.url.endsWith('.ts')`) reads no file.
        if matches!(
            name,
            Some(
                "includes"
                    | "endsWith"
                    | "startsWith"
                    | "toString"
                    | "replace"
                    | "toLowerCase"
                    | "split"
            )
        ) && let Expression::StaticMemberExpression(member) = it.callee.get_inner_expression()
            && (self.names.kind(&member.object).is_some() || is_import_meta(&member.object, "url"))
        {
            self.followed.insert(member.object.span().start);
        }
        walk::walk_call_expression(self, it);
    }

    fn visit_binary_expression(&mut self, it: &BinaryExpression<'a>) {
        if it.operator == BinaryOperator::Addition
            && self.names.kind(&it.left) == Some(Kind::Dir)
            && let Some((text, _)) = literal(&it.right)
            && (text.starts_with('/') || text.starts_with('\\'))
        {
            self.follow(&it.left);
            let target = self.dir.join(text.trim_start_matches(['/', '\\']));
            self.collect(target, it.span.start, false);
        } else if it.operator.is_equality() {
            self.looked_at += 1;
            walk::walk_binary_expression(self, it);
            self.looked_at -= 1;
            return;
        }
        walk::walk_binary_expression(self, it);
    }

    fn visit_template_literal(&mut self, it: &TemplateLiteral<'a>) {
        if it.expressions.len() == 1
            && self.names.kind(&it.expressions[0]) == Some(Kind::Dir)
            && it.quasis.first().is_some_and(|q| q.value.raw.is_empty())
            && let Some(rest) = it.quasis.get(1).and_then(|q| q.value.cooked.as_ref())
            && (rest.starts_with('/') || rest.starts_with('\\'))
        {
            self.follow(&it.expressions[0]);
            let target = self.dir.join(rest.trim_start_matches(['/', '\\']));
            self.collect(target, it.span.start, false);
        }
        walk::walk_template_literal(self, it);
    }

    fn visit_unary_expression(&mut self, it: &oxc::ast::ast::UnaryExpression<'a>) {
        if it.operator == UnaryOperator::Typeof {
            self.looked_at += 1;
            walk::walk_unary_expression(self, it);
            self.looked_at -= 1;
            return;
        }
        walk::walk_unary_expression(self, it);
    }

    fn visit_variable_declarator(&mut self, it: &VariableDeclarator<'a>) {
        let alias = it
            .id
            .get_binding_identifier()
            .is_some_and(|id| self.names.aliases.contains_key(id.name.as_str()));
        if alias {
            self.in_alias += 1;
            walk::walk_variable_declarator(self, it);
            self.in_alias -= 1;
            return;
        }
        walk::walk_variable_declarator(self, it);
    }

    fn visit_object_property(&mut self, it: &ObjectProperty<'a>) {
        // `{ __dirname }`: the key stays, the value is the new one.
        if it.shorthand
            && let Expression::Identifier(id) = &it.value
            && (id.name == "__dirname" || id.name == "__filename")
            && !self.names.declared.contains(id.name.as_str())
        {
            let kind = if id.name == "__dirname" {
                Kind::Dir
            } else {
                Kind::File
            };
            self.edits.push((
                id.span.end,
                id.span.end,
                format!(": {}", self.path_value(kind)),
            ));
            self.keep.insert(id.span.start);
        }
        walk::walk_object_property(self, it);
    }

    fn visit_expression(&mut self, it: &Expression<'a>) {
        for (property, kind) in [
            ("dirname", Some(Kind::Dir)),
            ("filename", Some(Kind::File)),
            ("url", None),
        ] {
            if !is_import_meta(it, property) {
                continue;
            }
            let start = it.span().start;
            let followed = self.followed.contains(&start) || self.in_alias > 0;
            if !followed && self.looked_at == 0 && !self.identity(kind, start) {
                self.warn(
                    start,
                    &format!(
                        "import.meta.{property} is used in a way `xmas bundle` cannot follow; in the bundle it names \
                         this module's place in the asset tree ({}), where only files named by a literal are \
                         copied; carry what it reads with --asset",
                        in_tree(&if kind == Some(Kind::Dir) { self.rel_dir() } else { self.rel_file() })
                    ),
                );
            }
            if self.keep.contains(&start) {
                return;
            }
            if self.identity(kind, start) {
                return;
            }
            let value = match kind {
                Some(kind) => self.path_value(kind),
                None => self.url_value(),
            };
            self.edits.push((it.span().start, it.span().end, value));
            return;
        }
        walk::walk_expression(self, it);
    }

    fn visit_identifier_reference(&mut self, it: &IdentifierReference<'a>) {
        let name = it.name.as_str();
        let free =
            (name == "__dirname" || name == "__filename") && !self.names.declared.contains(name);
        let alias = self.names.aliases.get(name).copied();
        if !free && alias.is_none() {
            return;
        }
        let followed = self.followed.contains(&it.span.start) || self.in_alias > 0;
        let identity =
            free && name == "__filename" && self.identity(Some(Kind::File), it.span.start);
        if !followed && self.looked_at == 0 && !identity {
            self.warn(
                it.span.start,
                &format!(
                    "{name} is used in a way `xmas bundle` cannot follow; in the bundle it names this module's place \
                     in the asset tree ({}), where only files named by a literal are copied; carry what it \
                     reads with --asset",
                    in_tree(&if alias == Some(Kind::File) || name == "__filename" { self.rel_file() } else { self.rel_dir() })
                ),
            );
        }
        if !free || self.keep.contains(&it.span.start) {
            return;
        }
        let kind = if name == "__dirname" {
            Kind::Dir
        } else {
            Kind::File
        };
        if self.identity(Some(kind), it.span.start) {
            return;
        }
        self.edits
            .push((it.span.start, it.span.end, self.path_value(kind)));
    }
}

/// The edits to a module's source: what replaces each span. Empty when nothing in it asks where it
/// is. Assets, workers and warnings are added to `state`.
pub fn rewrite(state: &State, module: &Path, source: &str) -> Vec<(u32, u32, String)> {
    if !(source.contains("__dirname")
        || source.contains("__filename")
        || source.contains("import.meta"))
    {
        return Vec::new();
    }
    let Some(dir) = module.parent() else {
        return Vec::new();
    };
    let source_type = SourceType::from_path(module).unwrap_or_else(|_| SourceType::unambiguous());
    let allocator = Allocator::default();
    let parse = |source_type: SourceType, allow_return: bool| {
        Parser::new(&allocator, source, source_type)
            .with_options(ParseOptions {
                allow_return_outside_function: allow_return,
                parse_regular_expression: false,
                ..ParseOptions::default()
            })
            .parse()
    };
    let mut parsed = parse(source_type, !source_type.is_module());
    if parsed.panicked || !parsed.errors.is_empty() {
        parsed = parse(source_type.with_module(true), false);
    }
    if parsed.panicked || !parsed.errors.is_empty() {
        return Vec::new();
    }
    let mut names = Names::default();
    Collect { names: &mut names }.visit_program(&parsed.program);
    let is_entry = state
        .entries
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .contains(module);
    let mut rewrite = Rewrite {
        state,
        names,
        source,
        shown: shown(&state.cwd, module),
        module,
        dir,
        is_entry,
        edits: Vec::new(),
        followed: HashSet::new(),
        keep: HashSet::new(),
        in_alias: 0,
        looked_at: 0,
        url_bases: HashSet::new(),
    };
    rewrite.visit_program(&parsed.program);
    let mut edits = rewrite.edits;
    edits.sort_by_key(|(start, end, _)| (*start, *end));
    // An edit inside another (a replaced `require.resolve` call holds its own) is the outer one's.
    let mut kept: Vec<(u32, u32, String)> = Vec::with_capacity(edits.len());
    for edit in edits {
        if kept
            .last()
            .is_some_and(|last| edit.0 < last.1 && edit.0 != edit.1)
        {
            continue;
        }
        kept.push(edit);
    }
    kept
}

/// The functions the rewritten modules call, appended to a chunk that calls them. Function
/// declarations, so they are there before the first line of the chunk runs; at the end, so no line
/// above them moves.
pub fn helpers(code: &str, format: Format) -> Option<String> {
    let path = code.contains("__xmas_asset_path(");
    let url = code.contains("__xmas_asset_url(");
    let chunk = code.contains("__xmas_chunk_url(");
    if !(path || url || chunk) {
        return None;
    }
    let (dir, here) = match format {
        Format::Esm => ("import.meta.dirname", "import.meta.url"),
        Format::Cjs => (
            "__dirname",
            "require(\"node:url\").pathToFileURL(__filename).href",
        ),
    };
    let mut out = String::from("\n");
    if path {
        out.push_str(&format!(
            "function __xmas_asset_path(p) {{ const s = process.platform === \"win32\" ? \"\\\\\" : \"/\"; \
             return {dir} + s + \"{ASSETS}\" + (p ? s + (s === \"/\" ? p : p.split(\"/\").join(s)) : \"\"); }}\n"
        ));
    }
    if url {
        out.push_str(&format!(
            "function __xmas_asset_url(p) {{ return new URL(\"{ASSETS}/\" + p.split(\"/\").map(encodeURIComponent).join(\"/\"), {here}).href; }}\n"
        ));
    }
    if chunk {
        out.push_str(&format!(
            "function __xmas_chunk_url(f) {{ return new URL(\"./\" + f, {here}).href; }}\n"
        ));
    }
    Some(out)
}

/// Copy what `state` collected into `<out>/_assets/`, at each one's place in the source tree. The
/// files written, and the bytes.
pub fn copy_assets(state: &State, out: &Path, extra: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut written = Vec::new();
    let assets: Vec<PathBuf> = {
        let assets = state.assets.lock().unwrap_or_else(|p| p.into_inner());
        assets
            .keys()
            .cloned()
            .chain(extra.iter().cloned())
            .collect()
    };
    let base = out.join(ASSETS);
    for source in assets {
        let rel = state.rel(&source);
        let mut target = base.clone();
        for part in rel.split('/').filter(|p| !p.is_empty()) {
            target.push(part);
        }
        copy(&source, &target, &mut written)?;
    }
    written.sort();
    written.dedup();
    Ok(written)
}

fn copy(source: &Path, target: &Path, written: &mut Vec<PathBuf>) -> Result<(), String> {
    let meta = std::fs::metadata(source).map_err(|e| format!("{}: {e}", source.display()))?;
    if meta.is_dir() {
        std::fs::create_dir_all(target).map_err(|e| format!("{}: {e}", target.display()))?;
        let mut entries: Vec<_> = std::fs::read_dir(source)
            .map_err(|e| format!("{}: {e}", source.display()))?
            .flatten()
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            copy(&entry.path(), &target.join(entry.file_name()), written)?;
        }
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    // std::fs::copy keeps the permissions, the executable bit among them.
    std::fs::copy(source, target)
        .map_err(|e| format!("copy {} to {}: {e}", source.display(), target.display()))?;
    written.push(target.to_path_buf());
    Ok(())
}

/// The files `--asset` globs match, from `cwd`: `*` and `?` within a name, `**` across directories.
pub fn expand_globs(patterns: &[String], cwd: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    for pattern in patterns {
        let normal = pattern.replace('\\', "/");
        let (base, rest) = if Path::new(&normal).is_absolute() {
            (
                PathBuf::from("/"),
                normal.trim_start_matches('/').to_owned(),
            )
        } else {
            (
                cwd.to_path_buf(),
                normal.trim_start_matches("./").to_owned(),
            )
        };
        #[cfg(windows)]
        let (base, rest) = match normal.get(..3) {
            Some(drive) if drive.as_bytes()[1] == b':' => {
                (PathBuf::from(&normal[..3]), normal[3..].to_owned())
            }
            _ => (base, rest),
        };
        let parts: Vec<&str> = rest
            .split('/')
            .filter(|p| !p.is_empty() && *p != ".")
            .collect();
        let before = out.len();
        walk_glob(&base, &parts, &mut out);
        if out.len() == before {
            return Err(format!("--asset {pattern}: matches no file"));
        }
    }
    out.sort();
    out.dedup();
    Ok(out
        .into_iter()
        .map(|p| crate::paths::canonicalize(&p).unwrap_or(p))
        .collect())
}

fn walk_glob(dir: &Path, parts: &[&str], out: &mut Vec<PathBuf>) {
    let Some((first, rest)) = parts.split_first() else {
        if dir.is_file() {
            out.push(dir.to_path_buf());
        } else if dir.is_dir() {
            // A directory named outright is all of it.
            out.push(dir.to_path_buf());
        }
        return;
    };
    if *first == "**" {
        walk_glob(dir, rest, out);
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    walk_glob(&entry.path(), parts, out);
                }
            }
        }
        return;
    }
    if *first == ".." {
        if let Some(parent) = dir.parent() {
            walk_glob(parent, rest, out);
        }
        return;
    }
    if !first.contains(['*', '?']) {
        let next = dir.join(first);
        if next.exists() {
            walk_glob(&next, rest, out);
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if glob_name(first.as_bytes(), name.as_bytes()) {
            let path = entry.path();
            if rest.is_empty() && path.is_dir() && !first.contains('*') {
                walk_glob(&path, rest, out);
            } else if rest.is_empty() {
                if path.is_file() {
                    out.push(path);
                }
            } else {
                walk_glob(&path, rest, out);
            }
        }
    }
}

fn glob_name(pattern: &[u8], text: &[u8]) -> bool {
    match pattern.split_first() {
        None => text.is_empty(),
        Some((b'*', rest)) => (0..=text.len()).any(|skip| glob_name(rest, &text[skip..])),
        Some((b'?', rest)) => text
            .split_first()
            .is_some_and(|(_, text)| glob_name(rest, text)),
        Some((c, rest)) => text
            .split_first()
            .is_some_and(|(t, text)| t == c && glob_name(rest, text)),
    }
}

/// The plugin: the rewrite in `transform`, the helpers in `render_chunk`.
#[derive(Debug)]
pub struct ModulePaths(pub Arc<State>);

impl rolldown::plugin::Plugin for ModulePaths {
    fn name(&self) -> std::borrow::Cow<'static, str> {
        "xmas:module-paths".into()
    }

    fn register_hook_usage(&self) -> rolldown::plugin::HookUsage {
        rolldown::plugin::HookUsage::Transform | rolldown::plugin::HookUsage::RenderChunk
    }

    async fn transform(
        &self,
        _ctx: rolldown::plugin::SharedTransformPluginContext,
        args: &rolldown::plugin::HookTransformArgs<'_>,
    ) -> rolldown::plugin::HookTransformReturn {
        let path = Path::new(args.id);
        if args.id.starts_with('\0') || !path.is_absolute() || !is_module_file(path) {
            return Ok(None);
        }
        let code: &str = args.code.as_str();
        let edits = rewrite(&self.0, path, code);
        if edits.is_empty() {
            return Ok(None);
        }
        let mut magic = string_wizard::MagicString::new(code);
        for (start, end, text) in edits {
            if start == end {
                magic.append_left(start, text).map_err(anyhow::Error::msg)?;
            } else {
                magic.update(start, end, text).map_err(anyhow::Error::msg)?;
            }
        }
        let map = magic.source_map(string_wizard::SourceMapOptions {
            hires: string_wizard::Hires::Boundary,
            source: args.id.into(),
            include_content: false,
        });
        Ok(Some(rolldown::plugin::HookTransformOutput {
            code: Some(magic.to_string()),
            map: rolldown::plugin::HookTransformOutputMap::Sourcemap(Box::new(map)),
            ..Default::default()
        }))
    }

    async fn render_chunk(
        &self,
        _ctx: &rolldown::plugin::PluginContext,
        args: &rolldown::plugin::HookRenderChunkArgs<'_>,
    ) -> rolldown::plugin::HookRenderChunkReturn {
        let Some(extra) = helpers(&args.code, self.0.format) else {
            return Ok(None);
        };
        let mut magic = string_wizard::MagicString::new(args.code.as_str());
        magic.append(extra);
        let code = magic.to_string();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_outside_the_root_go_up() {
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/b/c/d")), "c/d");
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/x")), "_up/x");
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/b")), "");
    }

    #[test]
    fn globs() {
        assert!(glob_name(b"*.sql", b"0001.sql"));
        assert!(!glob_name(b"*.sql", b"0001.sqlx"));
        assert!(glob_name(b"a?c", b"abc"));
    }
}
