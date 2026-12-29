//! `xmas bundle` end to end, through the built binary: what stays an import under each
//! `--packages` mode and its overrides, the shapes of the output (`--split`, `--outfile`,
//! `--minify`, `--define`, `--clean`, `--format`, `--sourcemap`), and that the output runs.
//!
//! Only the builds with the bundler have the command (`--features compile`, which `standalone`
//! turns on).
#![cfg(feature = "compile")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

fn xmas() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xmas"))
}

fn text(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).replace('\r', ""),
        String::from_utf8_lossy(&output.stderr).replace('\r', ""),
    )
}

/// A fresh directory of its own for one test.
fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xmas-bundle-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    xmas_runtime::paths::canonicalize(&dir).unwrap()
}

fn write(root: &Path, rel: &str, contents: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

/// An ESM package `name` in `node_modules` under `root`, exporting `export const <export> = <value>`.
fn package(root: &Path, name: &str, export: &str, value: &str) {
    let dir = format!("node_modules/{name}");
    write(root, &format!("{dir}/package.json"), &format!(r#"{{"name":"{name}","version":"1.0.0","type":"module","main":"index.js"}}"#));
    write(root, &format!("{dir}/index.js"), &format!("export const {export} = {value:?};\n"));
}

/// The app every `--packages` test bundles: one package of each kind it can meet.
fn app(root: &Path) {
    write(
        root,
        "package.json",
        r#"{
  "name": "app", "type": "module",
  "dependencies": { "dep-a": "1.0.0", "both-c": "1.0.0", "@ws/lib": "workspace:*", "cjs-e": "1.0.0" },
  "peerDependencies": { "peer-d": "1.0.0" },
  "optionalDependencies": { "opt-f": "1.0.0" },
  "devDependencies": { "dev-b": "1.0.0", "both-c": "1.0.0", "outer": "1.0.0" }
}"#,
    );
    package(root, "dep-a", "a", "a1");
    write(root, "node_modules/dep-a/sub/x.js", "export const x = 'x1';\n");
    package(root, "dev-b", "b", "b1");
    package(root, "both-c", "c", "c1");
    package(root, "peer-d", "d", "d1");
    package(root, "opt-f", "f", "f1");
    package(root, "@ws/lib", "w", "w1");
    // A CommonJS dependency, required from the ESM entry: in an ESM bundle that is rolldown's
    // `__require`, made by `createRequire(import.meta.url)` inside an arrow called on the spot.
    write(root, "node_modules/cjs-e/package.json", r#"{"name":"cjs-e","version":"1.0.0","main":"index.js"}"#);
    write(root, "node_modules/cjs-e/index.js", "exports.e = 'e1';\n");
    // A dev dependency with its own, other version of dep-a: it is bundled, so its dep-a must be
    // its own too, even in `deps` mode where the app's dep-a stays an import.
    write(root, "node_modules/outer/package.json", r#"{"name":"outer","version":"1.0.0","type":"module","main":"index.js"}"#);
    write(root, "node_modules/outer/index.js", "import { a } from 'dep-a';\nexport const o = 'o+' + a;\n");
    write(root, "node_modules/outer/node_modules/dep-a/package.json", r#"{"name":"dep-a","version":"2.0.0","type":"module","main":"index.js"}"#);
    write(root, "node_modules/outer/node_modules/dep-a/index.js", "export const a = 'a2';\n");
    write(
        root,
        "src/main.ts",
        r#"import { a } from "dep-a";
import { x } from "dep-a/sub/x.js";
import { b } from "dev-b";
import { c } from "both-c";
import { d } from "peer-d";
import { f } from "opt-f";
import { w } from "@ws/lib";
import { o } from "outer";
import { readFileSync } from "node:fs";
import { join } from "path";
const { e } = require("cjs-e");
const lazy: { value: number } = await import("./lazy.ts");
console.log([a, x, b, c, d, e, f, w, o, lazy.value, typeof readFileSync, typeof join].join(" "));
"#,
    );
    write(root, "src/lazy.ts", "export const value: number = 42;\n");
}

const APP_OUTPUT: &str = "a1 x1 b1 c1 d1 e1 f1 w1 o+a2 42 function function\n";

/// `xmas bundle <args>` in `root`; panics with the output when it fails.
fn bundle(root: &Path, args: &[&str]) -> String {
    let output = xmas().arg("bundle").args(args).current_dir(root).output().unwrap();
    let (stdout, stderr) = text(&output);
    assert!(output.status.success(), "xmas bundle {args:?} failed:\n{stdout}\n{stderr}");
    format!("{stdout}{stderr}")
}

fn run(root: &Path, file: &str) -> String {
    let output = xmas().arg(file).current_dir(root).output().unwrap();
    let (stdout, stderr) = text(&output);
    assert!(output.status.success(), "xmas {file} failed:\n{stdout}\n{stderr}");
    stdout
}

fn read(root: &Path, rel: &str) -> String {
    std::fs::read_to_string(root.join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Whether the bundle keeps `specifier` as a static import, a `require` or an `import()`.
fn imports(code: &str, specifier: &str) -> bool {
    [format!("from \"{specifier}\""), format!("require(\"{specifier}\")"), format!("import(\"{specifier}\")")]
        .iter()
        .any(|form| code.contains(form.as_str()))
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn packages_bundle_puts_every_package_inside() {
    let root = scratch("pkg-bundle");
    app(&root);
    bundle(&root, &["src/main.ts"]);
    let code = read(&root, "dist/main.js");
    for package in ["dep-a", "dep-a/sub/x.js", "dev-b", "both-c", "peer-d", "opt-f", "@ws/lib", "outer", "cjs-e"] {
        assert!(!imports(&code, package), "{package} should be inside the bundle");
    }
    assert!(imports(&code, "node:fs") && imports(&code, "path"), "builtins stay imports");
    assert_eq!(files(&root.join("dist")), ["main.js"]);
    // Nothing next to it: the bundle runs from anywhere.
    std::fs::rename(root.join("dist/main.js"), std::env::temp_dir().join(format!("xmas-bundle-moved-{}.js", std::process::id()))).unwrap();
    let moved = std::env::temp_dir().join(format!("xmas-bundle-moved-{}.js", std::process::id()));
    assert_eq!(run(&root, moved.to_str().unwrap()), APP_OUTPUT);
    std::fs::remove_file(moved).ok();
}

#[test]
fn packages_deps_keeps_what_package_json_installs() {
    let root = scratch("pkg-deps");
    app(&root);
    bundle(&root, &["src/main.ts", "--packages", "deps"]);
    let code = read(&root, "dist/main.js");
    // dependencies, peerDependencies, optionalDependencies, a subpath of one, and a name in both
    // dependencies and devDependencies stay imports.
    for package in ["dep-a", "dep-a/sub/x.js", "both-c", "peer-d", "opt-f", "cjs-e"] {
        assert!(imports(&code, package), "{package} should stay an import");
    }
    // devDependencies and workspace packages go inside.
    for package in ["dev-b", "outer", "@ws/lib"] {
        assert!(!imports(&code, package), "{package} should be inside the bundle");
    }
    // outer's own dep-a (version 2) went inside with it: `o+a2`, not the app's `a1`.
    assert_eq!(run(&root, "dist/main.js"), APP_OUTPUT);
}

#[test]
fn external_workspace_keeps_workspace_packages_as_imports() {
    let root = scratch("pkg-ws");
    app(&root);
    bundle(&root, &["src/main.ts", "--packages", "deps", "--external-workspace"]);
    let code = read(&root, "dist/main.js");
    assert!(imports(&code, "@ws/lib"));
    assert_eq!(run(&root, "dist/main.js"), APP_OUTPUT);
}

/// A workspace member asked for as `*` and linked in from the sources, the way bun and npm lay
/// out a workspace: bundled in `deps` mode, like `workspace:*`.
#[cfg(unix)]
#[test]
fn a_linked_workspace_member_is_bundled_in_deps_mode() {
    let root = scratch("pkg-link");
    write(&root, "package.json", r#"{"name":"app","type":"module","dependencies":{"@ws/linked":"*","dep-a":"1.0.0"}}"#);
    package(&root, "dep-a", "a", "a1");
    write(&root, "packages/linked/package.json", r#"{"name":"@ws/linked","type":"module","main":"index.ts"}"#);
    write(&root, "packages/linked/index.ts", "export const l: string = 'l1';\n");
    std::fs::create_dir_all(root.join("node_modules/@ws")).unwrap();
    std::os::unix::fs::symlink("../../packages/linked", root.join("node_modules/@ws/linked")).unwrap();
    write(&root, "main.ts", "import { l } from '@ws/linked';\nimport { a } from 'dep-a';\nconsole.log(l, a);\n");
    bundle(&root, &["main.ts", "--packages", "deps"]);
    let code = read(&root, "dist/main.js");
    assert!(!imports(&code, "@ws/linked") && imports(&code, "dep-a"));
    assert_eq!(run(&root, "dist/main.js"), "l1 a1\n");
}

#[test]
fn packages_external_keeps_every_package() {
    let root = scratch("pkg-external");
    app(&root);
    bundle(&root, &["src/main.ts", "--packages", "external"]);
    let code = read(&root, "dist/main.js");
    for package in ["dep-a", "dep-a/sub/x.js", "dev-b", "both-c", "peer-d", "opt-f", "@ws/lib", "outer", "cjs-e"] {
        assert!(imports(&code, package), "{package} should stay an import");
    }
    // The program's own files still go inside.
    assert!(!code.contains("./lazy"));
    assert_eq!(run(&root, "dist/main.js"), APP_OUTPUT);
}

#[test]
fn external_and_no_external_win_over_packages() {
    let root = scratch("overrides");
    app(&root);
    // --external over bundle: the name and its subpaths; a glob.
    bundle(&root, &["src/main.ts", "--external", "dep-a", "--external", "@ws/*", "-o", "one"]);
    let code = read(&root, "one/main.js");
    assert!(imports(&code, "dep-a") && imports(&code, "dep-a/sub/x.js") && imports(&code, "@ws/lib"));
    assert!(!imports(&code, "dev-b") && !imports(&code, "both-c"));
    // A pattern names a specifier wherever it is written: outer's own `dep-a` is the app's now.
    assert_eq!(run(&root, "one/main.js"), APP_OUTPUT.replace("o+a2", "o+a1"));

    // --no-external over external, and over a matching --external.
    bundle(&root, &["src/main.ts", "--packages", "external", "--no-external", "dev-b", "--external", "dep-a", "--no-external", "dep-a/sub/x.js", "-o", "two"]);
    let code = read(&root, "two/main.js");
    assert!(!imports(&code, "dev-b") && !imports(&code, "dep-a/sub/x.js"));
    assert!(imports(&code, "dep-a") && imports(&code, "both-c"));

    // --no-external over deps.
    bundle(&root, &["src/main.ts", "--packages", "deps", "--no-external", "both-c", "-o", "three"]);
    let code = read(&root, "three/main.js");
    assert!(!imports(&code, "both-c") && imports(&code, "dep-a"));
    assert_eq!(run(&root, "three/main.js"), APP_OUTPUT);
}

/// Regression: the externals used to be the strings "node:*" and "xmas:*", which rolldown matched
/// exactly, so `xmas:ffi` was looked for on disk and the bundle failed.
#[test]
fn builtin_modules_always_stay_imports() {
    let root = scratch("builtins");
    write(
        &root,
        "main.ts",
        r#"import { dlopen } from "xmas:ffi";
import { Database } from "bun:sqlite";
import { readFileSync } from "node:fs";
import { readFile } from "fs/promises";
import os from "os";
import { connect } from "cloudflare:sockets";
console.log(typeof dlopen, typeof Database, typeof readFileSync, typeof readFile, typeof os, typeof connect);
"#,
    );
    for mode in ["bundle", "deps", "external"] {
        let out = format!("out-{mode}");
        write(&root, "package.json", r#"{"name":"b","type":"module"}"#);
        bundle(&root, &["main.ts", "--packages", mode, "-o", &out, "--no-external", "xmas:ffi"]);
        let code = read(&root, &format!("{out}/main.js"));
        for builtin in ["xmas:ffi", "bun:sqlite", "node:fs", "fs/promises", "os", "cloudflare:sockets"] {
            assert!(imports(&code, builtin), "{mode}: {builtin} should stay an import");
        }
    }
}

#[test]
fn one_entry_is_one_file_and_split_makes_chunks() {
    let root = scratch("split");
    app(&root);
    bundle(&root, &["src/main.ts", "-o", "single"]);
    assert_eq!(files(&root.join("single")), ["main.js"]);
    assert!(!read(&root, "single/main.js").contains("import(\"./"));

    bundle(&root, &["src/main.ts", "--split", "-o", "split"]);
    let names = files(&root.join("split"));
    assert!(names.len() > 1 && names.contains(&"main.js".to_owned()), "{names:?}");
    assert_eq!(run(&root, "split/main.js"), APP_OUTPUT);

    // Several entries split by default, and each is named after its file.
    write(&root, "src/other.ts", "const lazy = await import('./lazy.ts');\nconsole.log('other', lazy.value);\n");
    bundle(&root, &["src/main.ts", "src/other.ts", "-o", "multi"]);
    let names = files(&root.join("multi"));
    assert!(names.contains(&"main.js".to_owned()) && names.contains(&"other.js".to_owned()) && names.len() > 2, "{names:?}");
    assert_eq!(run(&root, "multi/other.js"), "other 42\n");

    // --no-split cannot take several entries, and says why.
    let output = xmas().args(["bundle", "src/main.ts", "src/other.ts", "--no-split"]).current_dir(&root).output().unwrap();
    let (_, stderr) = text(&output);
    assert!(!output.status.success());
    assert!(stderr.contains("--no-split takes one entry"), "{stderr}");
}

#[test]
fn outfile_writes_exactly_that_file() {
    let root = scratch("outfile");
    app(&root);
    bundle(&root, &["src/main.ts", "--outfile", "build/app.mjs"]);
    assert_eq!(files(&root.join("build")), ["app.mjs"]);
    assert_eq!(run(&root, "build/app.mjs"), APP_OUTPUT);
}

#[test]
fn minify_is_off_by_default_and_dead_code_goes_either_way() {
    let root = scratch("minify");
    write(
        &root,
        "main.ts",
        "function neverCalledAnywhere() { return 'DEAD'; }\nfunction greetTheReader(name: string) { return 'hello ' + name; }\nconsole.log(greetTheReader('you'));\n",
    );
    bundle(&root, &["main.ts", "-o", "plain"]);
    let plain = read(&root, "plain/main.js");
    assert!(plain.contains("greetTheReader") && !plain.contains("DEAD"), "{plain}");
    assert!(plain.lines().count() > 2);
    bundle(&root, &["main.ts", "-o", "min", "--minify"]);
    let min = read(&root, "min/main.js");
    assert!(!min.contains("greetTheReader") && min.len() < plain.len(), "{min}");
    assert_eq!(run(&root, "min/main.js"), "hello you\n");
}

#[test]
fn define_replaces_expressions() {
    let root = scratch("define");
    write(&root, "main.ts", "if (DEBUG) console.log('debug'); console.log(process.env.MODE, VERSION);\n");
    bundle(&root, &["main.ts", "--define", "DEBUG=false", "--define", "process.env.MODE=\"prod\"", "--define", "VERSION=3"]);
    let code = read(&root, "dist/main.js");
    assert!(!code.contains("debug") && !code.contains("DEBUG"), "{code}");
    assert_eq!(run(&root, "dist/main.js"), "prod 3\n");

    let output = xmas().args(["bundle", "main.ts", "--define", "NOEQUALS"]).current_dir(&root).output().unwrap();
    assert!(!output.status.success());
    assert!(text(&output).1.contains("expected KEY=VALUE"));
}

#[test]
fn clean_empties_the_output_directory_first() {
    let root = scratch("clean");
    write(&root, "main.ts", "console.log('fresh');\n");
    write(&root, "dist/stale.js", "old\n");
    bundle(&root, &["main.ts"]);
    assert_eq!(files(&root.join("dist")), ["main.js", "stale.js"]);
    bundle(&root, &["main.ts", "--clean"]);
    assert_eq!(files(&root.join("dist")), ["main.js"]);

    // It will not empty the directory it is run in, or one an entry lives in.
    for out in [".", ".."] {
        let output = xmas().args(["bundle", "main.ts", "--clean", "-o", out]).current_dir(&root).output().unwrap();
        assert!(!output.status.success());
        assert!(text(&output).1.contains("--clean would empty"), "{out}");
    }
    write(&root, "src/entry.ts", "console.log(1);\n");
    let output = xmas().args(["bundle", "src/entry.ts", "--clean", "-o", "src"]).current_dir(&root).output().unwrap();
    assert!(!output.status.success());
    assert!(root.join("src/entry.ts").exists());
}

#[test]
fn cjs_format_and_source_maps() {
    let root = scratch("format");
    write(&root, "main.ts", "import { join } from 'node:path';\nconst add = (a: number, b: number): number => a + b;\nconsole.log(add(1, 2), typeof join);\n");
    bundle(&root, &["main.ts", "--format", "cjs", "-o", "cjs"]);
    let code = read(&root, "cjs/main.cjs");
    assert!(code.contains("require(\"node:path\")"), "{code}");
    assert_eq!(run(&root, "cjs/main.cjs"), "3 function\n");

    bundle(&root, &["main.ts", "--sourcemap", "-o", "linked"]);
    assert_eq!(files(&root.join("linked")), ["main.js", "main.js.map"]);
    assert!(read(&root, "linked/main.js").contains("//# sourceMappingURL=main.js.map"));
    assert!(read(&root, "linked/main.js.map").contains("main.ts"));
    bundle(&root, &["main.ts", "--sourcemap", "inline", "-o", "inline"]);
    assert_eq!(files(&root.join("inline")), ["main.js"]);
    assert!(read(&root, "inline/main.js").contains("sourceMappingURL=data:application/json"));
    bundle(&root, &["main.ts", "--sourcemap", "hidden", "-o", "hidden"]);
    assert_eq!(files(&root.join("hidden")), ["main.js", "main.js.map"]);
    assert!(!read(&root, "hidden/main.js").contains("sourceMappingURL"));
}

/// Regression: rolldown requires an external CommonJS package in an ESM bundle through
/// `var __require = (() => createRequire(import.meta.url))()`, which the runtime's static scan
/// of createRequire did not recognise (MODULE_NOT_FOUND); and a file with a top-level `await` was
/// not scanned at all.
#[test]
fn an_external_cjs_package_loads_through_rolldowns_require() {
    let root = scratch("cjs-ext");
    write(&root, "package.json", r#"{"name":"app","type":"module","dependencies":{"cjs-e":"1.0.0"}}"#);
    write(&root, "node_modules/cjs-e/package.json", r#"{"name":"cjs-e","version":"1.0.0","main":"index.js"}"#);
    write(&root, "node_modules/cjs-e/index.js", "exports.hello = (n) => 'hello ' + n;\n");
    write(&root, "main.ts", "const { hello } = require('cjs-e');\nawait Promise.resolve();\nconsole.log(hello('cjs'));\n");
    bundle(&root, &["main.ts", "--packages", "deps"]);
    let code = read(&root, "dist/main.js");
    // Used once, rolldown calls the require where it is made; used twice, it binds it to __require.
    assert!(code.contains("createRequire(import.meta.url))()"), "{code}");
    assert_eq!(run(&root, "dist/main.js"), "hello cjs\n");
    write(&root, "main.ts", "const { hello } = require('cjs-e');\nconst again = require('cjs-e');\nawait Promise.resolve();\nconsole.log(hello('cjs'), again === require('cjs-e'));\n");
    bundle(&root, &["main.ts", "--packages", "deps"]);
    let code = read(&root, "dist/main.js");
    assert!(code.contains("__require(\"cjs-e\")"), "{code}");
    assert_eq!(run(&root, "dist/main.js"), "hello cjs true\n");
}

/// A node module the runtime does not ship, reached only behind an `import()` or a guarded
/// `require`, does not stop a single-file bundle at its start: it fails where the sources would.
/// The same goes for a name a shipped module lacks.
#[test]
fn what_the_runtime_lacks_fails_where_the_sources_would() {
    let root = scratch("missing");
    write(&root, "h2.ts", "import http2 from 'node:http2';\nexport const connect = () => http2.connect('x');\n");
    write(&root, "named.ts", "import { notAFunctionFsHas } from 'node:fs';\nexport const f = notAFunctionFsHas;\n");
    write(
        &root,
        "main.ts",
        r#"try { require('http2'); } catch (e) { console.log('require', e.code); }
try { require('node:http2').connect; } catch (e) { console.log('require again', e.code); }
try { await import('./h2.ts'); } catch (e) { console.log('import', e.code); }
const named = await import('./named.ts');
console.log('started', typeof named.f);
"#,
    );
    bundle(&root, &["main.ts"]);
    assert_eq!(
        run(&root, "dist/main.js"),
        "require ERR_UNKNOWN_BUILTIN_MODULE\nrequire again ERR_UNKNOWN_BUILTIN_MODULE\nimport ERR_UNKNOWN_BUILTIN_MODULE\nstarted undefined\n"
    );
}

/// The node modules the bundler believes the runtime ships are the ones it does.
#[test]
fn the_shipped_builtins_are_what_the_runtime_answers() {
    let root = scratch("shipped");
    let names = serde_json_list(xmas_runtime::bundle::NODE_BUILTINS);
    write(
        &root,
        "probe.mjs",
        &format!(
            "const ok = [];\nfor (const n of {names}) {{ try {{ await import('node:' + n); ok.push(n); }} catch {{}} }}\nconsole.log(ok.join(','));\n"
        ),
    );
    let shipped = run(&root, "probe.mjs");
    assert_eq!(shipped.trim(), xmas_runtime::bundle::SHIPPED_NODE_BUILTINS.join(","));

    // Prefix-only builtins are importable only with the `node:` prefix.
    write(
        &root,
        "prefix.mjs",
        "const prefixed = [];\nfor (const n of ['sqlite']) { try { await import('node:' + n); prefixed.push(n); } catch {} }\nlet bare = false;\ntry { await import('sqlite'); bare = true; } catch {}\nconsole.log(prefixed.join(',') + '|' + bare);\n",
    );
    let prefix_out = run(&root, "prefix.mjs");
    assert_eq!(
        prefix_out.trim(),
        format!("{}|false", xmas_runtime::bundle::SHIPPED_PREFIX_ONLY_NODE_BUILTINS.join(","))
    );
}

#[cfg(feature = "sqlite")]
#[test]
fn node_sqlite_stays_external_in_bundle_and_runs() {
    let root = scratch("node-sqlite");
    write(
        &root,
        "main.ts",
        r#"import { DatabaseSync } from "node:sqlite";
const db = new DatabaseSync(":memory:");
try {
  const row = db.prepare("SELECT 42 AS answer").get() as { answer: number };
  console.log(row.answer);
} finally {
  db.close();
}
"#,
    );
    bundle(&root, &["main.ts"]);
    let code = read(&root, "dist/main.js");
    assert!(imports(&code, "node:sqlite"), "{code}");
    assert_eq!(run(&root, "dist/main.js"), "42\n");
}

fn serde_json_list(names: &[&str]) -> String {
    format!("[{}]", names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(","))
}

#[test]
fn what_cannot_move_into_a_bundle_is_reported_with_its_place() {
    let root = scratch("warnings");
    write(
        &root,
        "main.ts",
        "const name = process.argv[2] ?? 'x';\nconst m = (() => { try { return require(name); } catch { return null; } })();\nconst data = new URL('./data.txt', import.meta.url);\nconsole.log(m, data.protocol, __dirname.length > 0);\n",
    );
    let out = bundle(&root, &["main.ts"]);
    assert!(out.contains("warning: main.ts:2:33: require() of a computed name"), "{out}");
    assert!(out.contains("warning: main.ts:3:22: data.txt does not exist where the bundle is made"), "{out}");
    assert!(out.contains("warning: main.ts:4:31: __dirname is used in a way `xmas bundle` cannot follow"), "{out}");
    // Readable, never a Debug dump.
    assert!(!out.contains("BuildDiagnostic") && !out.contains("{ "), "{out}");
}

#[test]
fn errors_are_readable() {
    let root = scratch("errors");
    write(&root, "bad.ts", "const = ;\n");
    let output = xmas().args(["bundle", "bad.ts"]).current_dir(&root).output().unwrap();
    let (_, stderr) = text(&output);
    assert!(!output.status.success());
    assert!(stderr.contains("bad.ts") && stderr.contains("error: the bundle failed"), "{stderr}");
    assert!(!stderr.contains("BatchedBuildDiagnostic") && !stderr.contains("BuildDiagnostic {"), "{stderr}");

    let output = xmas().args(["bundle", "missing.ts"]).current_dir(&root).output().unwrap();
    assert!(text(&output).1.contains("entry not found: missing.ts"));
}

/// `xmas compile` packs every chunk of the bundle: a dynamic import's chunk is read from the
/// embedded file system when it is imported.
#[test]
fn compile_packs_one_file_with_dynamic_imports_inside() {
    let root = scratch("compile");
    write(&root, "main.ts", "const { value } = await import('./lazy.ts');\nconsole.log('compiled', value);\n");
    write(&root, "lazy.ts", "export const value: number = 7;\n");
    let exe = root.join(if cfg!(windows) { "app.exe" } else { "app" });
    let output = xmas().args(["compile", "main.ts", "-o"]).arg(&exe).current_dir(&root).output().unwrap();
    assert!(output.status.success(), "{:?}", text(&output));
    // Run from another directory, so nothing beside the sources can be what answers.
    let elsewhere = scratch("compile-run");
    let output = Command::new(&exe).current_dir(&elsewhere).output().unwrap();
    assert_eq!(text(&output).0, "compiled 7\n", "{:?}", text(&output));
}
