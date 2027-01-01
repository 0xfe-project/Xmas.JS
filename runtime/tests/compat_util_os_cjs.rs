//! Integration tests for Magpie plugin compatibility fixes (batch 1):
//! - `node:util` exports `TextDecoder` / `TextEncoder` identical to globals
//! - `node:os` exports `version()` distinct from `os.release()`
//! - `runtime/src/cjs.rs` defers missing local path and unprovided non-remote scheme `require(...)`
//!   errors until call time with `code === 'MODULE_NOT_FOUND'`, while keeping `node:*` as
//!   `ERR_UNKNOWN_BUILTIN_MODULE`, bare npm auto-install intact, and static ESM imports strict.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use libxmasrt::testkit::Harness;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("xmas-compat-{name}-{}-{id}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.0.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(&path, content).expect("write fixture");
        path
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_case(name: &str, filename: &str, source: &str) -> (Harness, String) {
    let dir = TempDir::new(name);
    let entry = dir.write(filename, source);
    let mut h = Harness::with_modules();
    h.import_file(&entry)
        .unwrap_or_else(|err| panic!("{filename} failed to load: {err}"));
    h.driver()
        .run_until_idle_blocking()
        .unwrap_or_else(|err| panic!("{filename} event loop failed: {err}"));
    let (rejected, _) = h
        .driver()
        .dispatch_rejections()
        .unwrap_or_else(|err| panic!("{filename} dispatch_rejections failed: {err}"));
    assert!(
        rejected.is_empty(),
        "{filename} had unhandled rejections: {rejected:?}"
    );
    let output = h.host().console.take();
    (h, output)
}

fn assert_pass(name: &str, filename: &str, source: &str) -> Harness {
    let (h, output) = run_case(name, filename, source);
    assert_eq!(output, "PASS\n", "{filename} output was {output:?}");
    h
}

#[test]
fn util_text_decoder_and_encoder_match_globals() {
    // 01-util.mjs
    assert_pass(
        "01-util",
        "01-util.mjs",
        r#"import { TextDecoder } from "node:util";
if (TextDecoder !== globalThis.TextDecoder) throw Error("identity");
const dec = new TextDecoder("utf-8", { fatal: true });
if (dec.decode(Uint8Array.of(0xe4, 0xb8, 0xad)) !== "中") throw Error("valid utf8");
let rejected = false;
try { dec.decode(Uint8Array.of(0xff)); } catch { rejected = true; }
if (!rejected) throw Error("fatal:true accepted invalid UTF-8");
console.log("PASS");
"#,
    );

    // 02-global.mjs
    assert_pass(
        "02-global",
        "02-global.mjs",
        r#"const dec = new TextDecoder("utf-8", { fatal: true });
if (dec.decode(Uint8Array.of(0xe4, 0xb8, 0xad)) !== "中") throw Error("valid utf8");
let rejected = false;
try { dec.decode(Uint8Array.of(0xff)); } catch { rejected = true; }
if (!rejected) throw Error("fatal:true accepted invalid UTF-8");
console.log("PASS");
"#,
    );

    // 21-util-default.mjs (+ bare "util" and require("node:util") / require("util") identity)
    assert_pass(
        "21-util-default",
        "21-util-default.mjs",
        r#"import util from "node:util";
import bareUtil, { TextDecoder as BareDec, TextEncoder as BareEnc } from "util";
import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
const cjsNode = req("node:util");
const cjsBare = req("util");
if (
  util.TextDecoder !== globalThis.TextDecoder ||
  util.TextEncoder !== globalThis.TextEncoder ||
  typeof util.TextDecoder !== "function" ||
  bareUtil.TextDecoder !== globalThis.TextDecoder ||
  bareUtil.TextEncoder !== globalThis.TextEncoder ||
  BareDec !== globalThis.TextDecoder ||
  BareEnc !== globalThis.TextEncoder ||
  cjsNode.TextDecoder !== globalThis.TextDecoder ||
  cjsNode.TextEncoder !== globalThis.TextEncoder ||
  cjsBare.TextDecoder !== globalThis.TextDecoder ||
  cjsBare.TextEncoder !== globalThis.TextEncoder
) {
  throw Error("missing codec aliases");
}
console.log("PASS");
"#,
    );

    // 22-web-encoding.mjs
    assert_pass(
        "22-web-encoding",
        "22-web-encoding.mjs",
        r#"import { TextEncoder } from "node:util";
if (TextEncoder !== globalThis.TextEncoder) throw Error("identity");
if (new TextEncoder().encode("中").length !== 3) throw Error("invalid input");
console.log("PASS");
"#,
    );
}

#[test]
fn os_version_and_release_are_exported_and_distinct() {
    // 25-os-version.mjs (+ os.version === version, version() !== release(), bare "os", require("node:os"))
    assert_pass(
        "25-os-version",
        "25-os-version.mjs",
        r#"import os, { version, release } from "node:os";
import bareOs, { version as bareVersion } from "os";
import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
const cjsOs = req("node:os");
if (typeof version() !== "string" || !version().length) throw Error("missing OS version");
if (os.version() !== version() || os.version !== version) throw Error("identity");
if (bareOs.version() !== version() || bareVersion !== version) throw Error("bare os");
if (cjsOs.version() !== version() || cjsOs.version !== version) throw Error("cjs os");
if (version() === release()) throw Error("os.version() must be distinct from os.release()");
console.log("PASS");
"#,
    );

    // 26-os-release.mjs (+ release() stays runtime CARGO_PKG_VERSION)
    let source = format!(
        r#"import {{ release }} from "node:os";
if (typeof release() !== "string") throw Error("release");
if (release() !== {:?}) throw Error("unexpected release: " + release());
console.log("PASS");
"#,
        env!("CARGO_PKG_VERSION")
    );
    assert_pass("26-os-release", "26-os-release.mjs", &source);
}

#[test]
fn cjs_defers_missing_local_and_unprovided_scheme_requires() {
    // 06-unused.mjs
    let mut h = assert_pass(
        "06-unused",
        "06-unused.mjs",
        r#"export function optional() { return require("./absent-93827.cjs"); }
console.log("PASS");
"#,
    );
    assert_eq!(
        h.expect_text(
            "(() => { try { globalThis.__xmas_entry.optional(); return 'no-throw'; } catch (e) { return e.code; } })()"
        ),
        "MODULE_NOT_FOUND"
    );

    // 07-optional-bun.mjs
    let mut h = assert_pass(
        "07-optional-bun",
        "07-optional-bun.mjs",
        r#"export function optional() { return require("bun:sqlite"); }
console.log("PASS");
"#,
    );
    assert_eq!(
        h.expect_text(
            "(() => { try { globalThis.__xmas_entry.optional(); return 'no-throw'; } catch (e) { return e.code; } })()"
        ),
        "MODULE_NOT_FOUND"
    );

    // 08-create-require.mjs
    assert_pass(
        "08-create-require",
        "08-create-require.mjs",
        r#"import { createRequire } from "node:module";
const req = createRequire(import.meta.url);
let code;
try { req("./absent-93827.cjs"); } catch (e) { code = e.code; }
if (code !== "MODULE_NOT_FOUND") throw Error("code " + code);
console.log("PASS");
"#,
    );

    // 09-optional.cjs
    assert_pass(
        "09-optional",
        "09-optional.cjs",
        r#"let code;
try { require("./absent-93827.cjs"); } catch (e) { code = e.code; }
if (code !== "MODULE_NOT_FOUND") throw Error("code " + code);
console.log("PASS");
"#,
    );

    // 18-caught.mjs
    assert_pass(
        "18-caught",
        "18-caught.mjs",
        r#"let caught = false;
let code;
try { require("./absent-93827.cjs"); } catch (e) { caught = true; code = e.code; }
if (!caught || code !== "MODULE_NOT_FOUND") throw Error("expected MODULE_NOT_FOUND, got " + code);
console.log("PASS");
"#,
    );

    // 19-dynamic.mjs
    assert_pass(
        "19-dynamic",
        "19-dynamic.mjs",
        r#"let caught = false;
try { await import("./absent-93827.cjs"); } catch { caught = true; }
if (!caught) throw Error("expected rejection");
console.log("PASS");
"#,
    );

    // 20-cjs-unused.cjs
    let mut h = assert_pass(
        "20-cjs-unused",
        "20-cjs-unused.cjs",
        r#"module.exports = function optional() { return require("./absent-93827.cjs"); };
console.log("PASS");
"#,
    );
    assert_eq!(
        h.expect_text(
            "(() => { try { globalThis.__xmas_entry.default(); return 'no-throw'; } catch (e) { return e.code; } })()"
        ),
        "MODULE_NOT_FOUND"
    );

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
}

#[test]
fn cjs_deferred_local_and_scheme_edge_cases() {
    assert_pass(
        "edge-cases",
        "edge-cases.cjs",
        r#"const specs = [
  ["../absent-93827.cjs", () => require("../absent-93827.cjs")],
  ["/nonexistent-xmas-93827.cjs", () => require("/nonexistent-xmas-93827.cjs")],
  ["Z:/nonexistent-xmas-93827.cjs", () => require("Z:/nonexistent-xmas-93827.cjs")],
  ["file:///nonexistent-xmas-93827.cjs", () => require("file:///nonexistent-xmas-93827.cjs")],
  ["deno:std", () => require("deno:std")],
  ["cloudflare:nonexistent", () => require("cloudflare:nonexistent")],
  ["xmas:nonexistent", () => require("xmas:nonexistent")],
];
for (const [label, call] of specs) {
  let code = null;
  try {
    call();
  } catch (e) {
    code = e && e.code;
  }
  if (code !== "MODULE_NOT_FOUND") {
    throw Error(label + ": expected MODULE_NOT_FOUND, got " + code);
  }
}

let builtinCode = null;
try {
  require("node:nonexistent_builtin");
} catch (e) {
  builtinCode = e && e.code;
}
if (builtinCode !== "ERR_UNKNOWN_BUILTIN_MODULE") {
  throw Error("node:nonexistent_builtin: expected ERR_UNKNOWN_BUILTIN_MODULE, got " + builtinCode);
}
console.log("PASS");
"#,
    );
}

#[test]
fn static_esm_imports_remain_strict_link_errors() {
    for (name, source, needle) in [
        (
            "static-local",
            "import './absent-93827.mjs';\nconsole.log('PASS');\n",
            "absent-93827.mjs",
        ),
        (
            "static-bun",
            "import 'bun:sqlite';\nconsole.log('PASS');\n",
            "bun:sqlite",
        ),
    ] {
        let dir = TempDir::new(name);
        let entry = dir.write("app.mjs", source);
        let mut h = Harness::with_modules();
        let err = h
            .import_file(&entry)
            .expect_err("static ESM import must fail at link time");
        assert!(
            err.contains(needle),
            "{name}: expected error mentioning {needle}, got: {err}"
        );
        assert_eq!(
            h.host().console.take(),
            "",
            "{name}: entry must not execute"
        );
    }
}

#[test]
fn bare_non_optional_npm_require_still_reaches_loader() {
    let dir = TempDir::new("bare-npm");
    let entry = dir.write(
        "app.cjs",
        "module.exports = require('definitely-nonexistent-xmas-pkg-93827');\nconsole.log('PASS');\n",
    );
    assert!(!dir.path().join("package.json").exists());
    let mut h = Harness::with_modules();
    let err = h
        .import_file(&entry)
        .expect_err("non-optional bare npm require should still hit the loader");
    assert!(
        err.contains("package.json"),
        "expected autoload error mentioning missing package.json, got: {err}"
    );
    assert_eq!(h.host().console.take(), "");
}
