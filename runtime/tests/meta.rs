//! import.meta, from a module on disk all the way to an answer a request can read.
//!
//! The loader hands the properties to the engine beside the source (crate::meta), so what these
//! check is that the value is the right one, and that reaching it left the code as it was.

mod common;

use common::{Client, start_file, tree};

const REQUEST: &str = "GET / HTTP/1.1\r\nHost: t\r\n\r\n";

fn answered_files(files: &[(&str, &str)]) -> String {
    let dir = tree(files);
    let server = start_file(&dir.join("app.ts"));
    let mut client = Client::to(&server);
    client.send(REQUEST);
    let (head, body) = client.response();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}{body}");
    body
}

fn answered(source: &str) -> String {
    answered_files(&[("app.ts", source)])
}

/// A module whose fetch returns whatever the expression evaluates to.
fn app(expression: &str) -> String {
    format!("export default {{ fetch() {{ return new Response(String({expression})); }} }};\n")
}

/// Top-level await used to cost a module its import.meta: the source was parsed as a script,
/// where await is a syntax error, so the tree was unusable and the rewrite was skipped. Every
/// script in eta awaits at the top level, which made this the common case rather than an edge.
#[test]
fn a_module_with_top_level_await_still_knows_its_url() {
    let body = answered(
        "const name = await Promise.resolve('a');\n\
         export default { fetch() { return new Response(import.meta.url + ':' + name); } };\n",
    );
    assert!(body.starts_with("file://"), "{body}");
    assert!(body.ends_with("app.ts:a"), "{body}");
}

#[test]
fn a_module_knows_whether_it_is_the_entry() {
    let source = format!(
        "import {{ fromDep }} from './dep.ts';\n{}",
        app("[import.meta.main, fromDep].join()")
    );
    let body = answered_files(&[
        ("app.ts", &source),
        ("dep.ts", "export const fromDep = import.meta.main;\n"),
    ]);
    // The entry is main; the module it imports, evaluated as part of the same run, is not.
    assert_eq!(body, "true,false");
}

#[test]
fn the_environment_is_readable_as_an_object() {
    // Whatever the process was started with, these two are always present and always agree.
    assert_eq!(
        answered(&app(
            "[typeof import.meta.env, typeof import.meta.env.PROD].join()"
        )),
        "object,boolean"
    );
}

#[test]
fn the_release_flags_follow_node_env() {
    // DEV and PROD partition the same value; MODE is that value. All three come from NODE_ENV, so a
    // realm started without one is a development realm.
    assert_eq!(
        answered(&app(
            "[import.meta.env.DEV, import.meta.env.PROD, import.meta.env.MODE].join()"
        )),
        "true,false,development"
    );
}

#[test]
fn the_environment_has_no_prototype_and_cannot_be_written() {
    // A program that writes to it would otherwise make every other module disagree with it.
    let source = format!(
        "const before = import.meta.env.PROD;\ntry {{ import.meta.env.PROD = !before; }} catch {{}}\n{}",
        app("[import.meta.env.PROD === before, typeof import.meta.env.toString].join()")
    );
    assert_eq!(answered(&source), "true,undefined");
}

#[test]
fn a_property_nothing_implements_stops_the_build() {
    // Silently answering undefined would be a program that runs and does the wrong thing later.
    let dir = tree(&[("app.ts", "export const r = import.meta.require;\n")]);
    let error = libxmasrt::entry::serve_app("127.0.0.1:0", 1, &dir.join("app.ts"))
        .err()
        .expect("an unimplemented property is a compile error");
    assert!(error.contains("import.meta.require"), "{error}");
}

#[test]
fn import_meta_is_an_object_that_can_be_passed_around() {
    // The engine holds the values now, so `import.meta` is a real object rather than a spelling
    // the compiler had to find written out in full.
    let source = format!(
        "const m = import.meta;\n{}",
        app("[typeof m, m.url === import.meta.url, Object.getPrototypeOf(m)].join()")
    );
    assert_eq!(answered(&source), "object,true,");
}

#[test]
fn resolve_is_a_function_of_the_module_that_asks() {
    let source = format!(
        "const r = import.meta.resolve;\n{}",
        app(
            "[typeof r, r('./dep.js') === import.meta.resolve('./dep.js'), r('./dep.js').endsWith('/dep.js')].join()"
        )
    );
    let body = answered_files(&[("app.ts", &source), ("dep.js", "export {};\n")]);
    assert_eq!(body, "function,true,true");
}

#[test]
fn every_module_reads_the_same_environment_object() {
    let source = format!(
        "import {{ env }} from './dep.js';\n{}",
        app("env === import.meta.env")
    );
    let body = answered_files(&[
        ("app.ts", &source),
        ("dep.js", "export const env = import.meta.env;\n"),
    ]);
    assert_eq!(body, "true");
}

/// A plain ES module goes to the engine as it was read: no transpile, no CommonJS scan, and no
/// parse to find its `import.meta` -- every property it reads is one the loader hands over.
#[test]
fn a_plain_javascript_module_is_never_parsed_by_oxc() {
    use libxmasrt::testkit::Harness;
    let dir = tree(&[
        (
            "main.js",
            "import { two } from './two.js';\n\
             import { readFileSync } from 'node:fs';\n\
             export const all = [import.meta.url, import.meta.dir, import.meta.dirname, import.meta.file,\n\
               import.meta.path, import.meta.filename, import.meta.main, typeof import.meta.env,\n\
               import.meta.resolve('./two.js'), two, typeof readFileSync].join('|');\n",
        ),
        ("two.js", "export const two = 2;\n"),
    ]);
    let mut h = Harness::with_modules();
    let before = libxmasrt::compile::oxc_parses();
    let namespace = h.import_file(dir.join("main.js")).expect("loads");
    assert_eq!(libxmasrt::compile::oxc_parses() - before, 0);
    let all = h.property(&namespace, "all").expect("all");
    let all = libxmasrt::testkit::text_of(&all).expect("a string");
    let parts: Vec<&str> = all.split('|').collect();
    assert!(
        parts[0].starts_with("file://") && parts[0].ends_with("/main.js"),
        "{all}"
    );
    assert!(parts[3] == "main.js" && parts[6] == "true", "{all}");
    assert!(
        parts[8].ends_with("/two.js") && parts[9] == "2" && parts[10] == "function",
        "{all}"
    );
}

#[test]
fn a_name_nothing_implements_in_a_comment_is_not_an_error() {
    let body = answered(&format!(
        "// import.meta.require is not offered here\n{}",
        app("import.meta.file")
    ));
    assert_eq!(body, "app.ts");
}
