//! types/ (the `xmas-types` package) against the runtime it describes.
//!
//! The runtime is the source of truth: every module it defines (`declare_native`) and every name
//! that module exports is read off a live realm, and so is every global. The .d.ts files are parsed
//! with tsrs and the names they declare as *values* are compared with those lists, both ways. A
//! module that is added, renamed or loses an export without types/ following fails here.
//!
//! What is compared is names, not signatures: a wrong parameter type is not caught, a missing or
//! invented export is.
//!
//! `XMAS_TYPES_DUMP=<file>` writes what the runtime has, one `module: export` per line, for whoever
//! is updating the types.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use tsrs_ast::{Kind as K, ModifierFlags, Node, SourceFileParseOptions};
use tsrs_core::{P, ScriptKind};
use libxmasrt::testkit::{Harness, text_of};

/// The ECMAScript globals: TypeScript's own `lib.esnext` declares them, so types/ does not.
/// Temporal and Intl are among them -- lib.esnext.temporal and lib.esnext.intl describe them.
const ECMASCRIPT: &[&str] = &[
    "AggregateError",
    "Array",
    "ArrayBuffer",
    "AsyncDisposableStack",
    "Atomics",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Boolean",
    "DataView",
    "Date",
    "DisposableStack",
    "Error",
    "EvalError",
    "FinalizationRegistry",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "Function",
    "Infinity",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Intl",
    "Iterator",
    "JSON",
    "Map",
    "Math",
    "NaN",
    "Number",
    "Object",
    "Promise",
    "Proxy",
    "RangeError",
    "ReferenceError",
    "Reflect",
    "RegExp",
    "Set",
    "SharedArrayBuffer",
    "String",
    "SuppressedError",
    "Symbol",
    "SyntaxError",
    "Temporal",
    "TypeError",
    "URIError",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakRef",
    "WeakSet",
    "decodeURI",
    "decodeURIComponent",
    "encodeURI",
    "encodeURIComponent",
    "escape",
    "eval",
    "globalThis",
    "isFinite",
    "isNaN",
    "parseFloat",
    "parseInt",
    "undefined",
    "unescape",
];

/// Names types/ declares that are not properties of globalThis: a CommonJS module sees them as
/// parameters of the function it is wrapped in (crate::cjs).
const MODULE_SCOPE: &[&str] = &["require", "module", "exports", "__filename", "__dirname"];

/// Helpers js/temporal.js declares at the top level of a script, so they land on globalThis. They
/// are not API and types/ does not declare them; if one stops leaking, drop it from here.
const LEAKED: &[&str] = &[
    "brand", "fields", "integer", "op", "read", "record", "tagged",
];

/// `(local, exported)` name pairs of an export list.
type Renames = Vec<(String, String)>;

/// What one `declare module "..." { }` says it exports.
#[derive(Default, Debug)]
struct Declared {
    /// Exported value names written in the block itself.
    values: BTreeSet<String>,
    /// Values the block declares without exporting; `export { x }` may export one later.
    locals: BTreeSet<String>,
    /// `export { local as exported }` without a source.
    specifiers: Vec<(String, String)>,
    /// `export * from "m"` (None) and `export { a as b } from "m"` (Some).
    from: Vec<(String, Option<Renames>)>,
}

#[derive(Default)]
struct Types {
    modules: BTreeMap<String, Declared>,
    globals: BTreeSet<String>,
    /// Globals declared by test-globals.d.ts, the opt-in entry for files run by `xmas test`.
    test_globals: BTreeSet<String>,
}

/// The opt-in entry: its globals exist only in a realm `xmas test` built.
const TEST_GLOBALS_FILE: &str = "test-globals.d.ts";

/// Modules types/ declares that this build of the runtime does not have: they exist only in builds
/// with a cargo feature this one was compiled without (xmas:ffi is the libc build's).
const NOT_IN_THIS_BUILD: &[&str] = &[
    #[cfg(not(feature = "ffi"))]
    "xmas:ffi",
    #[cfg(not(feature = "sqlite"))]
    "xmas:sqlite",
    #[cfg(not(feature = "sqlite"))]
    "node:sqlite",
    #[cfg(not(feature = "image-module"))]
    "xmas:image",
];

fn types_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../types")
}

fn dts_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            // test/ is a consumer of the package, node_modules is someone else's.
            if name != "node_modules" && name != "test" {
                dts_files(&path, out);
            }
        } else if name.ends_with(".d.ts") {
            out.push(path);
        }
    }
}

/// The value names a declaration introduces. Interfaces and type aliases are types only.
fn declaration_values(node: P<Node>, out: &mut BTreeSet<String>) {
    match node.kind() {
        K::VariableStatement => {
            let list = node
                .as_variable_statement()
                .declaration_list
                .as_variable_declaration_list();
            for &decl in list.declarations.nodes() {
                let name = decl.as_variable_declaration().name;
                if name.kind() == K::Identifier {
                    out.insert(name.text().to_owned());
                }
            }
        }
        K::FunctionDeclaration => {
            if let Some(id) = node.as_function_declaration().name() {
                out.insert(id.text().to_owned());
            }
        }
        K::ClassDeclaration => {
            if let Some(id) = node.as_class_declaration().name() {
                out.insert(id.text().to_owned());
            }
        }
        K::EnumDeclaration => {
            out.insert(node.as_enum_declaration().name.text().to_owned());
        }
        K::ModuleDeclaration => {
            let m = node.as_module_declaration();
            if m.name().kind() == K::Identifier
                && m.keyword() != K::GlobalKeyword
                && m.name().text() != "global"
            {
                out.insert(m.name().text().to_owned());
            }
        }
        _ => {}
    }
}

fn module_block(statements: &[P<Node>]) -> Declared {
    let mut declared = Declared::default();
    for &statement in statements {
        match statement.kind() {
            K::ExportDeclaration => {
                let e = statement.as_export_declaration();
                if e.is_type_only {
                    continue;
                }
                match (e.export_clause, e.module_specifier) {
                    (None, Some(source)) => {
                        declared.from.push((source.text().to_owned(), None));
                    }
                    (Some(clause), Some(_)) if clause.kind() == K::NamespaceExport => {
                        declared
                            .values
                            .insert(clause.as_namespace_export().name().text().to_owned());
                    }
                    (Some(clause), opt_source) if clause.kind() == K::NamedExports => {
                        let pairs: Vec<(String, String)> = clause
                            .as_named_exports()
                            .elements
                            .nodes()
                            .iter()
                            .filter_map(|&item| {
                                let s = item.as_export_specifier();
                                if s.is_type_only {
                                    return None;
                                }
                                let local = s.property_name.unwrap_or(s.name).text().to_owned();
                                let exported = s.name.text().to_owned();
                                Some((local, exported))
                            })
                            .collect();
                        match opt_source {
                            Some(source) => {
                                declared.from.push((source.text().to_owned(), Some(pairs)));
                            }
                            None => declared.specifiers.extend(pairs),
                        }
                    }
                    _ => {}
                }
            }
            K::ExportAssignment => {
                let e = statement.as_export_assignment();
                if e.is_export_equals {
                    panic!("`export =` is not used in types/: a native module is an ES module");
                }
                declared.values.insert("default".into());
            }
            _ => {
                if tsrs_ast::has_modifier(statement, ModifierFlags::Export) {
                    if tsrs_ast::has_modifier(statement, ModifierFlags::Default) {
                        declared.values.insert("default".into());
                    } else {
                        declaration_values(statement, &mut declared.values);
                    }
                } else {
                    declaration_values(statement, &mut declared.locals);
                }
            }
        }
    }
    declared
}

fn parse_types() -> Types {
    let mut files = Vec::new();
    dts_files(&types_dir(), &mut files);
    files.sort();
    assert!(
        !files.is_empty(),
        "no .d.ts under {}",
        types_dir().display()
    );
    let mut types = Types::default();
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        let opt_in = file
            .file_name()
            .is_some_and(|name| name == TEST_GLOBALS_FILE);
        let region = tsrs_core::arena::Region::new_scratch(65536);
        let _scope = region.enter();
        let parsed = tsrs_parser::parse_source_file(
            SourceFileParseOptions {
                file_name: "/input.d.ts".into(),
                ..Default::default()
            },
            &source,
            ScriptKind::TS,
        );
        assert!(
            parsed.diagnostics().is_empty(),
            "{}: {:?}",
            file.display(),
            parsed
                .diagnostics()
                .iter()
                .map(|d| d.localize())
                .collect::<Vec<_>>()
        );
        let mut file_globals = BTreeSet::new();
        for &statement in parsed.statements().nodes() {
            if statement.kind() == K::ModuleDeclaration {
                let m = statement.as_module_declaration();
                if m.keyword() == K::GlobalKeyword || m.name().text() == "global"
                {
                    if let Some(body) = m.body().filter(|b| b.kind() == K::ModuleBlock) {
                        for &inner in body.as_module_block().statements.nodes() {
                            declaration_values(inner, &mut file_globals);
                        }
                    }
                } else if m.name().kind() == K::StringLiteral {
                    if let Some(body) = m.body().filter(|b| b.kind() == K::ModuleBlock) {
                        let declared = module_block(body.as_module_block().statements.nodes());
                        let name = m.name().text().to_owned();
                        let previous = types.modules.insert(name.clone(), declared);
                        assert!(previous.is_none(), "module {name} is declared twice");
                    }
                } else if m.name().kind() == K::Identifier {
                    file_globals.insert(m.name().text().to_owned());
                }
            } else {
                declaration_values(statement, &mut file_globals);
            }
        }
        if opt_in {
            types.test_globals.extend(file_globals);
        } else {
            types.globals.extend(file_globals);
        }
    }
    types
}

/// The value names module `name` exports, following `export ... from` through other declared modules.
fn exported(types: &Types, name: &str, seen: &mut Vec<String>) -> BTreeSet<String> {
    assert!(
        !seen.iter().any(|s| s == name),
        "export cycle through {seen:?}"
    );
    let declared = types
        .modules
        .get(name)
        .unwrap_or_else(|| panic!("re-export from {name}, which types/ does not declare"));
    seen.push(name.to_string());
    let mut out = declared.values.clone();
    for (local, exported) in &declared.specifiers {
        if declared.locals.contains(local) || declared.values.contains(local) {
            out.insert(exported.clone());
        }
    }
    for (source, pairs) in &declared.from {
        let theirs = exported(types, source, seen);
        match pairs {
            // `export *` never carries `default`.
            None => out.extend(theirs.into_iter().filter(|n| n != "default")),
            Some(pairs) => {
                for (local, exported) in pairs {
                    if theirs.contains(local) {
                        out.insert(exported.clone());
                    }
                }
            }
        }
    }
    seen.pop();
    out
}

struct Runtime {
    modules: BTreeMap<String, BTreeSet<String>>,
    globals: BTreeSet<String>,
    /// What `xmas test` adds to globalThis on top of `globals`.
    test_globals: BTreeSet<String>,
}

fn lines(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn read_runtime() -> Runtime {
    let mut h = Harness::with_modules();
    // xmas:test is installed only in a realm that runs tests (crate::testrun), not by
    // modules::install; it is still a module the runtime defines, so it is checked too.
    libxmasrt::modules::testing::install(h.driver()).expect("install xmas:test");
    let globals = lines(&h.expect_text("Object.getOwnPropertyNames(globalThis).join('\\n')"));
    let names = h.driver().host.modules.native_names();
    let mut modules = BTreeMap::new();
    for (index, name) in names.iter().enumerate() {
        let probe = format!("types-probe-{index}.mjs");
        let source = format!(
            "import * as ns from '{name}';\nexport const keys = Object.keys(ns).join('\\n');"
        );
        let namespace = h
            .module(&probe, &source)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let keys = h.property(&namespace, "keys").unwrap();
        modules.insert(name.clone(), lines(&text_of(&keys).unwrap()));
    }
    // Last, because it changes globalThis: what crate::testrun does before a test file runs.
    h.eval("__xmas_test_globals()")
        .expect("__xmas_test_globals");
    let with_tests = lines(&h.expect_text("Object.getOwnPropertyNames(globalThis).join('\\n')"));
    // (the probes above left __xmas_ns behind: plumbing, like every __ name)
    let test_globals = with_tests
        .difference(&globals)
        .filter(|name| !name.starts_with("__"))
        .cloned()
        .collect();
    Runtime {
        modules,
        globals,
        test_globals,
    }
}

fn dump(runtime: &Runtime) {
    let Ok(path) = std::env::var("XMAS_TYPES_DUMP") else {
        return;
    };
    let mut out = String::new();
    for (module, keys) in &runtime.modules {
        for key in keys {
            out.push_str(&format!("{module}: {key}\n"));
        }
    }
    for global in &runtime.globals {
        out.push_str(&format!("globalThis: {global}\n"));
    }
    std::fs::write(&path, out).unwrap();
}

#[test]
fn types_declare_what_the_runtime_has() {
    let runtime = read_runtime();
    dump(&runtime);
    let types = parse_types();
    let mut problems = Vec::new();

    let ours: BTreeSet<&String> = runtime.modules.keys().collect();
    let theirs: BTreeSet<&String> = types.modules.keys().collect();
    for missing in ours.difference(&theirs) {
        problems.push(format!(
            "module {missing:?} is defined by the runtime but not declared in types/"
        ));
    }
    for invented in theirs.difference(&ours) {
        // types/ describes every build; a module this build was compiled without is still declared.
        if NOT_IN_THIS_BUILD.contains(&invented.as_str()) {
            continue;
        }
        problems.push(format!(
            "module {invented:?} is declared in types/ but the runtime does not define it"
        ));
    }

    for (name, keys) in &runtime.modules {
        if !types.modules.contains_key(name) {
            continue;
        }
        let declared = exported(&types, name, &mut Vec::new());
        for missing in keys.difference(&declared) {
            problems.push(format!("{name}: export {missing:?} is not declared"));
        }
        for invented in declared.difference(keys) {
            problems.push(format!(
                "{name}: {invented:?} is declared but the runtime does not export it"
            ));
        }
    }

    let ecmascript: BTreeSet<String> = ECMASCRIPT.iter().map(|s| s.to_string()).collect();
    for global in &runtime.globals {
        // __xmas_* and friends are the runtime's own plumbing.
        if global.starts_with("__")
            || ecmascript.contains(global)
            || LEAKED.contains(&global.as_str())
        {
            continue;
        }
        if !types.globals.contains(global) {
            problems.push(format!("global {global:?} is not declared"));
        }
    }
    for global in &types.globals {
        if !runtime.globals.contains(global) && !MODULE_SCOPE.contains(&global.as_str()) {
            problems.push(format!(
                "global {global:?} is declared but globalThis does not have it"
            ));
        }
    }

    for missing in runtime.test_globals.difference(&types.test_globals) {
        problems.push(format!(
            "{TEST_GLOBALS_FILE}: `xmas test` global {missing:?} is not declared"
        ));
    }
    for invented in types.test_globals.difference(&runtime.test_globals) {
        problems.push(format!("{TEST_GLOBALS_FILE}: {invented:?} is declared but `xmas test` does not make it a global"));
    }

    assert!(
        problems.is_empty(),
        "types/ is out of date with the runtime ({} problems):\n  {}",
        problems.len(),
        problems.join("\n  ")
    );
}
