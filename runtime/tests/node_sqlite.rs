//! Integration tests for `node:sqlite` (`DatabaseSync` / `StatementSync`) across both
//! `#[cfg(feature = "sqlite")]` (default / full-embed / standalone) and
//! `#[cfg(not(feature = "sqlite"))]` (small-embed) builds.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use libxmasrt::testkit::Harness;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "xmas-node-sqlite-{name}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    #[cfg(feature = "sqlite")]
    fn path(&self) -> &std::path::Path {
        &self.0
    }

    fn write(&self, rel: &str, contents: &str) -> PathBuf {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&path, contents).expect("write fixture");
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn assert_pass(name: &str, file: &str, source: &str) -> Harness {
    let dir = TempDir::new(name);
    let entry = dir.write(file, source);
    let mut h = Harness::with_modules();
    h.import_file(&entry)
        .unwrap_or_else(|err| panic!("{name} ({file}) failed: {err}"));
    h.driver()
        .run_until_idle_blocking()
        .unwrap_or_else(|err| panic!("{name} ({file}) event loop failed: {err}"));
    let (rejected, _) = h
        .driver()
        .dispatch_rejections()
        .unwrap_or_else(|err| panic!("{name} ({file}) dispatch_rejections failed: {err}"));
    assert!(
        rejected.is_empty(),
        "{name} ({file}) had unhandled rejections: {rejected:?}"
    );
    let out = h.host().console.take();
    assert_eq!(out.trim(), "PASS", "{name} ({file}) output: {out:?}");
    h
}

#[test]
fn bun_sqlite_and_bare_sqlite_are_never_aliased() {
    // 27-create-bun.mjs
    let mut h = assert_pass(
        "27-create-bun",
        "27-create-bun.mjs",
        r#"import { createRequire } from "node:module";
const load = createRequire(import.meta.url);
export function optional() { return load("bun:sqlite"); }
console.log("PASS");
"#,
    );
    assert_eq!(
        h.expect_text(
            "(() => { try { globalThis.__xmas_entry.optional(); return 'no-throw'; } catch (e) { return e.code; } })()"
        ),
        "MODULE_NOT_FOUND"
    );

    // 28-caught-bun.cjs
    assert_pass(
        "28-caught-bun",
        "28-caught-bun.cjs",
        r#"let ok = false;
try { ok = !!require("bun:sqlite").Database; } catch (e) { ok = e.code === "MODULE_NOT_FOUND"; }
if (!ok) throw Error("missing error code");
console.log("PASS");
"#,
    );

    // bare "sqlite" is never treated as a builtin in any build
    assert_pass(
        "bare-sqlite-not-builtin",
        "bare-sqlite.mjs",
        r#"import { builtinModules, isBuiltin, createRequire } from "node:module";
if (isBuiltin("sqlite")) throw Error("isBuiltin('sqlite') must be false");
if (builtinModules.includes("sqlite")) throw Error("builtinModules must not include bare 'sqlite'");
const req = createRequire(import.meta.url);
let reqCode = "";
try { req("sqlite"); } catch (e) { reqCode = e && e.code; }
if (reqCode !== "MODULE_NOT_FOUND") throw Error("createRequire('sqlite') code: " + reqCode);
let impFailed = false;
try { await import("sqlite"); } catch { impFailed = true; }
if (!impFailed) throw Error("import('sqlite') must fail");
console.log("PASS");
"#,
    );

    // In CJS, bare "sqlite" is treated as an ordinary npm package (not a builtin), so without
    // package.json/node_modules it hits the autoloader rather than returning node:sqlite.
    let dir = TempDir::new("bare-sqlite-cjs");
    let entry = dir.write(
        "bare-sqlite.cjs",
        r#"module.exports = require("sqlite");
console.log("PASS");
"#,
    );
    let mut h_cjs = Harness::with_modules();
    let err = h_cjs
        .import_file(&entry)
        .expect_err("bare require('sqlite') should reach npm loader, not builtin");
    assert!(
        err.contains("sqlite") && err.contains("package.json"),
        "expected npm autoload error for bare 'sqlite', got: {err}"
    );
    assert_eq!(h_cjs.host().console.take(), "");
}

#[cfg(feature = "sqlite")]
#[test]
fn repro_10_sqlite_passes_with_sqlite_feature() {
    assert_pass(
        "10-sqlite",
        "10-sqlite.mjs",
        r#"import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
let db = null;
try { db = req("bun:sqlite").Database; } catch {}
if (!db) try { db = req("node:sqlite").DatabaseSync; } catch {}
if (typeof db !== "function") throw Error("no bun:sqlite or node:sqlite backend");
console.log("PASS");
"#,
    );
}

#[cfg(feature = "sqlite")]
#[test]
fn module_loading_and_builtin_metadata() {
    assert_pass(
        "module-metadata",
        "meta.mjs",
        r#"import sqlite, { DatabaseSync, StatementSync, constants } from "node:sqlite";
import { builtinModules, isBuiltin, createRequire } from "node:module";

if (!isBuiltin("node:sqlite")) throw Error("isBuiltin('node:sqlite') should be true");
if (!builtinModules.includes("node:sqlite")) throw Error("builtinModules should include 'node:sqlite'");
if (sqlite.DatabaseSync !== DatabaseSync) throw Error("default.DatabaseSync mismatch");
if (sqlite.StatementSync !== StatementSync) throw Error("default.StatementSync mismatch");
if (sqlite.constants !== constants || constants.SQLITE_OK !== 0) throw Error("constants mismatch");

const req = createRequire(import.meta.url);
if (req("node:sqlite").DatabaseSync !== DatabaseSync) throw Error("createRequire mismatch");
if (req.resolve("node:sqlite") !== "node:sqlite") throw Error("createRequire.resolve mismatch: " + req.resolve("node:sqlite"));

const dyn = await import("node:sqlite");
if (dyn.DatabaseSync !== DatabaseSync) throw Error("dynamic import mismatch");

let ctorThrew = false;
try { new StatementSync(); } catch { ctorThrew = true; }
if (!ctorThrew) throw Error("new StatementSync() must throw");

console.log("PASS");
"#,
    );

    assert_pass(
        "module-cjs",
        "meta.cjs",
        r#"const sqlite = require("node:sqlite");
if (typeof sqlite.DatabaseSync !== "function") throw Error("missing DatabaseSync");
if (typeof sqlite.StatementSync !== "function") throw Error("missing StatementSync");
if (require.resolve("node:sqlite") !== "node:sqlite") throw Error("require.resolve mismatch: " + require.resolve("node:sqlite"));
const db = new sqlite.DatabaseSync(":memory:");
if (db.prepare("SELECT 7 AS v").get().v !== 7) throw Error("query mismatch");
db.close();
console.log("PASS");
"#,
    );
}

#[cfg(feature = "sqlite")]
#[test]
fn memory_db_statements_parameters_and_row_shapes() {
    assert_pass(
        "memory-ops",
        "memory.mjs",
        r#"import { DatabaseSync } from "node:sqlite";

const db = new DatabaseSync(":memory:");
if (!db.isOpen) throw Error("expected isOpen === true");
if (db.location() !== null) throw Error("expected null location for :memory:");

db.exec("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, score REAL, data BLOB, note TEXT)");

let syntaxErr = null;
try { db.prepare("SELEKT 1"); } catch (e) { syntaxErr = e; }
if (!syntaxErr || syntaxErr.code !== "ERR_SQLITE_ERROR") throw Error("syntax error mismatch: " + syntaxErr);

// Positional binding + BLOB + REAL + NULL
const insPos = db.prepare("INSERT INTO items (name, score, data, note) VALUES (?, ?, ?, ?)");
if (insPos.sourceSQL !== "INSERT INTO items (name, score, data, note) VALUES (?, ?, ?, ?)") {
  throw Error("sourceSQL mismatch");
}
const r1 = insPos.run("ada", 1.5, new Uint8Array([1, 2, 3]), null);
if (r1.changes !== 1 || r1.lastInsertRowid !== 1) throw Error("run() result mismatch: " + JSON.stringify(r1));

// Bare named parameters across :, $, @
const insNamed = db.prepare("INSERT INTO items (name, score, note) VALUES (:name, $score, @note)");
insNamed.run({ name: "bola", score: 2.5, note: "ok" });

// Disallow bare named parameters
insNamed.setAllowBareNamedParameters(false);
let bareErr = null;
try { insNamed.run({ name: "bad", score: 0, note: "x" }); } catch (e) { bareErr = e; }
if (!bareErr || bareErr.code !== "ERR_INVALID_STATE") throw Error("expected ERR_INVALID_STATE for bare param");
insNamed.run({ ":name": "cy", "$score": 3.5, "@note": "prefixed" });

// Unknown named parameters
let unknownErr = null;
try { insNamed.run({ ":name": "u", "$score": 1, "@note": "n", extra: 1 }); } catch (e) { unknownErr = e; }
if (!unknownErr || unknownErr.code !== "ERR_INVALID_STATE") throw Error("expected ERR_INVALID_STATE for unknown param");
insNamed.setAllowUnknownNamedParameters(true);
insNamed.run({ ":name": "ignored-extra", "$score": 4.5, "@note": "n", extra: 1 });

// Mixed named + positional parameters
const mixed = db.prepare("SELECT :a AS a, ? AS b").get({ a: "hi" }, "yo");
if (mixed.a !== "hi" || mixed.b !== "yo") throw Error("mixed params failed");

// Numbered positional parameters
const numPos = db.prepare("SELECT ?1 AS first, ?2 AS second").get("x", "y");
if (numPos.first !== "x" || numPos.second !== "y") throw Error("numbered positional failed");

// Repeated named parameter collision detection with bare names
const dup = db.prepare("SELECT :a AS x, $a AS y");
let colErr = null;
try { dup.get({ a: 1 }); } catch (e) { colErr = e; }
if (!colErr || colErr.code !== "ERR_INVALID_STATE") throw Error("expected collision error");

// all(), get() (object & undefined), iterate()
const selAll = db.prepare("SELECT id, name, score, data, note FROM items ORDER BY id");
const all = selAll.all();
if (all.length !== 4) throw Error("expected 4 rows, got " + all.length);
if (Object.getPrototypeOf(all[0]) !== null) throw Error("expected null-prototype row");
if (all[0].name !== "ada" || all[0].score !== 1.5 || all[0].note !== null) throw Error("row 0 mismatch");
if (!(all[0].data instanceof Uint8Array) || all[0].data.join(",") !== "1,2,3") throw Error("blob mismatch");

const missing = db.prepare("SELECT id FROM items WHERE id = ?").get(999);
if (missing !== undefined) throw Error("expected undefined for missing row, got " + String(missing));

const it = selAll.iterate();
if (it[Symbol.iterator]() !== it) throw Error("iterate() must return an iterator");
const iterated = [];
for (const row of selAll.iterate()) iterated.push(row.name);
if (iterated.join(",") !== "ada,bola,cy,ignored-extra") throw Error("iterate mismatch: " + iterated.join(","));

// setReturnArrays
selAll.setReturnArrays(true);
const arrRow = selAll.get();
if (!Array.isArray(arrRow) || arrRow[1] !== "ada") throw Error("returnArrays mismatch");

db.close();
console.log("PASS");
"#,
    );
}

#[cfg(feature = "sqlite")]
#[test]
fn disk_db_readonly_and_file_uri_modes() {
    let dir = TempDir::new("disk-ro");
    let db_path = dir
        .path()
        .join("sample.db")
        .to_string_lossy()
        .replace('\\', "/");
    let script = format!(
        r#"import {{ DatabaseSync }} from "node:sqlite";
import {{ pathToFileURL }} from "node:url";

const file = {db_path:?};

const rw = new DatabaseSync(file);
const loc = rw.location();
if (!loc || !loc.replace(/\\/g, "/").endsWith("sample.db")) throw Error("unexpected location: " + loc);
rw.exec("CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT)");
rw.prepare("INSERT INTO kv (k, v) VALUES (?, ?)").run("greeting", "hello");
rw.close();

// readOnly: true on disk file
const ro = new DatabaseSync(file, {{ readOnly: true }});
const row = ro.prepare("SELECT v FROM kv WHERE k = ?").get("greeting");
if (!row || row.v !== "hello") throw Error("ro read failed");
let roWriteErr = null;
try {{ ro.exec("INSERT INTO kv (k, v) VALUES ('nope', '1')"); }} catch (e) {{ roWriteErr = e; }}
if (!roWriteErr || roWriteErr.code !== "ERR_SQLITE_ERROR" || !roWriteErr.message.includes("SQLITE_READONLY")) {{
  throw Error("ro write should fail with SQLITE_READONLY, got: " + roWriteErr);
}}
ro.close();

// file: URI string with ?mode=ro
const roUrl = pathToFileURL(file);
roUrl.searchParams.set("mode", "ro");
const uriRo = new DatabaseSync(roUrl.href);
if (uriRo.prepare("SELECT v FROM kv WHERE k = 'greeting'").get().v !== "hello") throw Error("uri ro read failed");
const uriLoc = uriRo.location();
if (!uriLoc || !uriLoc.replace(/\\/g, "/").endsWith("sample.db")) throw Error("unexpected uri location: " + uriLoc);
let uriWriteErr = null;
try {{ uriRo.prepare("INSERT INTO kv (k, v) VALUES ('x', 'y')").run(); }} catch (e) {{ uriWriteErr = e; }}
if (!uriWriteErr || uriWriteErr.code !== "ERR_SQLITE_ERROR" || !uriWriteErr.message.includes("SQLITE_READONLY")) {{
  throw Error("uri ro write should fail with SQLITE_READONLY, got: " + uriWriteErr);
}}
uriRo.close();

// URL object with ?mode=ro
const urlObjRo = new DatabaseSync(roUrl);
if (urlObjRo.prepare("SELECT v FROM kv WHERE k = 'greeting'").get().v !== "hello") throw Error("URL obj ro read failed");
let urlObjWriteErr = null;
try {{ urlObjRo.exec("DELETE FROM kv"); }} catch (e) {{ urlObjWriteErr = e; }}
if (!urlObjWriteErr || urlObjWriteErr.code !== "ERR_SQLITE_ERROR") throw Error("URL obj ro write must throw");
urlObjRo.close();

// readOnly: true on :memory:
const memRo = new DatabaseSync(":memory:", {{ readOnly: true }});
let memRoErr = null;
try {{ memRo.exec("CREATE TABLE x (id INT)"); }} catch (e) {{ memRoErr = e; }}
if (!memRoErr || memRoErr.code !== "ERR_SQLITE_ERROR" || !memRoErr.message.includes("SQLITE_READONLY")) {{
  throw Error("mem ro write should fail with SQLITE_READONLY, got: " + memRoErr);
}}
memRo.close();

console.log("PASS");
"#
    );
    assert_pass("disk-ro-run", "disk-ro.mjs", &script);
}

#[cfg(feature = "sqlite")]
#[test]
fn open_false_close_dispose_bigints_fk_and_timeout() {
    assert_pass(
        "lifecycle-and-options",
        "lifecycle.mjs",
        r#"import { DatabaseSync } from "node:sqlite";

// open: false + deferred open() + close() + reopen()
const db = new DatabaseSync(":memory:", { open: false });
if (db.isOpen) throw Error("expected isOpen === false");
for (const [label, fn] of [
  ["location", () => db.location()],
  ["exec", () => db.exec("SELECT 1")],
  ["prepare", () => db.prepare("SELECT 1")],
  ["close", () => db.close()],
]) {
  let code = "";
  try { fn(); } catch (e) { code = e && e.code; }
  if (code !== "ERR_INVALID_STATE") throw Error(label + " while closed: expected ERR_INVALID_STATE, got " + code);
}

db.open();
if (!db.isOpen) throw Error("expected isOpen === true after open()");
let doubleOpen = "";
try { db.open(); } catch (e) { doubleOpen = e && e.code; }
if (doubleOpen !== "ERR_INVALID_STATE") throw Error("double open: expected ERR_INVALID_STATE");

db.exec("CREATE TABLE t (id INTEGER PRIMARY KEY, n INT)");
const stmtBeforeClose = db.prepare("SELECT id, n FROM t");
db.prepare("INSERT INTO t (n) VALUES (?)").run(1);
db.close();
if (db.isOpen) throw Error("expected isOpen === false after close()");

for (const [label, fn] of [
  ["all", () => stmtBeforeClose.all()],
  ["get", () => stmtBeforeClose.get()],
  ["run", () => stmtBeforeClose.run()],
  ["iterate", () => stmtBeforeClose.iterate()],
]) {
  let code = "";
  try { fn(); } catch (e) { code = e && e.code; }
  if (code !== "ERR_INVALID_STATE") throw Error("stmt." + label + " after close: expected ERR_INVALID_STATE, got " + code);
}

// Re-opening a closed DB succeeds, while statements from the previous handle stay finalized
db.open();
let staleCode = "";
try { stmtBeforeClose.all(); } catch (e) { staleCode = e && e.code; }
if (staleCode !== "ERR_INVALID_STATE") throw Error("stale stmt after reopen: expected ERR_INVALID_STATE, got " + staleCode);
db.close();
// [Symbol.dispose]() closes an open DB and is a safe no-op once closed
const openForDispose = new DatabaseSync(":memory:");
if (!openForDispose.isOpen) throw Error("openForDispose should be open");
openForDispose[Symbol.dispose]();
if (openForDispose.isOpen) throw Error("openForDispose should be closed after [Symbol.dispose]()");
let disposedErr = "";
try { openForDispose.exec("SELECT 1"); } catch (e) { disposedErr = e && e.code; }
if (disposedErr !== "ERR_INVALID_STATE") throw Error("exec after dispose: expected ERR_INVALID_STATE, got " + disposedErr);
openForDispose[Symbol.dispose]();

// readBigInts + setReadBigInts + ERR_OUT_OF_RANGE
const bigDb = new DatabaseSync(":memory:", { readBigInts: true });
bigDb.exec("CREATE TABLE nums (id INTEGER PRIMARY KEY, v INTEGER, r REAL)");
const bigRes = bigDb.prepare("INSERT INTO nums (v, r) VALUES (?, ?)").run(9007199254740993n, 2.5);
if (typeof bigRes.changes !== "bigint" || bigRes.changes !== 1n) throw Error("changes should be 1n");
if (typeof bigRes.lastInsertRowid !== "bigint" || bigRes.lastInsertRowid !== 1n) throw Error("rowid should be 1n");
const bigRow = bigDb.prepare("SELECT id, v, r FROM nums").get();
if (typeof bigRow.id !== "bigint" || bigRow.id !== 1n) throw Error("id should be 1n");
if (typeof bigRow.v !== "bigint" || bigRow.v !== 9007199254740993n) throw Error("v should be 9007199254740993n");
if (typeof bigRow.r !== "number" || bigRow.r !== 2.5) throw Error("REAL must stay number");
bigDb.close();

const numDb = new DatabaseSync(":memory:");
numDb.exec("CREATE TABLE nums (v INTEGER)");
numDb.prepare("INSERT INTO nums VALUES (?)").run(9007199254740993n);
const numStmt = numDb.prepare("SELECT v FROM nums");
let oorCode = "";
try { numStmt.get(); } catch (e) { oorCode = e && e.code; }
if (oorCode !== "ERR_OUT_OF_RANGE") throw Error("expected ERR_OUT_OF_RANGE, got " + oorCode);
numStmt.setReadBigInts(true);
if (numStmt.get().v !== 9007199254740993n) throw Error("setReadBigInts(true) failed");
numStmt.setReadBigInts(false);
numDb.exec("DELETE FROM nums; INSERT INTO nums VALUES (42);");
const backToNum = numStmt.get().v;
if (typeof backToNum !== "number" || backToNum !== 42) throw Error("setReadBigInts(false) failed");
numDb.close();

// enableForeignKeyConstraints (default true) & timeout
const fkOn = new DatabaseSync(":memory:");
if (fkOn.prepare("PRAGMA foreign_keys").get().foreign_keys !== 1) throw Error("foreign_keys should default to 1");
fkOn.exec("CREATE TABLE p (id INTEGER PRIMARY KEY); CREATE TABLE c (pid INTEGER REFERENCES p(id));");
let fkErr = null;
try { fkOn.prepare("INSERT INTO c VALUES (99)").run(); } catch (e) { fkErr = e; }
if (!fkErr || fkErr.code !== "ERR_SQLITE_ERROR") throw Error("FK constraint should fail by default");
fkOn.close();

const fkOff = new DatabaseSync(":memory:", { enableForeignKeyConstraints: false, timeout: 1234 });
if (fkOff.prepare("PRAGMA foreign_keys").get().foreign_keys !== 0) throw Error("foreign_keys should be 0");
if (fkOff.prepare("PRAGMA busy_timeout").get().timeout !== 1234) throw Error("busy_timeout should be 1234");
fkOff.exec("CREATE TABLE p (id INTEGER PRIMARY KEY); CREATE TABLE c (pid INTEGER REFERENCES p(id)); INSERT INTO c VALUES (99);");
fkOff.close();

console.log("PASS");
"#,
    );
}

#[cfg(not(feature = "sqlite"))]
#[test]
fn small_embed_omits_node_sqlite_cleanly() {
    // 10-sqlite.mjs fails cleanly with the script's own error (both try/catch probes caught)
    let dir = TempDir::new("10-sqlite-absent");
    let entry = dir.write(
        "10-sqlite.mjs",
        r#"import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
let db = null;
try { db = req("bun:sqlite").Database; } catch {}
if (!db) try { db = req("node:sqlite").DatabaseSync; } catch {}
if (typeof db !== "function") throw Error("no bun:sqlite or node:sqlite backend");
console.log("PASS");
"#,
    );
    let mut h = Harness::with_modules();
    let err = h
        .import_file(&entry)
        .expect_err("10-sqlite.mjs must throw without sqlite feature");
    assert!(
        err.contains("no bun:sqlite or node:sqlite backend"),
        "unexpected error: {err}"
    );
    assert_eq!(h.host().console.take(), "");

    // Metadata and catchable require / createRequire / dynamic import failures
    assert_pass(
        "absent-runtime-checks",
        "absent.mjs",
        r#"import { builtinModules, isBuiltin, createRequire } from "node:module";
if (globalThis.__node_sqlite_module !== undefined) throw Error("__node_sqlite_module must be undefined");
if (isBuiltin("node:sqlite")) throw Error("isBuiltin('node:sqlite') must be false without sqlite feature");
if (builtinModules.includes("node:sqlite")) throw Error("builtinModules must not include node:sqlite");
const req = createRequire(import.meta.url);
let code = "";
try { req("node:sqlite"); } catch (e) { code = e && e.code; }
if (code !== "ERR_UNKNOWN_BUILTIN_MODULE") throw Error("createRequire code: " + code);
let dynRejected = false;
try { await import("node:sqlite"); } catch { dynRejected = true; }
if (!dynRejected) throw Error("dynamic import('node:sqlite') must reject");
console.log("PASS");
"#,
    );

    assert_pass(
        "absent-cjs-catchable",
        "absent.cjs",
        r#"let code = "";
try { require("node:sqlite"); } catch (e) { code = e && e.code; }
if (code !== "ERR_UNKNOWN_BUILTIN_MODULE") throw Error("require('node:sqlite') code: " + code);
console.log("PASS");
"#,
    );

    // Static ESM import fails at link time
    let static_dir = TempDir::new("absent-static");
    let static_entry = static_dir.write(
        "static.mjs",
        "import 'node:sqlite';\nconsole.log('PASS');\n",
    );
    let mut h2 = Harness::with_modules();
    let static_err = h2
        .import_file(&static_entry)
        .expect_err("static import of node:sqlite must fail without sqlite feature");
    assert!(
        static_err.contains("node:sqlite"),
        "expected error mentioning node:sqlite, got: {static_err}"
    );
    assert_eq!(h2.host().console.take(), "");
}
