//! `require.cache` is the CommonJS module table, as in node: one table behind every require, keyed
//! by absolute path, holding Module objects, consulted before a file is loaded and emptied by
//! `delete` so the file runs again.
//!
//! Each fixture prints what it sees, and the expected text is what Node 24 (v24.20.0) printed for
//! the same files.

use std::process::{Command, Stdio};

fn run(files: &[(&str, &str)], entry: &str) -> String {
    // The tests run in parallel in one process: the counter keeps two of them out of one directory.
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xmas-require-cache-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    for (name, content) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    let out = Command::new(env!("CARGO_BIN_EXE_xmas"))
        .arg(dir.join(entry))
        .current_dir(&dir)
        .stdin(Stdio::null())
        .output()
        .expect("run xmas");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

const CJS_MAIN_JS: &str = r#"const path = require('path');
const Module = require('module');
const { createRequire } = require('module');
// Separator-agnostic, so the same text holds on windows, where paths come out with either slash.
const norm = (p) => p.replace(/\\/g, '/');
const rel = (k) => norm(k).split('/').pop();
const absolute = (k) => /^(\/|[A-Za-z]:[\\/])/.test(k);
const here = (f) => norm(path.join(__dirname, f));
const has = (f) => Object.keys(require.cache).some((k) => norm(k) === here(f));
const print = (...a) => console.log(a.join(' '));

const a = require('./counter');
print('same object:', a === require('./counter'), a.n);
const key = require.resolve('./counter');
print('absolute key:', absolute(key), norm(key) === here('counter.js'), key in require.cache);
print('keys:', ['main.js', 'counter.js', 'dep.js'].map(has).join(','), Object.keys(require.cache).every(absolute));
const m = require.cache[key];
print('module:', m.id === key, m.filename === key, m.loaded, m.exports === a, typeof m.require, norm(m.path) === norm(__dirname));
print('paths:', norm(m.paths[0]) === here('node_modules'), rel(m.paths[m.paths.length - 1]), m.paths.length > 1);
print('own keys:', Object.keys(m).join(','));
print('loaded during run:', a.dep.loadedDuringRun);
print('parent:', m.parent === module, module.parent, module.id, module.loaded, require.main === module);
print('children:', module.children.map((c) => rel(c.filename)).join(','), m.children.map((c) => rel(c.filename)).join(','));
print('instance:', m instanceof Module, Object.getPrototypeOf(require.cache));

delete require.cache[key];
const b = require('./counter');
print('re-run:', b !== a, a.n, b.n, b.dep === a.dep, require.cache[key].exports === b);
delete require.cache[key];
delete require.cache[require.resolve('./dep')];
const c = require('./counter');
print('re-run with dep:', c.n, c.dep.d, c.dep !== a.dep);
print('children after:', module.children.map((x) => rel(x.filename)).join(','));

require.cache[key] = { exports: { mocked: true } };
print('injected:', JSON.stringify(require('./counter')));
const other = createRequire(__filename);
print('shared:', other.cache === require.cache, Module._cache === require.cache, module.require('./counter') === require('./counter'), JSON.stringify(other('./counter')));
delete require.cache[key];
print('after mock:', require('./counter').n);

print('builtins:', require('fs') === require('node:fs'), Object.keys(require.cache).some((k) => !absolute(k)), 'fs' in require.cache, 'node:fs' in require.cache);
require.cache.fs = { exports: 'fake' };
print('bare builtin name reads the cache:', typeof require('fs').readFileSync);
delete require.cache.fs;

const data = require('./data.json');
const dataKey = require.resolve('./data.json');
print('json:', require.cache[dataKey].exports === data, require.cache[dataKey].loaded);
data.a = 2;
delete require.cache[dataKey];
print('json re-read:', require('./data.json').a);

const esm = require('./esm.mjs');
print('esm:', esm.sameAsImport, esm.runs, esm.inCache);

const throwsKey = require.resolve('./throws');
print('first run:', require('./throws').run);
delete require.cache[throwsKey];
let threw = '';
try { require('./throws'); } catch (e) { threw = e.message; }
print('throws:', threw, throwsKey in require.cache);
"#;

const CJS_COUNTER_JS: &str = r#"globalThis.__count = (globalThis.__count || 0) + 1;
exports.n = globalThis.__count;
exports.dep = require('./dep');
"#;

const CJS_DEP_JS: &str = r#"globalThis.__depCount = (globalThis.__depCount || 0) + 1;
module.exports = { d: globalThis.__depCount, loadedDuringRun: module.loaded };
"#;

const CJS_THROWS_JS: &str = r#"globalThis.__throws = (globalThis.__throws || 0) + 1;
exports.run = globalThis.__throws;
if (globalThis.__throws > 1) throw new Error('boom on run ' + globalThis.__throws);
"#;

const CJS_LIB_CJS: &str = r#"globalThis.__lib = (globalThis.__lib || 0) + 1;
exports.n = globalThis.__lib;
"#;

const CJS_ESM_MJS: &str = r#"import lib from './lib.cjs';
import { createRequire } from 'node:module';
const require = createRequire(import.meta.url);
const key = require.resolve('./lib.cjs');
export const sameAsImport = require('./lib.cjs') === lib;
export const runs = globalThis.__lib;
export const inCache = require.cache[key] !== undefined && require.cache[key].exports === lib;
"#;

const CJS_DATA_JSON: &str = r#"{"a":1}
"#;

/// What `node main.js` printed.
const CJS_NODE: &str = r#"same object: true 1
absolute key: true true true
keys: true,true,true true
module: true true true true function true
paths: true node_modules true
own keys: id,path,exports,filename,loaded,children,paths
loaded during run: false
parent: true  . false true
children: counter.js dep.js
instance: true 
re-run: true 1 2 true true
re-run with dep: 3 2 true
children after: counter.js,counter.js,counter.js
injected: {"mocked":true}
shared: true true true {"mocked":true}
after mock: 4
builtins: true false false false
bare builtin name reads the cache: undefined
json: true true
json re-read: 1
esm: true 1 true
first run: 1
throws: boom on run 2 false
"#;

#[test]
fn require_cache_from_a_commonjs_entry_matches_node() {
    let out = run(
        &[
            ("main.js", CJS_MAIN_JS),
            ("counter.js", CJS_COUNTER_JS),
            ("dep.js", CJS_DEP_JS),
            ("throws.js", CJS_THROWS_JS),
            ("lib.cjs", CJS_LIB_CJS),
            ("esm.mjs", CJS_ESM_MJS),
            ("data.json", CJS_DATA_JSON),
        ],
        "main.js",
    );
    assert_eq!(out, CJS_NODE);
}

const ESM_ENTRY_MJS: &str = r#"import lib from './lib.cjs';
import Module, { createRequire, _cache } from 'node:module';
const require = createRequire(import.meta.url);
const key = require.resolve('./lib.cjs');
const print = (...a) => console.log(a.join(' '));
print('import and require share one run:', require('./lib.cjs') === lib, globalThis.__lib);
print('cached:', require.cache[key] === _cache[key], require.cache === Module._cache, require.cache[key].loaded, require.cache[key].parent);
print('main:', require.main);
print('esm entry not cached:', Object.keys(require.cache).some((k) => k.endsWith('entry.mjs')));
delete require.cache[key];
const again = require('./lib.cjs');
print('re-run:', again.n, lib.n, again !== lib);
const name = './lib' + '.cjs';
print('computed name of a loaded file:', require(name) === again);
"#;

const ESM_LIB_CJS: &str = r#"globalThis.__lib = (globalThis.__lib || 0) + 1;
exports.n = globalThis.__lib;
"#;

/// What `node entry.mjs` printed.
const ESM_NODE: &str = r#"import and require share one run: true 1
cached: true true true 
main: 
esm entry not cached: false
re-run: 2 1 true
computed name of a loaded file: true
"#;

#[test]
fn require_cache_from_an_es_module_entry_matches_node() {
    let out = run(
        &[("entry.mjs", ESM_ENTRY_MJS), ("lib.cjs", ESM_LIB_CJS)],
        "entry.mjs",
    );
    assert_eq!(out, ESM_NODE);
}
