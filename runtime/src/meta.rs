//! `import.meta`, answered by the engine from values the loader hands it.
//!
//! tachyon builds a module's `import.meta` from the properties the loader returns with the
//! source (`ModuleSource::Source { import_meta, .. }`): a plain object with no prototype, made the
//! first time the module reads it. This layer works out what goes on that object. Nothing is
//! written into the source, so a plain JavaScript file reaches the engine byte for byte as it was
//! read, and is never parsed by the frontend on the way (see [`scan`]).
//!
//! The properties are the documented set. The path group (`url`, `path`/`filename`,
//! `dir`/`dirname`, `file`) is answered from the file's own path, so a module read from disk says
//! where it is on disk and a module defined in memory says so. `main` is a comparison against the
//! entry, `env` is the environment snapshot the realm was built with -- one frozen object per
//! realm, made when the realm starts rather than spelled out in every module's text -- and
//! `resolve` is a host function that resolves against this module.
//!
//! A property outside that set is still a load error rather than a silent `undefined`: the text
//! scan names every `import.meta.<name>` it sees, and only when one of them is not in the set is
//! the file parsed, to tell a real use from one inside a string or a comment.

use std::collections::BTreeMap;
use std::path::Path;

use tsrs_ast::{Kind, Node, SourceFileParseOptions};
use tsrs_core::{P, ScriptKind};

/// What a module's `import.meta` is answered from, besides its own path.
///
/// The path group needs nothing more. `main` needs to know which module the process started at,
/// and `env` needs the snapshot the realm was built with.
#[derive(Clone, Default)]
pub struct Context {
    /// The entry module, as the loader names it. A module is `main` when its name is this.
    pub main: Option<String>,
    /// Environment variables, when the realm has them.
    pub env: Option<BTreeMap<String, String>>,
}

/// Every property `import.meta` has here.
pub const PROPERTIES: [&str; 10] = [
    "url", "path", "filename", "dir", "dirname", "file", "main", "env", "resolve", "hot",
];

/// One property of a module's `import.meta`, in terms that need no engine to hold.
///
/// The loader turns these into values: a string or a boolean as it stands, `Env` into the realm's
/// one environment object, `Resolve` into a host function bound to this module's URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Meta {
    Text(String),
    Bool(bool),
    /// The realm's environment object, or `undefined` for a realm that has none.
    Env,
    /// `import.meta.resolve`, resolving against this URL.
    Resolve(String),
    /// `import.meta.hot`, bound to this module's canonical path when HMR is active.
    Hot(String),
}

/// What the text says about `import.meta`: whether it is used at all, and the property names read
/// off it (`None` for a name the scan could not read, such as one after a comment).
#[derive(Debug, Default, PartialEq, Eq)]
struct Uses<'a> {
    any: bool,
    names: Vec<Option<&'a str>>,
}

fn is_ident(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while at < bytes.len() && bytes[at].is_ascii_whitespace() {
        at += 1;
    }
    at
}

/// Every `import.meta` in the text, and the name after each. A scan of bytes, not a parse: it
/// finds the ones in strings and comments too, which is why a name outside [`PROPERTIES`] is
/// checked with a parse before it becomes an error.
fn uses(source: &str) -> Uses<'_> {
    let bytes = source.as_bytes();
    let mut found = Uses::default();
    let mut from = 0;
    while let Some(offset) = source[from..].find("import") {
        let start = from + offset;
        from = start + "import".len();
        if start > 0 && (is_ident(bytes[start - 1]) || bytes[start - 1] == b'.') {
            continue;
        }
        let mut at = skip_space(bytes, from);
        if bytes.get(at) != Some(&b'.') {
            continue;
        }
        at = skip_space(bytes, at + 1);
        if !source[at..].starts_with("meta") || bytes.get(at + 4).is_some_and(|b| is_ident(*b)) {
            continue;
        }
        found.any = true;
        at = skip_space(bytes, at + 4);
        // `import.meta?.x` reads the same property as `import.meta.x`.
        if bytes.get(at) == Some(&b'?') && bytes.get(at + 1) == Some(&b'.') {
            at += 1;
        }
        if bytes.get(at) != Some(&b'.') {
            // `import.meta` on its own, or `import.meta[..]`: the object, and no name to check.
            continue;
        }
        at = skip_space(bytes, at + 1);
        let end = bytes[at..]
            .iter()
            .position(|b| !is_ident(*b))
            .map_or(bytes.len(), |n| at + n);
        let name = &source[at..end];
        found
            .names
            .push((!name.is_empty() && name.is_ascii()).then_some(name));
    }
    found
}

/// The properties of the `import.meta` of the module at `path`, known to the loader as `name`
/// (which is what `main` compares against the entry).
///
/// Empty when the text never mentions `import.meta`: the engine only builds the object for a
/// module that reads it, and a module that does not should not pay for a function it never sees.
///
/// An error names a property that nothing here answers, as a load error. The text is parsed only
/// to decide that, and only when the scan found a name outside the set.
pub fn properties(
    source: &str,
    path: &str,
    name: &str,
    context: &Context,
) -> Result<Vec<(String, Meta)>, String> {
    let found = uses(source);
    if !found.any {
        return Ok(Vec::new());
    }
    let url = url_of(Path::new(path).to_str().unwrap_or(path));
    let mut out = Vec::with_capacity(PROPERTIES.len());
    for property in PROPERTIES {
        let value = match property {
            // Whether this module is the one the process started at. A module with no entry
            // recorded is not the main module: a realm built to run a test is nobody's entry.
            "main" => Some(Meta::Bool(context.main.as_deref() == Some(name))),
            "env" => Some(Meta::Env),
            "resolve" => Some(Meta::Resolve(url.clone())),
            "hot" => Some(Meta::Hot(crate::resolve::split_suffix(path).0.to_owned())),
            _ => text(property, &url).map(Meta::Text),
        };
        match value {
            Some(value) => out.push((property.to_owned(), value)),
            // A module whose path gives no answer for the path group: a use of one of those is
            // the same error as a name nobody implements, and an object without it otherwise.
            None if found.names.contains(&Some(property)) => {
                return Err(format!("{path}: {}", name_of(property)));
            }
            None => {}
        }
    }
    let unknown = found
        .names
        .iter()
        .any(|used| used.is_none_or(|used| !PROPERTIES.contains(&used)));
    if unknown && let Some(property) = unanswered(source, path) {
        return Err(format!("{path}: {}", name_of(&property)));
    }
    Ok(out)
}

/// The first `import.meta.<name>` the program really reads (not one in a string or a comment)
/// whose name is outside [`PROPERTIES`].
///
/// A file that does not parse has none: the engine will say what is wrong with it, with a
/// position, and that is a better message than this layer's.
fn unanswered(source: &str, path: &str) -> Option<String> {
    crate::compile::count_parse(path, "import.meta");
    let region = tsrs_core::arena::Region::new_scratch(65536);
    let _scope = region.enter();
    let file = tsrs_parser::parse_source_file(
        SourceFileParseOptions {
            file_name: "/input.tsx".into(),
            ..Default::default()
        },
        source,
        script_kind(path),
    );
    if file.diagnostics().iter().any(|d| d.code() != 1108) {
        return None;
    }
    let mut unknown = None;
    scan_meta(file.as_node(), &mut unknown);
    unknown
}

fn scan_meta(node: P<Node>, unknown: &mut Option<String>) {
    if unknown.is_some() {
        return;
    }
    if node.kind() == Kind::PropertyAccessExpression {
        let member = node.as_property_access_expression();
        if member.expression.kind() == Kind::MetaProperty {
            let meta = member.expression.as_meta_property();
            if meta.keyword_token == Kind::ImportKeyword && meta.name.text() == "meta" {
                let name = member.name.text();
                if !PROPERTIES.contains(&name) {
                    *unknown = Some(name.to_owned());
                }
                return;
            }
        }
    }
    node.for_each_child(&mut |child| {
        scan_meta(child, unknown);
        unknown.is_some()
    });
}

/// The path group, as text.
///
/// A remote module answers the same group from its URL: there is no path on disk for it, and the
/// URL is the identity the program wrote and the one its relative imports resolve against.
fn text(name: &str, url: &str) -> Option<String> {
    // 'dir' and 'dirname' are the same thing here; both are answered.
    if name != "url"
        && name != "path"
        && name != "filename"
        && name != "dir"
        && name != "dirname"
        && name != "file"
    {
        return None;
    }

    let (directory, file) = if crate::resolve::is_remote(url) {
        if url.starts_with("data:") {
            // A data URL has no path to take apart: its whole text is its name, and there is no
            // directory for a relative import to join against either.
            let text = if name == "url" { url } else { "" };
            return Some(text.to_owned());
        }
        // The URL one level up, which is what a relative import joins against and therefore the
        // only useful meaning of a directory for a remote module.
        let parsed = url::Url::parse(url).ok()?;
        let file = parsed
            .path()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned();
        let directory = parsed.join(".").ok()?.to_string();
        let directory = directory.trim_end_matches('/').to_owned();
        (directory, file)
    } else {
        let path = crate::paths::path_of_file_url(url)?;
        let directory = match path.rsplit_once('/') {
            Some((directory, _)) => directory,
            None => return None,
        };
        let file = path.rsplit('/').next().unwrap_or_default().to_owned();
        (directory.to_owned(), file)
    };

    let text = match name {
        "url" => url.to_owned(),
        "path" | "filename" => {
            if crate::resolve::is_remote(url) {
                // A remote module has no path; its URL is the closest honest answer, and saying
                // so beats handing back an empty string that looks like a real one.
                url.to_owned()
            } else {
                crate::paths::path_of_file_url(url)?.into_owned()
            }
        }
        "dir" | "dirname" => directory,
        "file" => file,
        _ => return None,
    };
    Some(text)
}

/// An object literal holding the whole environment.
///
/// Every key is quoted, because an environment variable may be named anything: `FOO-BAR` is a
/// legal name in a shell and not a legal identifier in JavaScript. A shallow object with no
/// prototype, so `env.toString` is undefined rather than a function nobody put there.
///
/// The three release flags are derived from NODE_ENV here rather than being separate reads:
/// PROD when NODE_ENV is exactly "production", DEV when it is anything else, MODE its value.
pub fn env_object(vars: &BTreeMap<String, String>) -> String {
    let mode = vars
        .get("NODE_ENV")
        .map(String::as_str)
        .unwrap_or("development");
    let production = mode == "production";
    let mut out = String::from("(() => { const e = Object.assign(Object.create(null), {");
    let mut first = true;
    for (key, value) in vars {
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str(&quote(key));
        out.push(':');
        out.push_str(&quote(value));
    }
    if !first {
        out.push(',');
    }
    out.push('"');
    out.push_str("PROD");
    out.push('"');
    out.push(':');
    out.push_str(if production { "true" } else { "false" });
    out.push_str(",\"DEV\":");
    out.push_str(if production { "false" } else { "true" });
    out.push_str(",\"MODE\":");
    out.push_str(&quote(mode));
    out.push_str("});");
    // Frozen, so a module cannot make another module's environment disagree with it by writing to
    // the object it happened to see first.
    out.push_str(" return Object.freeze(e); })()");
    out
}

fn name_of(name: &str) -> String {
    format!("import.meta.{name} is not implemented yet")
}

fn quote(text: &str) -> String {
    serde_json::to_string(text).expect("a path is valid JS string text")
}

/// `file://` for a path on disk. The path is already absolute: the loader only ever compiles a
/// module it has resolved, and resolution produces absolute paths.
pub fn url_of(path: &str) -> String {
    // A module loaded from a URL is already identified by one.
    if crate::resolve::is_remote(path) {
        return path.to_owned();
    }
    // Windows: a verbatim prefix (`\\?\`, `//?/`) is not part of the file's name, and backslashes
    // are slashes in a URL.
    let path = crate::paths::strip_verbatim(path).replace('\\', "/");
    if let Some(share) = path.strip_prefix("//") {
        // A UNC path names its server as the URL's host: `//server/share/x` is
        // `file://server/share/x`.
        format!("file://{share}")
    } else if path.starts_with('/') {
        format!("file://{path}")
    } else {
        // A drive path, `C:/a/b`, becomes `file:///C:/a/b`.
        format!("file:///{path}")
    }
}

/// How to read a module's own source when a name has to be checked.
///
/// It must be a module and not a script: `import.meta` is module syntax, and top-level `await`
/// -- which eta's scripts use everywhere -- is a syntax error in a script.
fn script_kind(path: &str) -> ScriptKind {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".tsx") {
        ScriptKind::TSX
    } else if lower.ends_with(".ts") || lower.ends_with(".mts") || lower.ends_with(".cts") {
        ScriptKind::TS
    } else if lower.ends_with(".jsx") {
        ScriptKind::JSX
    } else {
        ScriptKind::JS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(source: &str, path: &str, context: &Context) -> BTreeMap<String, Meta> {
        properties(source, path, path, context)
            .unwrap()
            .into_iter()
            .collect()
    }

    fn text_of(source: &str, path: &str, name: &str) -> Meta {
        of(source, path, &Context::default()).remove(name).unwrap()
    }

    fn t(text: &str) -> Meta {
        Meta::Text(text.to_owned())
    }

    #[test]
    fn url_of_a_windows_path() {
        assert_eq!(url_of("D:/a/eta/x.test.ts"), "file:///D:/a/eta/x.test.ts");
        assert_eq!(url_of(r"D:\a\eta\x.test.ts"), "file:///D:/a/eta/x.test.ts");
        assert_eq!(
            url_of("//?/D:/a/eta/x.test.ts"),
            "file:///D:/a/eta/x.test.ts"
        );
        assert_eq!(
            url_of(r"\\?\D:\a\eta\x.test.ts"),
            "file:///D:/a/eta/x.test.ts"
        );
        assert_eq!(
            url_of(r"\\?\UNC\server\share\x.ts"),
            "file://server/share/x.ts"
        );
        assert_eq!(url_of("//server/share/x.ts"), "file://server/share/x.ts");
    }

    #[test]
    fn url_of_a_posix_path() {
        assert_eq!(url_of("/a/b/c.ts"), "file:///a/b/c.ts");
        assert_eq!(
            url_of("https://example.com/x.ts"),
            "https://example.com/x.ts"
        );
    }

    #[test]
    fn url_is_the_file_itself() {
        assert_eq!(
            text_of("export const u = import.meta.url;", "/a/b/c.js", "url"),
            t("file:///a/b/c.js")
        );
    }

    #[test]
    fn the_path_group_is_answered() {
        let code = "const a = import.meta.dir, b = import.meta.file, c = import.meta.path;";
        let meta = of(code, "/a/b/c.js", &Context::default());
        assert_eq!(meta["dir"], t("/a/b"));
        assert_eq!(meta["dirname"], t("/a/b"));
        assert_eq!(meta["file"], t("c.js"));
        assert_eq!(meta["path"], t("/a/b/c.js"));
        assert_eq!(meta["filename"], t("/a/b/c.js"));
    }

    #[test]
    fn a_remote_module_answers_from_its_url() {
        // Same property names, a different basis: there is no file, so dir is one URL level up --
        // which is exactly what a relative import from that module joins against.
        let url = "https://unpkg.com/a/dist/es/x.js";
        assert_eq!(text("url", url).unwrap(), url);
        assert_eq!(text("dir", url).unwrap(), "https://unpkg.com/a/dist/es");
        assert_eq!(text("dirname", url).unwrap(), "https://unpkg.com/a/dist/es");
        assert_eq!(text("file", url).unwrap(), "x.js");
    }

    #[test]
    fn a_data_url_has_no_directory_to_report() {
        let url = "data:text/javascript,export const x = 1";
        assert_eq!(text("url", url).unwrap(), url);
        assert_eq!(text("dir", url).unwrap(), "");
    }

    #[test]
    fn a_module_that_never_mentions_it_is_left_alone() {
        assert!(
            properties(
                "export const x = 1;",
                "/a/b.js",
                "/a/b.js",
                &Context::default()
            )
            .unwrap()
            .is_empty()
        );
        // The word alone is not a use.
        assert!(
            properties(
                "const importer = 1; x.import.meta; metadata;",
                "/a/b.js",
                "/a/b.js",
                &Context::default()
            )
            .unwrap()
            .is_empty()
        );
    }

    #[test]
    fn the_main_flag_is_a_comparison_against_the_entry() {
        let context = Context {
            main: Some("/a/b.js".to_owned()),
            ..Context::default()
        };
        let source = "const m = import.meta.main;";
        assert_eq!(of(source, "/a/b.js", &context)["main"], Meta::Bool(true));
        // A module the program did not start at is not main, however close to the entry it is.
        assert_eq!(of(source, "/a/c.js", &context)["main"], Meta::Bool(false));
        // A realm with no entry recorded -- a test, an embedded realm -- is nobody's main.
        assert_eq!(
            of(source, "/a/b.js", &Context::default())["main"],
            Meta::Bool(false)
        );
    }

    #[test]
    fn env_and_resolve_are_the_realms_object_and_a_function_of_this_module() {
        let meta = of(
            "import.meta.env; import.meta.resolve('x');",
            "/a/b.js",
            &Context::default(),
        );
        assert_eq!(meta["env"], Meta::Env);
        assert_eq!(meta["resolve"], Meta::Resolve("file:///a/b.js".to_owned()));
    }

    #[test]
    fn the_environment_is_an_object_with_buns_release_flags() {
        let vars: BTreeMap<String, String> = [
            ("NODE_ENV".to_owned(), "production".to_owned()),
            ("A-B".to_owned(), "x\"y".to_owned()),
        ]
        .into_iter()
        .collect();
        let out = env_object(&vars);
        // Every key is quoted: an environment name is anything a shell allows, and A-B is not an
        // identifier in JavaScript.
        assert!(out.contains("\"A-B\":\"x\\\"y\""), "{out}");
        assert!(out.contains("\"PROD\":true"), "{out}");
        assert!(out.contains("\"DEV\":false"), "{out}");
        assert!(out.contains("\"MODE\":\"production\""), "{out}");
    }

    #[test]
    fn a_property_this_layer_cannot_answer_is_named() {
        let error = properties(
            "const m = import.meta.require;",
            "/a/b.js",
            "/a/b.js",
            &Context::default(),
        )
        .unwrap_err();
        assert!(error.contains("import.meta.require"), "{error}");
        // `resolve` is a function on the object now, so reading it without calling it is fine.
        assert!(
            properties(
                "const r = import.meta.resolve;",
                "/a/b.js",
                "/a/b.js",
                &Context::default()
            )
            .is_ok()
        );
    }

    #[test]
    fn a_name_in_a_string_or_a_comment_is_not_a_use() {
        let source = "// import.meta.require is not a thing\nconst s = 'import.meta.foo';\nexport const u = import.meta.url;";
        assert_eq!(text_of(source, "/a/b.js", "url"), t("file:///a/b.js"));
    }

    #[test]
    fn the_scan_reads_names_across_space_and_optional_chains() {
        assert_eq!(uses("import . meta\n  .url").names, vec![Some("url")]);
        assert_eq!(uses("import.meta?.env").names, vec![Some("env")]);
        let bare = uses("const m = import.meta;");
        assert!(bare.any && bare.names.is_empty());
    }

    #[test]
    fn a_known_name_needs_no_parse() {
        let before = crate::compile::oxc_parses();
        let source = "export const all = [import.meta.url, import.meta.dir, import.meta.dirname, \
                      import.meta.file, import.meta.path, import.meta.filename, import.meta.main, \
                      import.meta.env, import.meta.resolve('./x')];";
        properties(source, "/a/b.js", "/a/b.js", &Context::default()).unwrap();
        assert_eq!(crate::compile::oxc_parses(), before);
    }
}
