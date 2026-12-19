//! Compilation layer: turn ts / tsx into something the engine can directly consume; plain js does not go through oxc.
//!
//! Tachyon handles TypeScript and classic JSX. Custom React factories and automatic
//! JSX still need OXC: Tachyon only exposes its fixed classic runtime.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicUsize, Ordering};

use oxc::allocator::Allocator;
use oxc::codegen::{Codegen, CodegenOptions, CommentOptions};
use oxc::parser::{ParseOptions, Parser};
use oxc::semantic::SemanticBuilder;
use oxc::span::SourceType;
use oxc::transformer::{JsxOptions, JsxRuntime, TransformOptions, Transformer, TypeScriptOptions};

/// There should not be even one compilation on the request path. This counter is used to prove that.
pub static COMPILES: AtomicUsize = AtomicUsize::new(0);

pub fn compile_count() -> usize {
    COMPILES.load(Ordering::Relaxed)
}

thread_local! {
    /// How many times oxc parsed a file on this thread to load it: a transpile, the CommonJS scan,
    /// or an `import.meta` name check. Per thread, because a realm loads on its own thread and a
    /// test asking about one realm should not count another's.
    static OXC_PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The oxc parses made on this thread so far to load modules. A plain JavaScript module that is
/// not CommonJS is meant to add none.
pub fn oxc_parses() -> usize {
    OXC_PARSES.with(std::cell::Cell::get)
}

/// Counts one oxc parse of `path`, made for `why`; `XMAS_COMPILE_CACHE_TRACE=1` prints it.
pub(crate) fn count_parse(path: &str, why: &str) {
    OXC_PARSES.with(|count| count.set(count.get() + 1));
    crate::compile_cache::trace(format_args!("oxc parse ({why}) {path}"));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Plain js: pass through directly; do not go through oxc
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
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

fn source_type(kind: Kind) -> SourceType {
    match kind {
        Kind::Js => SourceType::mjs(),
        Kind::Ts => SourceType::ts(),
        Kind::Tsx => SourceType::tsx(),
        Kind::Jsx => SourceType::jsx(),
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

fn transform_options(kind: Kind, path: &str) -> TransformOptions {
    let jsx = if matches!(kind, Kind::Tsx | Kind::Jsx) {
        match jsx_config_for(path) {
            JsxConfig::ClassicDefault => JsxOptions {
                runtime: JsxRuntime::Classic,
                development: false,
                pragma: Some("h".to_owned()),
                pragma_frag: Some("Fragment".to_owned()),
                ..JsxOptions::default()
            },
            JsxConfig::ClassicReact {
                pragma,
                pragma_frag,
            } => JsxOptions {
                runtime: JsxRuntime::Classic,
                development: false,
                pragma: Some(pragma),
                pragma_frag: Some(pragma_frag),
                ..JsxOptions::default()
            },
            JsxConfig::Automatic {
                development,
                import_source,
            } => JsxOptions {
                runtime: JsxRuntime::Automatic,
                development,
                import_source: Some(import_source),
                pragma: None,
                pragma_frag: None,
                ..JsxOptions::default()
            },
        }
    } else {
        JsxOptions {
            runtime: JsxRuntime::Classic,
            development: false,
            pragma: Some("h".to_owned()),
            pragma_frag: Some("Fragment".to_owned()),
            ..JsxOptions::default()
        }
    };
    TransformOptions {
        jsx,
        typescript: TypeScriptOptions {
            // Keep every import, including one whose binding nothing reads: a side-effect import
            // is a module that has to run, and an unused binding is still a module to resolve and
            // load. TypeScript erases those by default; in a runtime that means a package nobody
            // looks for and a top level that never runs, so only "import type" is removed here.
            only_remove_type_imports: true,
            ..TypeScriptOptions::default()
        },
        ..TransformOptions::default()
    }
}

fn jsx_config_for(path: &str) -> JsxConfig {
    if has_scheme(path) {
        return JsxConfig::ClassicDefault;
    }
    let Some(dir) = Path::new(path).parent().filter(|p| !p.as_os_str().is_empty() && p.is_dir())
    else {
        return JsxConfig::ClassicDefault;
    };
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, JsxConfig>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hit) = cache.lock().unwrap_or_else(|e| e.into_inner()).get(dir).cloned() {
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
        if candidate.is_file() {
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
    let text = std::fs::read_to_string(path).ok()?;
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
            let target = if direct.is_file() {
                Some(direct)
            } else if Path::new(base).extension().is_none() {
                let with_ext = parent_dir.join(format!("{base}.json"));
                with_ext.is_file().then_some(with_ext)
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

/// One line for a diagnostic: where it is, then what it says. The engine only carries the message
/// and the span, so the position is worked out from the source we already have.
fn report(path: &str, source: &str, offset: Option<usize>, message: &str) -> String {
    match offset {
        Some(offset) => {
            let (line, column) = position(source, offset);
            format!("{path}:{line}:{column}: {message}")
        }
        None => format!("{path}: {message}"),
    }
}

/// The parse, in the one place that decides what a diagnostic says.
///
/// `compile` and `check` differ in what they do with the program, not in how it is read, so the
/// options and the wording of a failure are here rather than in both.
fn parse<'a>(
    allocator: &'a Allocator,
    path: &str,
    source: &'a str,
    kind: Kind,
) -> Result<oxc::ast::ast::Program<'a>, String> {
    count_parse(path, "compile");
    let parsed = Parser::new(allocator, source, source_type(kind))
        .with_options(ParseOptions {
            // Parse regex literals on demand; do not run through every /.../ during the parse phase.
            parse_regular_expression: false,
            // A CommonJS file may return from its top level; cjs.rs wraps it in a function.
            allow_return_outside_function: true,
            ..ParseOptions::default()
        })
        .parse();
    // A diagnostic first: a parser that gave up still usually left one, and the line it names is
    // worth more than "the parser gave up".
    if let Some(error) = parsed.errors.first() {
        let offset = error
            .labels
            .as_ref()
            .and_then(|labels| labels.first())
            .map(|label| label.offset());
        return Err(report(path, source, offset, &error.message));
    }
    if parsed.panicked {
        return Err(format!("{path}: the parser gave up without a diagnostic"));
    }
    Ok(parsed.program)
}

/// Whether `source` is a module the engine could compile, without compiling it.
///
/// A plain JavaScript source is not compiled here -- `compile` hands it to the engine as it stands
/// -- so asking whether it can be read at all is a parse and nothing else. A caller trying one
/// reading of a snippet against another is the caller this exists for; nothing about loading
/// changes, and nothing is cached.
pub fn check(path: &str, source: &str) -> Result<(), String> {
    let allocator = Allocator::default();
    parse(&allocator, path, source, kind_of(path)).map(|_| ())
}

/// Compile a piece of source code. Kind::Js is returned directly as-is, without even creating an allocator.
///
/// TypeScript and JSX go through the frontend (or the transpile cache); plain JavaScript is passed through
/// untouched. `import.meta` is not written into the code -- the loader hands its values to the
/// engine beside the source (crate::meta) -- so what comes out of here is the same for every run.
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

/// Lower TypeScript and JSX for the module loader.
fn transpile(path: &str, source: &str, kind: Kind) -> Result<String, String> {
    COMPILES.fetch_add(1, Ordering::Relaxed);
    crate::compile_cache::trace(format_args!("compile {path}"));

    use tachyon_frontend::{ParseGoal, SourceKind};
    let input = match kind {
        Kind::Ts => Some(SourceKind::TypeScript),
        Kind::Jsx | Kind::Tsx if matches!(jsx_config_for(path), JsxConfig::ClassicDefault) => {
            Some(if kind == Kind::Jsx { SourceKind::Jsx } else { SourceKind::Tsx })
        }
        _ => None,
    };
    if let Some(input) = input {
        return tachyon_frontend::lower(path, source, input, ParseGoal::Module)
            .map(|output| output.code)
            .map_err(|error| error.to_string());
    }
    let allocator = Allocator::default();
    let mut program = parse(&allocator, path, source, kind)?;

    let scoping = SemanticBuilder::new()
        .build(&program)
        .semantic
        .into_scoping();
    let options = transform_options(kind, path);
    let transformed = Transformer::new(&allocator, Path::new(path), &options)
        .build_with_scoping(scoping, &mut program);
    if let Some(error) = transformed.errors.first() {
        let offset = error
            .labels
            .as_ref()
            .and_then(|labels| labels.first())
            .map(|label| label.offset());
        return Err(report(path, source, offset, &error.message));
    }

    let codegen = Codegen::new().with_options(CodegenOptions {
        single_quote: false,
        minify: false,
        comments: CommentOptions::disabled(),
        source_map_path: None,
        indent_char: oxc::codegen::IndentChar::Space,
        indent_width: 2,
        initial_indent: 0,
    });
    Ok(codegen.build(&program).code)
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
        let compiled = compile(
            file.to_str().unwrap(),
            "export const v = <><span/></>;\n",
        )
        .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(compiled.contains("h(Fragment"), "{compiled}");
    }
}
