//! require(), end to end: a CommonJS file reached through an entry, as a server worker would.

mod common;

use common::{Client, start_file, tree};

fn answered(files: &[(&str, &str)]) -> String {
    let dir = tree(files);
    let server = start_file(&dir.join("app.ts"));
    let mut client = Client::to(&server);
    client.send("GET / HTTP/1.1\r\nHost: t\r\n\r\n");
    let (head, body) = client.response();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}{body}");
    body
}

fn app(body: &str) -> String {
    format!("export default {{ fetch() {{ return new Response(String({body})); }} }};\n")
}

#[test]
fn require_gives_module_exports_and_the_file_names() {
    let entry = "const lib = require('./lib.cjs');\nexport default { fetch() { return new Response(lib.name + '|' + lib.dir.endsWith('/') + '|' + lib.file.endsWith('lib.cjs')); } };\n";
    let body = answered(&[
        ("app.ts", entry),
        (
            "lib.cjs",
            "exports.name = 'lib';\nexports.dir = __dirname + '/';\nexports.file = __filename;\n",
        ),
    ]);
    assert_eq!(body, "lib|true|true");
}

#[test]
fn module_exports_can_be_replaced_and_the_top_level_can_return() {
    let body = answered(&[
        (
            "app.ts",
            &format!("const add = require('./add');\n{}", app("add(2, 3)")),
        ),
        (
            "add.js",
            "module.exports = function add(a, b) { return a + b; };\nreturn;\nmodule.exports = null;\n",
        ),
    ]);
    assert_eq!(body, "5");
}

#[test]
fn this_at_the_top_is_module_exports() {
    let body = answered(&[
        (
            "app.ts",
            &format!("const x = require('./x');\n{}", app("x.hello")),
        ),
        (
            "x.js",
            "this.hello = 'from this';\nconst y = typeof require + typeof module;\n",
        ),
    ]);
    assert_eq!(body, "from this");
}

#[test]
fn json_and_the_shipped_modules_are_required() {
    let body = answered(&[
        (
            "app.ts",
            &format!(
                "const data = require('./data.json');\nconst path = require('node:path');\n{}",
                app("data.list.length + path.posix.join('a', 'b')")
            ),
        ),
        ("data.json", "{ \"list\": [1, 2, 3] }"),
    ]);
    assert_eq!(body, "3a/b");
}

#[test]
fn a_directory_index_and_a_package_main_are_found() {
    let body = answered(&[
        (
            "app.ts",
            &format!(
                "const dir = require('./dir');\nconst pkg = require('pkg');\n{}",
                app("dir + pkg")
            ),
        ),
        ("dir/index.js", "module.exports = 'index';"),
        (
            "node_modules/pkg/package.json",
            "{ \"name\": \"pkg\", \"main\": \"lib/main.js\", \"exports\": { \".\": { \"import\": \"./esm.mjs\", \"require\": \"./lib/main.js\" } } }",
        ),
        ("node_modules/pkg/lib/main.js", "module.exports = '+cjs';"),
        ("node_modules/pkg/esm.mjs", "export default '+esm';"),
    ]);
    assert_eq!(body, "index+cjs");
}

#[test]
fn a_cycle_sees_the_exports_made_so_far() {
    let body = answered(&[
        (
            "app.ts",
            &format!(
                "const a = require('./a');\n{}",
                app("a.seen + '/' + a.done")
            ),
        ),
        (
            "a.js",
            "exports.early = 'e';\nconst b = require('./b');\nexports.seen = b.sawEarly;\nexports.done = true;\n",
        ),
        (
            "b.js",
            "const a = require('./a');\nexports.sawEarly = String(a.early);\n",
        ),
    ]);
    // a runs top-down before b does, so b sees the exports a set before require('./b').
    assert_eq!(body, "e/true");
}

#[test]
fn a_cycle_sees_replaced_constructor_export_before_require() {
    // Matches @mixmark-io/domino's DOMImplementation.js <-> Document.js cycle and a 3-node cycle
    // plus ESM named import across the cycle.
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import idx, { makeDoc } from './index.js';",
                "const doc = makeDoc(); expect(doc.tag).toBe('doc'); expect(doc.impl.kind).toBe('dom');\
                 expect(idx.tri()).toBe('a:b:c');",
            ),
        ),
        (
            "index.js",
            "var DOMImplementation = require('./DOMImplementation');\n\
             var Document = require('./Document');\n\
             var A = require('./tri_a');\n\
             exports.makeDoc = function () { return new Document(); };\n\
             exports.tri = function () { return A.value; };\n",
        ),
        (
            "DOMImplementation.js",
            "module.exports = DOMImplementation;\n\
             var Document = require('./Document');\n\
             function DOMImplementation() { this.kind = 'dom'; }\n\
             DOMImplementation.prototype.doc = function () { return new Document(); };\n",
        ),
        (
            "Document.js",
            "module.exports = Document;\n\
             var DOMImplementation = require('./DOMImplementation');\n\
             function Document() { this.tag = 'doc'; this.impl = new DOMImplementation(); }\n",
        ),
        (
            "tri_a.js",
            "exports.pre = 'a';\nvar b = require('./tri_b');\nexports.value = b.value;\n",
        ),
        (
            "tri_b.js",
            "exports.pre = 'b';\nvar c = require('./tri_c');\nexports.value = c.value;\n",
        ),
        (
            "tri_c.js",
            "var a = require('./tri_a');\nvar b = require('./tri_b');\nexports.value = a.pre + ':' + b.pre + ':c';\n",
        ),
    ]);
}

#[test]
fn an_esm_file_can_import_a_cjs_one() {
    let body = answered(&[
        (
            "app.ts",
            "import lib from './lib.cjs';\nexport default { fetch() { return new Response(lib.v); } };\n",
        ),
        ("lib.cjs", "module.exports = { v: 'default' };"),
    ]);
    assert_eq!(body, "default");
}

#[test]
fn a_named_import_of_a_cjs_file_finds_the_export() {
    let body = answered(&[
        (
            "app.ts",
            "import { name, kind } from './lib.cjs';\nexport default { fetch() { return new Response(name + '/' + kind); } };\n",
        ),
        ("lib.cjs", "exports.name = 'lib';\nexports.kind = 'cjs';\n"),
    ]);
    assert_eq!(body, "lib/cjs");
}

#[test]
fn a_named_import_of_a_cjs_object_module_exports_finds_the_keys() {
    let body = answered(&[
        (
            "app.ts",
            "import { a, b } from './lib.js';\nexport default { fetch() { return new Response(a + '+' + b); } };\n",
        ),
        ("lib.js", "module.exports = { a: '1', b: '2' };\n"),
    ]);
    assert_eq!(body, "1+2");
}

#[test]
fn a_name_the_file_does_not_export_is_still_a_compile_error() {
    let dir = tree(&[
        (
            "app.ts",
            "import { missing } from './lib.cjs';\nexport default { fetch() { return new Response('x'); } };\n",
        ),
        ("lib.cjs", "exports.present = 1;\n"),
    ]);
    let error = std::panic::catch_unwind(|| start_file(&dir.join("app.ts")));
    // Starting the file is what loads it: a missing name is a link error, not a request that fails.
    assert!(error.is_err(), "a missing named export should not start");
}

#[test]
fn a_computed_require_says_why_it_fails() {
    let body = answered(&[
        (
            "app.ts",
            "const name = './x';\nlet m = '';\ntry { require(name); } catch (e: any) { m = e.code + ':' + e.message.includes('static scan'); }\nexport default { fetch() { return new Response(m); } };\n",
        ),
        ("x.js", "module.exports = 1;"),
    ]);
    assert_eq!(body, "MODULE_NOT_FOUND:true");
}

#[test]
fn create_require_loads_a_cjs_file_json_and_a_package() {
    let entry = "import { createRequire } from 'node:module';\n\
        const require = createRequire(import.meta.url);\n\
        const lib = require('./lib.cjs');\n\
        const data = require('./data.json');\n\
        const pkg = require('pkg');\n\
        const esm = require('./esm.mjs');\n\
        const path = require('node:path');\n\
        export default { fetch() { return new Response([lib.name, lib.file.endsWith('lib.cjs'), data.list.length, pkg, esm.value, path.posix.join('a', 'b'), require.resolve('./lib.cjs').endsWith('/lib.cjs')].join('|')); } };\n";
    let body = answered(&[
        ("app.mjs", entry),
        ("app.ts", "export { default } from './app.mjs';\n"),
        (
            "lib.cjs",
            "exports.name = 'lib';\nexports.file = __filename;\n",
        ),
        ("data.json", "{ \"list\": [1, 2, 3] }"),
        ("esm.mjs", "export const value = 'esm';\n"),
        (
            "node_modules/pkg/package.json",
            "{ \"name\": \"pkg\", \"exports\": { \".\": { \"import\": \"./esm.mjs\", \"require\": \"./main.js\" } } }",
        ),
        ("node_modules/pkg/main.js", "module.exports = 'pkg-cjs';"),
        ("node_modules/pkg/esm.mjs", "export default 'pkg-esm';"),
    ]);
    assert_eq!(body, "lib|true|3|pkg-cjs|esm|a/b|true");
}

#[test]
fn create_require_works_under_any_name_and_with_a_url() {
    let entry = "import * as module from 'node:module';\n\
        const load = module.createRequire(new URL(import.meta.url));\n\
        const add = load('./add.js');\n\
        let missing = null;\n\
        try { load('./nowhere.js'); } catch (error) { missing = error.code; }\n\
        export default { fetch() { return new Response(add(2, 3) + '|' + missing); } };\n";
    let body = answered(&[
        ("app.ts", entry),
        ("add.js", "module.exports = (a, b) => a + b;\n"),
    ]);
    assert_eq!(body, "5|MODULE_NOT_FOUND");
}

/// The shapes rolldown writes a require in an ESM bundle with: bound once as `__require` from an
/// arrow called on the spot, or (used once) made and called in one expression -- and in a file
/// with a top-level `await`, which a bundle that inlines an `import()` has.
#[test]
fn create_require_in_rolldowns_shapes_and_beside_top_level_await() {
    let entry = "import { createRequire } from 'node:module';\n\
        var __require = /* @__PURE__ */ (() => createRequire(import.meta.url))();\n\
        const add = __require('./add.js');\n\
        const pkg = (/* @__PURE__ */ (() => createRequire(import.meta.url))())('pkg');\n\
        const viaFunction = (function () { return createRequire(import.meta.url); })()('./add.js');\n\
        await Promise.resolve();\n\
        let windowsOnly = 'not called';\n\
        if (process.platform === 'none') windowsOnly = createRequire(import.meta.url)('./throws.js');\n\
        export default { fetch() { return new Response(add(2, 3) + '|' + pkg + '|' + (viaFunction === add) + '|' + windowsOnly); } };\n";
    let body = answered(&[
        ("app.mjs", entry),
        ("app.ts", "export { default } from './app.mjs';\n"),
        ("add.js", "module.exports = (a, b) => a + b;\n"),
        // Only reached by a hand-written `createRequire(..)(..)` on a path never taken: it is not
        // loaded ahead of the call, so its throwing does not stop the program.
        (
            "throws.js",
            "throw new Error('loaded ahead of its call');\n",
        ),
        (
            "node_modules/pkg/package.json",
            "{ \"name\": \"pkg\", \"main\": \"main.js\" }",
        ),
        ("node_modules/pkg/main.js", "module.exports = 'pkg-cjs';"),
    ]);
    assert_eq!(body, "5|pkg-cjs|true|not called");
}

/// The `imports` of the package these fixtures share: an exact name, a pattern, conditions, and a
/// name that stands for another package.
const IMPORTS_MANIFEST: &str = r##"{
  "name": "app",
  "imports": {
    "#exact": "./src/exact.js",
    "#internal/*": "./src/internal/*.js",
    "#cond": { "import": "./src/cond.mjs", "require": "./src/cond.cjs" },
    "#dep": "dep",
    "#barred": null
  }
}"##;

fn imports_tree(app: &str) -> Vec<(&str, &str)> {
    vec![
        ("package.json", IMPORTS_MANIFEST),
        ("app.ts", app),
        ("src/exact.js", "export default 'exact';\n"),
        ("src/internal/a.js", "export default 'internal-a';\n"),
        ("src/internal/deep/b.js", "export default 'internal-b';\n"),
        ("src/cond.mjs", "export default 'cond-import';\n"),
        ("src/cond.cjs", "module.exports = 'cond-require';\n"),
        (
            "node_modules/dep/package.json",
            "{ \"name\": \"dep\", \"exports\": { \"import\": \"./esm.mjs\", \"require\": \"./main.cjs\" } }",
        ),
        ("node_modules/dep/esm.mjs", "export default 'dep-esm';\n"),
        ("node_modules/dep/main.cjs", "module.exports = 'dep-cjs';\n"),
        // A package inside node_modules reads its own imports, not the app's.
        (
            "node_modules/styled/package.json",
            "{ \"name\": \"styled\", \"type\": \"module\", \"exports\": \"./index.js\", \"imports\": { \"#exact\": \"./vendor/own.js\" } }",
        ),
        (
            "node_modules/styled/index.js",
            "import own from '#exact';\nexport default 'styled:' + own;\n",
        ),
        (
            "node_modules/styled/vendor/own.js",
            "export default 'own';\n",
        ),
    ]
}

#[test]
fn package_imports_resolve_from_an_esm_file() {
    let app = "import exact from '#exact';\n\
        import a from '#internal/a';\n\
        import b from '#internal/deep/b';\n\
        import cond from '#cond';\n\
        import dep from '#dep';\n\
        import styled from 'styled';\n\
        async function reason(name: string) {\n\
          try { await import(name); return ''; } catch (e: any) { return String(e.message ?? e); }\n\
        }\n\
        export default { async fetch() {\n\
          const missing = await reason('#nope');\n\
          const barred = await reason('#barred');\n\
          const out = [exact, a, b, cond, dep, styled,\n\
            missing.includes('ERR_PACKAGE_IMPORT_NOT_DEFINED') && !missing.includes('node_modules'),\n\
            barred.includes('ERR_PACKAGE_IMPORT_NOT_DEFINED')].join('|');\n\
          return new Response(out);\n\
        } };\n";
    let body = answered(&imports_tree(app));
    assert_eq!(
        body,
        "exact|internal-a|internal-b|cond-import|dep-esm|styled:own|true|true"
    );
}

#[test]
fn package_imports_resolve_from_require() {
    let app = "const cond = require('#cond');\n\
        const dep = require('#dep');\n\
        const a = require('#internal/a');\n\
        let missing = '';\n\
        try { require('#nope'); } catch (e: any) { missing = e.code + ':' + e.message.includes('ERR_PACKAGE_IMPORT_NOT_DEFINED'); }\n\
        const out = [cond, dep, a.default ?? a, missing].join('|');\n\
        export default { fetch() { return new Response(out); } };\n";
    let body = answered(&imports_tree(app));
    assert_eq!(
        body,
        "cond-require|dep-cjs|internal-a|MODULE_NOT_FOUND:true"
    );
}

#[test]
fn package_imports_resolve_through_create_require() {
    let app = "import { createRequire } from 'node:module';\n\
        const load = createRequire(import.meta.url);\n\
        const out = [load('#cond'), load('#dep')].join('|');\n\
        export default { fetch() { return new Response(out); } };\n";
    let body = answered(&imports_tree(app));
    assert_eq!(body, "cond-require|dep-cjs");
}

// Named imports of CommonJS files, run the way `xmas test` runs a file: each case is its own tree,
// and the test file asserts the values, so a name that links but reads undefined fails too.

fn tested(files: &[(&str, &str)]) {
    use libxmasrt::host::Host;
    use libxmasrt::testrun::{Options, run_file};
    let dir = tree(files);
    let result = run_file(
        &dir.join("a.test.mjs"),
        &Options::default(),
        Host::capture(),
    );
    assert!(result.error.is_none(), "{:?}", result.error);
    assert!(
        result.pass > 0 && result.fail == 0,
        "pass {} fail {}",
        result.pass,
        result.fail
    );
}

fn checks(imports: &str, assertions: &str) -> String {
    format!(
        "import {{ test, expect }} from 'xmas:test';\n{imports}\ntest('names', () => {{ {assertions} }});\n"
    )
}

#[test]
fn named_import_of_exports_dot_name() {
    tested(&[
        (
            "a.test.mjs",
            &checks("import { Foo } from './a.cjs';", "expect(Foo).toBe(1);"),
        ),
        ("a.cjs", "exports.Foo = 1;\n"),
    ]);
}

#[test]
fn named_import_of_a_define_property_getter() {
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { Foo, Bar } from './a.cjs';",
                "expect(Foo).toBe(7); expect(Bar).toBe(8);",
            ),
        ),
        (
            "a.cjs",
            "Object.defineProperty(exports, '__esModule', { value: true });\n\
             Object.defineProperty(exports, 'Foo', { enumerable: true, get() { return 7; } });\n\
             Object.defineProperty(module.exports, \"Bar\", { enumerable: true, get: function () { return 8; } });\n",
        ),
    ]);
}

#[test]
fn named_import_of_a_module_exports_object_literal() {
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { Baz, qux } from './a.cjs';",
                "expect(Baz).toBe(4); expect(qux()).toBe(5);",
            ),
        ),
        (
            "a.cjs",
            "function qux() { return 5; }\nmodule.exports = { Baz: 4, qux };\n",
        ),
    ]);
}

#[test]
fn named_import_through_module_exports_require() {
    tested(&[
        (
            "a.test.mjs",
            &checks("import { Bar } from './b.cjs';", "expect(Bar).toBe(2);"),
        ),
        ("a.cjs", "exports.Bar = 2;\n"),
        ("b.cjs", "module.exports = require('./a.cjs');\n"),
    ]);
}

#[test]
fn default_import_through_module_exports_require() {
    tested(&[
        (
            "a.test.mjs",
            &checks("import m from './b.cjs';", "expect(m.Bar).toBe(2);"),
        ),
        ("a.cjs", "exports.Bar = 2;\n"),
        ("b.cjs", "module.exports = require('./a.cjs');\n"),
    ]);
}

#[test]
fn namespace_import_through_module_exports_require_has_the_names() {
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import * as m from './b.cjs';",
                "expect(m.Bar).toBe(2); expect(m.default.Bar).toBe(2); expect(Object.keys(m)).toContain('Bar');",
            ),
        ),
        ("a.cjs", "exports.Bar = 2;\n"),
        ("b.cjs", "module.exports = require('./a.cjs');\n"),
    ]);
}

#[test]
fn named_import_through_a_node_env_switch_between_two_files() {
    // react's and react-reconciler's index.js: one build or the other. The two builds here export
    // different names, so both branches have to be read for either import to link; NODE_ENV is not
    // production in the test, so the development file is the one that ran.
    let index = "'use strict';\n\
                 if (process.env.NODE_ENV === 'production') {\n  module.exports = require('./cjs/pkg.production.js');\n} else {\n  module.exports = require('./cjs/pkg.development.js');\n}\n";
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { DefaultEventPriority, onlyInDevelopment, onlyInProduction } from 'pkg';\nimport * as ns from 'pkg';",
                "expect(DefaultEventPriority).toBe(32); expect(onlyInDevelopment).toBe('dev');\
                 expect(onlyInProduction).toBe(undefined); expect(ns.DefaultEventPriority).toBe(32);",
            ),
        ),
        (
            "node_modules/pkg/package.json",
            "{ \"name\": \"pkg\", \"main\": \"index.js\" }",
        ),
        ("node_modules/pkg/index.js", index),
        (
            "node_modules/pkg/cjs/pkg.development.js",
            "'use strict';\n'production' !== process.env.NODE_ENV && ((exports.DefaultEventPriority = 32), (exports.onlyInDevelopment = 'dev'));\n",
        ),
        (
            "node_modules/pkg/cjs/pkg.production.js",
            "'use strict';\nexports.DefaultEventPriority = 32;\nexports.onlyInProduction = 'prod';\n",
        ),
    ]);
}

#[test]
fn named_import_through_a_ternary_and_a_required_local() {
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { one, two } from './b.cjs';\nimport { three } from './c.cjs';",
                "expect(one).toBe(1); expect(two).toBe(undefined); expect(three).toBe(3);",
            ),
        ),
        ("one.cjs", "exports.one = 1;\n"),
        ("two.cjs", "exports.two = 2;\n"),
        ("three.cjs", "exports.three = 3;\n"),
        (
            "b.cjs",
            "module.exports = typeof process === 'object' ? require('./one.cjs') : require('./two.cjs');\n",
        ),
        (
            "c.cjs",
            "const impl = require('./three.cjs');\nmodule.exports = impl;\n",
        ),
    ]);
}

#[test]
fn named_import_of_object_assign_and_babel_and_esbuild_reexports() {
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { inner, extra } from './assign.cjs';\nimport { inner as viaBabel } from './babel.cjs';\nimport { answer } from './esbuild.cjs';",
                "expect(inner).toBe('in'); expect(extra).toBe(1); expect(viaBabel).toBe('in'); expect(answer).toBe(42);",
            ),
        ),
        ("inner.cjs", "exports.inner = 'in';\n"),
        (
            "assign.cjs",
            "Object.assign(exports, require('./inner.cjs'), { extra: 1 });\n",
        ),
        (
            "babel.cjs",
            "'use strict';\nObject.defineProperty(exports, '__esModule', { value: true });\nvar _inner = require('./inner.cjs');\n\
             Object.keys(_inner).forEach(function (key) {\n  if (key === 'default' || key === '__esModule') return;\n  if (key in exports && exports[key] === _inner[key]) return;\n  Object.defineProperty(exports, key, { enumerable: true, get: function () { return _inner[key]; } });\n});\n",
        ),
        (
            "esbuild.cjs",
            "var __defProp = Object.defineProperty;\nvar __export = (target, all) => { for (var name in all) __defProp(target, name, { get: all[name], enumerable: true }); };\n\
             var __toCommonJS = (mod) => { const out = __defProp({}, '__esModule', { value: true }); for (const k of Object.keys(mod)) __defProp(out, k, { get: () => mod[k], enumerable: true }); return out; };\n\
             var src_exports = {};\n__export(src_exports, { answer: () => answer });\nmodule.exports = __toCommonJS(src_exports);\nconst answer = 42;\n",
        ),
    ]);
}

#[test]
fn a_file_the_scan_cannot_read_falls_back_to_its_module_exports() {
    // `module.exports = build()` names nothing a scan can see: the import reads what the file made.
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { made, alsoMade } from './opaque.cjs';\nimport * as ns from './opaque.cjs';\nimport def from './opaque.cjs';\nexport { made as reexported } from './opaque.cjs';",
                "expect(made).toBe('m'); expect(alsoMade).toBe(2); expect(ns.made).toBe('m'); expect(ns.default).toBe(def);\
                 expect(Object.prototype.toString.call(ns)).toBe('[object Module]'); expect(def.made).toBe('m');",
            ),
        ),
        (
            "opaque.cjs",
            "function build() { const out = {}; for (const [k, v] of [['made', 'm'], ['alsoMade', 2]]) out[k] = v; return out; }\nmodule.exports = build();\n",
        ),
    ]);
}

#[test]
fn computed_exports_assignments_fall_back_too() {
    tested(&[
        (
            "a.test.mjs",
            &checks(
                "import { x, y } from './loop.cjs';",
                "expect(x).toBe('x'); expect(y).toBe('y');",
            ),
        ),
        (
            "loop.cjs",
            "for (const name of ['x', 'y']) exports[name] = name;\n",
        ),
    ]);
}
