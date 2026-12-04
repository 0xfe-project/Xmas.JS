//! Compilation layer: turn ts / tsx into something the engine can directly consume; plain js does not go through oxc.
//!
//! For configuration, use only TransformOptions::default(), and explicitly touch only the jsx part:
//! Use the classic runtime, set the pragma to h / Fragment, do not import react, and do not enable react-refresh.
//! This way, the output entering the engine does not depend on any module resolution.

use std::path::Path;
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
        Kind::Js => SourceType::unambiguous(),
        Kind::Ts => SourceType::ts(),
        Kind::Tsx => SourceType::tsx(),
        Kind::Jsx => SourceType::jsx(),
    }
}

fn transform_options() -> TransformOptions {
    TransformOptions {
        jsx: JsxOptions {
            runtime: JsxRuntime::Classic,
            development: false,
            pragma: Some("h".to_owned()),
            pragma_frag: Some("Fragment".to_owned()),
            ..JsxOptions::default()
        },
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
/// Two things happen before the engine sees a file, and neither needs an allocator when the file
/// asks for neither: `import.meta` is rewritten from the module's own path (crate::meta), and
/// everything else goes through TypeScript and JSX. A plain JavaScript file that uses
/// `import.meta` therefore pays one parse; one that does not is passed through untouched.
pub fn compile(
    path: &str,
    source: &str,
    context: &crate::meta::Context,
) -> Result<String, String> {
    let kind = kind_of(path);
    if kind == Kind::Js {
        return Ok(crate::meta::rewrite(source, path, context)?.unwrap_or_else(|| source.to_owned()));
    }
    COMPILES.fetch_add(1, Ordering::Relaxed);

    let allocator = Allocator::default();
    let mut program = parse(&allocator, path, source, kind)?;

    let scoping = SemanticBuilder::new()
        .build(&program)
        .semantic
        .into_scoping();
    let options = transform_options();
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
    let code = codegen.build(&program).code;
    Ok(crate::meta::rewrite(&code, path, context)?.unwrap_or(code))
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
}
