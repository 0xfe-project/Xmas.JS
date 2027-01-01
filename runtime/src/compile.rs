//! Compilation layer: turn ts / tsx / jsx into something the engine can directly consume;
//! plain js does not go through the transpiler.
//!
//! TypeScript and default classic JSX (`h` / `Fragment`) go straight through
//! `tachyon_frontend::lower`. Custom React factories and automatic JSX from `tsconfig.json`
//! rewrite JSX nodes using `tsrs_parser` before lowering any remaining TypeScript syntax.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use tsrs_ast::{Kind as K, Node, SourceFileParseOptions};
use tsrs_core::{P, ScriptKind};

/// There should not be even one compilation on the request path. This counter is used to prove that.
pub static COMPILES: AtomicUsize = AtomicUsize::new(0);

pub fn compile_count() -> usize {
    COMPILES.load(Ordering::Relaxed)
}

thread_local! {
    /// How many times the frontend parsed a file on this thread to load it: a transpile, the
    /// CommonJS scan, or an `import.meta` name check. Per thread, because a realm loads on its
    /// own thread and a test asking about one realm should not count another's.
    static FRONTEND_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The frontend parses made on this thread so far to load modules. A plain JavaScript module that
/// is not CommonJS is meant to add none.
pub fn oxc_parses() -> usize {
    FRONTEND_PARSES.with(std::cell::Cell::get)
}

/// Counts one frontend parse of `path`, made for `why`; `XMAS_COMPILE_CACHE_TRACE=1` prints it.
pub(crate) fn count_parse(path: &str, why: &str) {
    FRONTEND_PARSES.with(|count| count.set(count.get() + 1));
    crate::compile_cache::trace(format_args!("frontend parse ({why}) {path}"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Plain js: pass through directly; do not go through the transpiler
    Js,
    Ts,
    Tsx,
    Jsx,
}

pub fn kind_of(path: &str) -> Kind {
    // Only a URL has a query or a fragment to drop. In a filesystem path `?` and `#` are ordinary
    // characters -- and a windows verbatim path that got this far (`//?/D:/a/x.ts`) has a `?` right at
    // the front, which once cut every such path down to `//` and ran each `.ts` file as JS.
    let path = if has_scheme(path) {
        path.split(['?', '#']).next().unwrap_or(path)
    } else {
        path
    };
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let ext = match name.rsplit_once('.') {
        Some((_, ext)) => ext,
        None => "",
    };
    match ext {
        "ts" | "mts" | "cts" => Kind::Ts,
        "tsx" => Kind::Tsx,
        "jsx" => Kind::Jsx,
        _ => Kind::Js,
    }
}

/// Whether `path` starts with a URL scheme (`https:`, `data:`, `file:`). One letter before the colon
/// is a windows drive (`D:`), not a scheme.
fn has_scheme(path: &str) -> bool {
    let Some((scheme, _)) = path.split_once(':') else {
        return false;
    };
    scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn script_kind(kind: Kind) -> ScriptKind {
    match kind {
        Kind::Js => ScriptKind::JS,
        Kind::Ts => ScriptKind::TS,
        Kind::Tsx => ScriptKind::TSX,
        Kind::Jsx => ScriptKind::JSX,
    }
}

fn virtual_file_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Js => "/input.js",
        Kind::Ts => "/input.ts",
        Kind::Tsx => "/input.tsx",
        Kind::Jsx => "/input.jsx",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum JsxConfig {
    ClassicDefault,
    ClassicReact {
        pragma: String,
        pragma_frag: String,
    },
    Automatic {
        development: bool,
        import_source: String,
    },
}

fn jsx_config_for(path: &str) -> JsxConfig {
    if has_scheme(path) {
        return JsxConfig::ClassicDefault;
    }
    let Some(dir) = Path::new(path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty() && crate::vfs::is_dir(p))
    else {
        return JsxConfig::ClassicDefault;
    };
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, JsxConfig>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(dir)
        .cloned()
    {
        return hit;
    }
    let resolved = resolve_jsx_from_ancestors(dir);
    cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(dir.to_path_buf(), resolved.clone());
    resolved
}

fn resolve_jsx_from_ancestors(start: &Path) -> JsxConfig {
    let mut current = Some(start);
    while let Some(dir) = current {
        let candidate = dir.join("tsconfig.json");
        if crate::vfs::is_file(&candidate) {
            return parse_tsconfig_jsx(&candidate, 8).unwrap_or(JsxConfig::ClassicDefault);
        }
        current = dir.parent();
    }
    JsxConfig::ClassicDefault
}

#[derive(Default)]
struct RawTsJsx {
    jsx: Option<String>,
    jsx_import_source: Option<String>,
    jsx_factory: Option<String>,
    jsx_fragment_factory: Option<String>,
}

fn parse_tsconfig_jsx(path: &Path, depth: usize) -> Option<JsxConfig> {
    let raw = collect_tsconfig_jsx(path, depth)?;
    match raw.jsx.as_deref() {
        Some("react-jsx") => Some(JsxConfig::Automatic {
            development: false,
            import_source: raw.jsx_import_source.unwrap_or_else(|| "react".to_owned()),
        }),
        Some("react-jsxdev") => Some(JsxConfig::Automatic {
            development: true,
            import_source: raw.jsx_import_source.unwrap_or_else(|| "react".to_owned()),
        }),
        Some("react") => Some(JsxConfig::ClassicReact {
            pragma: raw
                .jsx_factory
                .unwrap_or_else(|| "React.createElement".to_owned()),
            pragma_frag: raw
                .jsx_fragment_factory
                .unwrap_or_else(|| "React.Fragment".to_owned()),
        }),
        _ => Some(JsxConfig::ClassicDefault),
    }
}

fn collect_tsconfig_jsx(path: &Path, depth: usize) -> Option<RawTsJsx> {
    if depth == 0 {
        return None;
    }
    let text = crate::vfs::fs_read_to_string(path).ok()?;
    let clean = strip_jsonc(&text);
    let json: serde_json::Value = serde_json::from_str(&clean).ok()?;
    let mut merged = RawTsJsx::default();

    if let Some(extends) = json.get("extends") {
        let bases: Vec<&str> = match extends {
            serde_json::Value::String(s) => vec![s.as_str()],
            serde_json::Value::Array(arr) => arr.iter().filter_map(|v| v.as_str()).collect(),
            _ => Vec::new(),
        };
        let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
        for base in bases {
            if !(base.starts_with("./") || base.starts_with("../") || base.ends_with(".json")) {
                continue;
            }
            let direct = parent_dir.join(base);
            let target = if crate::vfs::is_file(&direct) {
                Some(direct)
            } else if Path::new(base).extension().is_none() {
                let with_ext = parent_dir.join(format!("{base}.json"));
                crate::vfs::is_file(&with_ext).then_some(with_ext)
            } else {
                None
            };
            if let Some(base_path) = target
                && let Some(parent_opts) = collect_tsconfig_jsx(&base_path, depth - 1)
            {
                if parent_opts.jsx.is_some() {
                    merged.jsx = parent_opts.jsx;
                }
                if parent_opts.jsx_import_source.is_some() {
                    merged.jsx_import_source = parent_opts.jsx_import_source;
                }
                if parent_opts.jsx_factory.is_some() {
                    merged.jsx_factory = parent_opts.jsx_factory;
                }
                if parent_opts.jsx_fragment_factory.is_some() {
                    merged.jsx_fragment_factory = parent_opts.jsx_fragment_factory;
                }
            }
        }
    }

    if let Some(opts) = json.get("compilerOptions").and_then(|v| v.as_object()) {
        if let Some(v) = opts.get("jsx").and_then(|v| v.as_str()) {
            merged.jsx = Some(v.to_owned());
        }
        if let Some(v) = opts.get("jsxImportSource").and_then(|v| v.as_str()) {
            merged.jsx_import_source = Some(v.to_owned());
        }
        if let Some(v) = opts.get("jsxFactory").and_then(|v| v.as_str()) {
            merged.jsx_factory = Some(v.to_owned());
        }
        if let Some(v) = opts.get("jsxFragmentFactory").and_then(|v| v.as_str()) {
            merged.jsx_fragment_factory = Some(v.to_owned());
        }
    }
    Some(merged)
}

/// Strip `//` line comments, `/* */` block comments, and trailing commas outside JSON string literals.
fn strip_jsonc(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut no_comments = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_string = false;
    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            no_comments.push(b);
            if b == b'\\' && i + 1 < bytes.len() {
                no_comments.push(bytes[i + 1]);
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
        } else if b == b'"' {
            in_string = true;
            no_comments.push(b);
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            no_comments.push(b);
            i += 1;
        }
    }

    let mut out = Vec::with_capacity(no_comments.len());
    let mut j = 0;
    in_string = false;
    while j < no_comments.len() {
        let b = no_comments[j];
        if in_string {
            out.push(b);
            if b == b'\\' && j + 1 < no_comments.len() {
                out.push(no_comments[j + 1]);
                j += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            j += 1;
        } else if b == b'"' {
            in_string = true;
            out.push(b);
            j += 1;
        } else if b == b',' {
            let mut k = j + 1;
            while k < no_comments.len() && no_comments[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < no_comments.len() && matches!(no_comments[k], b'}' | b']') {
                j += 1;
                continue;
            }
            out.push(b);
            j += 1;
        } else {
            out.push(b);
            j += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The location of a byte offset, 1-based, so a diagnostic points at the line that caused it.
fn position(source: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(source.len());
    let (mut line, mut column) = (1, 1);
    for (at, character) in source.char_indices() {
        if at >= offset {
            break;
        }
        if character == '\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

/// One line for a diagnostic: where it is, then what it says.
fn report(path: &str, source: &str, offset: Option<usize>, message: &str) -> String {
    match offset {
        Some(offset) => {
            let (line, column) = position(source, offset);
            format!("{path}:{line}:{column}: {message}")
        }
        None => format!("{path}: {message}"),
    }
}

/// Whether `source` is a module the engine could compile, without compiling it.
pub fn check(path: &str, source: &str) -> Result<(), String> {
    count_parse(path, "compile");
    let kind = kind_of(path);
    let region = tsrs_core::arena::Region::new_scratch(65536);
    let _scope = region.enter();
    let file = tsrs_parser::parse_source_file(
        SourceFileParseOptions {
            file_name: virtual_file_name(kind).into(),
            ..Default::default()
        },
        source,
        script_kind(kind),
    );
    // Ignore TS1108 (A 'return' statement can only be used within a function body) so CommonJS
    // top-level returns are accepted here just as before.
    let first_err = file
        .diagnostics()
        .iter()
        .chain(file.js_diagnostics())
        .find(|d| d.code() != 1108);
    if let Some(d) = first_err {
        return Err(report(
            path,
            source,
            d.pos().map(|p| p as usize),
            &d.localize(),
        ));
    }
    Ok(())
}

/// Compile a piece of source code. Kind::Js is returned directly as-is, without parsing.
///
/// TypeScript and JSX go through the frontend (or the transpile cache); plain JavaScript is passed
/// through untouched.
pub fn compile(path: &str, source: &str) -> Result<String, String> {
    let kind = kind_of(path);
    if kind == Kind::Js {
        return Ok(source.to_owned());
    }
    let cache = if has_scheme(path) {
        None
    } else {
        crate::compile_cache::process_cache(Path::new(path))
    };
    let (code, _) = transpile_cached(path, source, kind, cache)?;
    Ok(code)
}

/// The transpile of a TypeScript / TSX / JSX file, read from `cache` when it holds one for exactly
/// this file, compiler and configuration, and written to it otherwise.
pub fn transpile_cached(
    path: &str,
    source: &str,
    kind: Kind,
    cache: Option<&crate::compile_cache::Cache>,
) -> Result<(String, crate::compile_cache::Outcome), String> {
    use crate::compile_cache::{Outcome, trace};
    let Some(cache) = cache else {
        return Ok((transpile(path, source, kind)?, Outcome::Compiled));
    };
    let (kind_tag, jsx) = match kind {
        Kind::Js => ("js", String::new()),
        Kind::Ts => ("ts", String::new()),
        Kind::Tsx => ("tsx", format!("{:?}", jsx_config_for(path))),
        Kind::Jsx => ("jsx", format!("{:?}", jsx_config_for(path))),
    };
    let key = cache.key(kind_tag, &jsx, path, source);
    if let Some(code) = cache.get(&key) {
        trace(format_args!("hit {path}"));
        return Ok((code, Outcome::Hit));
    }
    let code = transpile(path, source, kind)?;
    let outcome = if cache.put(&key, &code) {
        Outcome::Stored
    } else {
        Outcome::Compiled
    };
    Ok((code, outcome))
}

/// Lower TypeScript and JSX for the module loader via `tachyon_frontend` (`tsrs`).
fn transpile(path: &str, source: &str, kind: Kind) -> Result<String, String> {
    COMPILES.fetch_add(1, Ordering::Relaxed);
    crate::compile_cache::trace(format_args!("compile {path}"));

    use tachyon_frontend::{ParseGoal, SourceKind};
    let jsx_cfg = if matches!(kind, Kind::Jsx | Kind::Tsx) {
        jsx_config_for(path)
    } else {
        JsxConfig::ClassicDefault
    };
    if kind == Kind::Ts || matches!(jsx_cfg, JsxConfig::ClassicDefault) {
        let input = match kind {
            Kind::Ts => SourceKind::TypeScript,
            Kind::Jsx => SourceKind::Jsx,
            Kind::Tsx => SourceKind::Tsx,
            Kind::Js => SourceKind::JavaScript,
        };
        return tachyon_frontend::lower(path, source, input, ParseGoal::Module)
            .map(|output| output.code)
            .map_err(|error| error.to_string());
    }

    // Custom JSX factory or automatic JSX runtime configured in tsconfig.json:
    // rewrite JSX nodes using tsrs_parser, then lower remaining TypeScript syntax if TSX.
    let rewritten = rewrite_custom_jsx(path, source, kind, &jsx_cfg)?;
    if kind == Kind::Tsx {
        tachyon_frontend::lower(path, &rewritten, SourceKind::TypeScript, ParseGoal::Module)
            .map(|output| output.code)
            .map_err(|error| error.to_string())
    } else {
        Ok(rewritten)
    }
}

fn node_start(source: &str, n: P<Node>) -> usize {
    let end = n.end().source_offset().unwrap_or_default() as usize;
    let raw_pos = n.pos().source_offset().unwrap_or(end as u32);
    (tsrs_scanner::skip_trivia(source, raw_pos) as usize).min(end)
}

fn node_end(n: P<Node>) -> usize {
    n.end().source_offset().unwrap_or_default() as usize
}

fn jsx_text_quote(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    for (i, part) in text.split('&').enumerate() {
        if i == 0 {
            decoded.push_str(part);
            continue;
        }
        if let Some((entity, rest)) = part.split_once(';') {
            let symbol = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some('\u{a0}'),
                "copy" => Some('©'),
                "reg" => Some('®'),
                _ => entity
                    .strip_prefix('#')
                    .and_then(|num| {
                        if let Some(hex) = num.strip_prefix(['x', 'X']) {
                            u32::from_str_radix(hex, 16).ok()
                        } else {
                            num.parse().ok()
                        }
                    })
                    .and_then(char::from_u32),
            };
            if let Some(c) = symbol {
                decoded.push(c);
                decoded.push_str(rest);
                continue;
            }
        }
        decoded.push('&');
        decoded.push_str(part);
    }
    serde_json::to_string(&decoded).unwrap_or_else(|_| "\"\"".to_owned())
}

struct JsxRewriter<'a> {
    source: &'a str,
    cfg: &'a JsxConfig,
    used_jsx: bool,
    used_jsxs: bool,
    used_jsx_dev: bool,
    used_fragment: bool,
}

impl<'a> JsxRewriter<'a> {
    fn text(&self, n: P<Node>) -> &'a str {
        let s = node_start(self.source, n);
        let e = node_end(n);
        &self.source[s..e]
    }

    fn nested(&mut self, n: P<Node>) -> String {
        let base_start = node_start(self.source, n);
        let base_end = node_end(n);
        let mut edits = Vec::new();
        self.collect_edits(n, &mut edits);
        if edits.is_empty() {
            return self.source[base_start..base_end].to_owned();
        }
        edits.sort_by_key(|(s, _, _)| *s);
        let mut out = String::with_capacity(base_end - base_start + 32);
        let mut at = base_start;
        for (s, e, rep) in edits {
            if s < at || e > base_end {
                continue;
            }
            out.push_str(&self.source[at..s]);
            out.push_str(&rep);
            at = e;
        }
        out.push_str(&self.source[at..base_end]);
        out
    }

    fn collect_edits(&mut self, n: P<Node>, edits: &mut Vec<(usize, usize, String)>) {
        if matches!(
            n.kind(),
            K::JsxElement | K::JsxSelfClosingElement | K::JsxFragment
        ) {
            let s = node_start(self.source, n);
            let e = node_end(n);
            let rep = self.emit_jsx(n);
            edits.push((s, e, rep));
            return;
        }
        n.for_each_child(&mut |child| {
            self.collect_edits(child, edits);
            false
        });
    }

    fn emit_jsx(&mut self, n: P<Node>) -> String {
        let (tag, attributes, children) = match n.kind() {
            K::JsxElement => {
                let e = n.as_jsx_element();
                let open = e.opening_element.as_jsx_opening_element();
                (
                    Some(open.tag_name),
                    Some(open.attributes),
                    e.children.nodes(),
                )
            }
            K::JsxSelfClosingElement => {
                let open = n.as_jsx_self_closing_element();
                (Some(open.tag_name), Some(open.attributes), &[][..])
            }
            _ => (None, None, n.as_jsx_fragment().children.nodes()),
        };

        let tag_expr = match tag {
            None => match self.cfg {
                JsxConfig::ClassicDefault => "Fragment".to_owned(),
                JsxConfig::ClassicReact { pragma_frag, .. } => pragma_frag.clone(),
                JsxConfig::Automatic { .. } => {
                    self.used_fragment = true;
                    "_Fragment".to_owned()
                }
            },
            Some(id) => {
                let key = self.text(id);
                if !key.contains('.')
                    && (key.starts_with(|c: char| c.is_ascii_lowercase())
                        || key.contains(['-', ':']))
                {
                    format!("{key:?}")
                } else {
                    key.to_owned()
                }
            }
        };

        let mut props: Vec<String> = Vec::new();
        let mut key_prop: Option<String> = None;
        if let Some(attrs) = attributes {
            let automatic = matches!(self.cfg, JsxConfig::Automatic { .. });
            attrs.for_each_child(&mut |a| {
                if a.kind() == K::JsxSpreadAttribute {
                    let expr = self.nested(a.as_jsx_spread_attribute().expression);
                    props.push(format!("...({expr})"));
                } else if a.kind() == K::JsxAttribute {
                    let attr = a.as_jsx_attribute();
                    let key = self.text(attr.name);
                    let value = attr.initializer.map_or_else(
                        || "true".to_owned(),
                        |v| match v.kind() {
                            K::JsxExpression => v.as_jsx_expression().expression.map_or_else(
                                || "undefined".to_owned(),
                                |e| format!("({})", self.nested(e)),
                            ),
                            K::StringLiteral => jsx_text_quote(v.text()),
                            _ => self.nested(v),
                        },
                    );
                    if automatic && key == "key" {
                        key_prop = Some(value);
                    } else {
                        props.push(format!("{key:?}:{value}"));
                    }
                }
                false
            });
        }

        let mut emitted_children: Vec<String> = Vec::new();
        for &c in children {
            match c.kind() {
                K::JsxText => {
                    let s = c.pos().source_offset().unwrap_or_default() as usize;
                    let e = node_end(c);
                    let text = &self.source[s..e];
                    let mut lines = text.lines().enumerate().peekable();
                    let mut parts = Vec::new();
                    while let Some((i, line)) = lines.next() {
                        let line = if i > 0 { line.trim_start() } else { line };
                        let line = if lines.peek().is_some() || text.ends_with('\n') {
                            line.trim_end()
                        } else {
                            line
                        };
                        if !line.is_empty() {
                            parts.push(line);
                        }
                    }
                    if !parts.is_empty() {
                        emitted_children.push(jsx_text_quote(&parts.join(" ")));
                    }
                }
                K::JsxExpression => {
                    if let Some(e) = c.as_jsx_expression().expression {
                        emitted_children.push(format!("({})", self.nested(e)));
                    }
                }
                _ => emitted_children.push(self.emit_jsx(c)),
            }
        }

        match self.cfg {
            JsxConfig::ClassicDefault => {
                let props_str = if props.is_empty() {
                    "null".to_owned()
                } else {
                    format!("{{{}}}", props.join(","))
                };
                let mut out = format!("h({tag_expr}, {props_str}");
                for child in emitted_children {
                    out.push_str(", ");
                    out.push_str(&child);
                }
                out.push(')');
                out
            }
            JsxConfig::ClassicReact { pragma, .. } => {
                let props_str = if props.is_empty() {
                    "null".to_owned()
                } else {
                    format!("{{{}}}", props.join(","))
                };
                let mut out = format!("{pragma}({tag_expr}, {props_str}");
                for child in emitted_children {
                    out.push_str(", ");
                    out.push_str(&child);
                }
                out.push(')');
                out
            }
            JsxConfig::Automatic { development, .. } => {
                let is_static_children = emitted_children.len() > 1;
                if emitted_children.len() == 1 {
                    props.push(format!("\"children\":{}", emitted_children[0]));
                } else if emitted_children.len() > 1 {
                    props.push(format!("\"children\":[{}]", emitted_children.join(", ")));
                }
                let props_str = format!("{{{}}}", props.join(","));
                if *development {
                    self.used_jsx_dev = true;
                    let key_arg = key_prop.as_deref().unwrap_or("undefined");
                    format!("_jsxDEV({tag_expr}, {props_str}, {key_arg}, {is_static_children})")
                } else if is_static_children {
                    self.used_jsxs = true;
                    match key_prop {
                        Some(k) => format!("_jsxs({tag_expr}, {props_str}, {k})"),
                        None => format!("_jsxs({tag_expr}, {props_str})"),
                    }
                } else {
                    self.used_jsx = true;
                    match key_prop {
                        Some(k) => format!("_jsx({tag_expr}, {props_str}, {k})"),
                        None => format!("_jsx({tag_expr}, {props_str})"),
                    }
                }
            }
        }
    }
}

fn rewrite_custom_jsx(
    path: &str,
    source: &str,
    kind: Kind,
    cfg: &JsxConfig,
) -> Result<String, String> {
    count_parse(path, "compile");
    let region = tsrs_core::arena::Region::new_scratch(65536);
    let _scope = region.enter();
    let file = tsrs_parser::parse_source_file(
        SourceFileParseOptions {
            file_name: virtual_file_name(kind).into(),
            ..Default::default()
        },
        source,
        script_kind(kind),
    );
    if let Some(d) = file.diagnostics().iter().find(|d| d.code() != 1108) {
        return Err(report(
            path,
            source,
            d.pos().map(|p| p as usize),
            &d.localize(),
        ));
    }
    let mut rewriter = JsxRewriter {
        source,
        cfg,
        used_jsx: false,
        used_jsxs: false,
        used_jsx_dev: false,
        used_fragment: false,
    };
    let mut edits = Vec::new();
    rewriter.collect_edits(file.as_node(), &mut edits);
    edits.sort_by_key(|(s, _, _)| *s);

    let mut prelude = String::new();
    if let JsxConfig::Automatic {
        development,
        import_source,
    } = cfg
    {
        let mut imports = Vec::new();
        if rewriter.used_jsx {
            imports.push("jsx as _jsx");
        }
        if rewriter.used_jsxs {
            imports.push("jsxs as _jsxs");
        }
        if rewriter.used_jsx_dev {
            imports.push("jsxDEV as _jsxDEV");
        }
        if rewriter.used_fragment {
            imports.push("Fragment as _Fragment");
        }
        if !imports.is_empty() {
            let sub = if *development {
                "jsx-dev-runtime"
            } else {
                "jsx-runtime"
            };
            let spec = serde_json::to_string(&format!("{import_source}/{sub}"))
                .unwrap_or_else(|_| "\"react/jsx-runtime\"".to_owned());
            prelude.push_str(&format!(
                "import {{ {} }} from {spec};\n",
                imports.join(", ")
            ));
        }
    }

    let mut out = String::with_capacity(source.len() + prelude.len() + 64);
    let start = if source.starts_with("#!") {
        source.find('\n').map_or(source.len(), |end| end + 1)
    } else {
        0
    };
    out.push_str(&source[..start]);
    out.push_str(&prelude);
    let mut at = start;
    for (s, e, rep) in edits {
        if s < at {
            continue;
        }
        out.push_str(&source[at..s]);
        out.push_str(&rep);
        at = e;
    }
    out.push_str(&source[at..]);
    Ok(out)
}

#[cfg(test)]
mod kind_tests {
    use super::*;

    #[test]
    fn the_extension_decides() {
        assert_eq!(kind_of("/a/x.ts"), Kind::Ts);
        assert_eq!(kind_of("/a/x.mts"), Kind::Ts);
        assert_eq!(kind_of("/a/x.tsx"), Kind::Tsx);
        assert_eq!(kind_of("/a/x.jsx"), Kind::Jsx);
        assert_eq!(kind_of("/a/x.js"), Kind::Js);
        assert_eq!(kind_of("/a.ts/x"), Kind::Js);
        assert_eq!(kind_of("D:/a/x.test.ts"), Kind::Ts);
        assert_eq!(kind_of(r"D:\a\x.test.tsx"), Kind::Tsx);
    }

    #[test]
    fn a_windows_verbatim_path_is_not_cut_at_its_question_mark() {
        assert_eq!(kind_of("//?/D:/a/x.test.ts"), Kind::Ts);
        assert_eq!(kind_of(r"\\?\D:\a\x.test.ts"), Kind::Ts);
        assert_eq!(kind_of("//?/UNC/server/share/x.tsx"), Kind::Tsx);
    }

    #[test]
    fn a_url_loses_its_query_and_fragment() {
        assert_eq!(kind_of("https://example.com/x.ts?v=1"), Kind::Ts);
        assert_eq!(kind_of("https://example.com/x.tsx#frag"), Kind::Tsx);
        assert_eq!(kind_of("https://example.com/x.js?file=y.ts"), Kind::Js);
    }

    #[test]
    fn a_path_keeps_its_question_mark_and_hash() {
        assert_eq!(kind_of("/a/what?.ts"), Kind::Ts);
        assert_eq!(kind_of("/a/#1.ts"), Kind::Ts);
    }

    #[test]
    fn tsconfig_jsx_automatic_and_extends_work() {
        let root = std::env::temp_dir().join(format!("xmas-tsconfig-jsx-{}", std::process::id()));
        let sub = root.join("packages/app/src");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            root.join("tsconfig.base.json"),
            "{\n  // base settings\n  \"compilerOptions\": {\n    \"jsx\": \"react-jsx\",\n  },\n}\n",
        )
        .unwrap();
        std::fs::write(
            root.join("packages/app/tsconfig.json"),
            "{\n  /* child */ \"extends\": \"../../tsconfig.base.json\",\n  \"compilerOptions\": { \"jsxImportSource\": \"react\" },\n}\n",
        )
        .unwrap();
        let file = sub.join("View.tsx");
        let compiled = compile(
            file.to_str().unwrap(),
            "export function View() { return <Box>hi</Box>; }\n",
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&root);
        assert!(compiled.contains("react/jsx-runtime"), "{compiled}");
        assert!(!compiled.contains("h(Box"), "{compiled}");
    }

    #[test]
    fn without_tsconfig_jsx_defaults_to_classic_h_and_fragment() {
        let dir = std::env::temp_dir().join(format!("xmas-no-tsconfig-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Comp.tsx");
        let compiled = compile(file.to_str().unwrap(), "export const v = <><span/></>;\n").unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(compiled.contains("h(Fragment"), "{compiled}");
    }
}
