//! End-to-end integration tests for `xmas build` + `xmas-stub` linkerless AOT parity
//! against `xmas run` (interpreter mode), plus direct `XmasRuntime::run_aot_image`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

fn xmas() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xmas"))
}

fn text(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).replace('\r', ""),
        String::from_utf8_lossy(&output.stderr).replace('\r', ""),
    )
}

fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "xmas-build-aot-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Builds `xmas-stub` once with the same runtime features active in this test binary.
fn xmas_stub() -> &'static Path {
    static STUB: OnceLock<PathBuf> = OnceLock::new();
    STUB.get_or_init(|| {
        let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut features: Vec<&str> = Vec::new();
        if cfg!(feature = "sqlite") {
            features.push("sqlite");
        }
        if cfg!(feature = "image-module") {
            features.push("image-module");
        }
        if cfg!(feature = "wasm") {
            features.push("wasm");
        }
        if cfg!(feature = "libc") {
            features.push("libc");
        } else if cfg!(feature = "ffi") {
            features.push("ffi");
        }

        let mut cmd = Command::new("cargo");
        cmd.arg("build")
            .arg("--manifest-path")
            .arg(manifest_dir.join("Cargo.toml"))
            .arg("-p")
            .arg("libxmasrt")
            .arg("--bin")
            .arg("xmas-stub")
            .arg("--no-default-features");
        if !features.is_empty() {
            cmd.arg("--features").arg(features.join(","));
        }
        let out = cmd
            .output()
            .expect("failed to invoke cargo build for xmas-stub");
        assert!(
            out.status.success(),
            "building xmas-stub failed:
stdout: {}
stderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );

        let xmas_exe = PathBuf::from(env!("CARGO_BIN_EXE_xmas"));
        let exe_name = if cfg!(windows) {
            "xmas-stub.exe"
        } else {
            "xmas-stub"
        };
        let stub = xmas_exe.parent().unwrap().join(exe_name);
        assert!(stub.is_file(), "expected xmas-stub at {}", stub.display());
        stub
    })
}

/// Runs `entry` via `xmas run`, compiles it via `xmas build --stub <xmas-stub>`,
/// executes the resulting standalone binary, and asserts identical stdout & exit 0.
fn assert_run_build_parity(dir: &Path, entry: &Path, expected_stdout: &str) {
    let run_out = xmas()
        .arg("run")
        .arg(entry)
        .current_dir(dir)
        .output()
        .expect("xmas run failed to spawn");
    let (run_stdout, run_stderr) = text(&run_out);
    assert!(
        run_out.status.success(),
        "xmas run failed ({:?}):
stdout: {run_stdout}
stderr: {run_stderr}",
        run_out.status,
    );

    let out_exe = dir.join(if cfg!(windows) { "out.exe" } else { "out.bin" });
    let build_out = xmas()
        .arg("build")
        .arg(entry)
        .arg("-o")
        .arg(&out_exe)
        .arg("--stub")
        .arg(xmas_stub())
        .current_dir(dir)
        .output()
        .expect("xmas build failed to spawn");
    let (build_stdout, build_stderr) = text(&build_out);
    assert!(
        build_out.status.success(),
        "xmas build failed ({:?}):
stdout: {build_stdout}
stderr: {build_stderr}",
        build_out.status,
    );
    assert!(
        out_exe.is_file(),
        "xmas build did not produce {}",
        out_exe.display()
    );

    let aot_out = Command::new(&out_exe)
        .current_dir(dir)
        .output()
        .expect("built AOT executable failed to spawn");
    let (aot_stdout, aot_stderr) = text(&aot_out);
    assert!(
        aot_out.status.success(),
        "AOT executable failed ({:?}):
stdout: {aot_stdout}
stderr: {aot_stderr}",
        aot_out.status,
    );

    assert_eq!(
        run_stdout.trim(),
        expected_stdout,
        "xmas run stdout mismatch"
    );
    assert_eq!(
        aot_stdout.trim(),
        run_stdout.trim(),
        "AOT vs interpreter stdout mismatch"
    );
}

#[test]
fn parity_node_and_xmas_builtins() {
    let dir = scratch("builtins");
    let entry = dir.join("entry.mjs");
    #[cfg(feature = "sqlite")]
    {
        std::fs::write(
            &entry,
            r#"import path from "node:path";
import { Database } from "xmas:sqlite";
const db = new Database(":memory:");
db.exec("CREATE TABLE kv (k TEXT, v TEXT)");
db.prepare("INSERT INTO kv (k, v) VALUES (?, ?)").run("p", path.join("a", "b", "c"));
const row = db.prepare("SELECT v FROM kv WHERE k = ?").get("p");
db.close();
console.log("builtin=" + row.v);
"#,
        )
        .unwrap();
        assert_run_build_parity(&dir, &entry, "builtin=a/b/c");
    }
    #[cfg(not(feature = "sqlite"))]
    {
        std::fs::write(
            &entry,
            r#"import path from "node:path";
console.log("builtin=" + path.join("a", "b", "c"));
"#,
        )
        .unwrap();
        assert_run_build_parity(&dir, &entry, "builtin=a/b/c");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_async_await_and_top_level_await() {
    let dir = scratch("async");
    let entry = dir.join("async_tla.mjs");
    std::fs::write(
        &entry,
        r#"import path from "node:path";
async function compute(x) {
  const doubled = await Promise.resolve(x * 2);
  return doubled;
}
const v = await compute(21);
console.log("tla=" + v + ":" + path.basename("/foo/bar.js"));
"#,
    )
    .unwrap();
    assert_run_build_parity(&dir, &entry, "tla=42:bar.js");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_hybrid_eval_fallback_with_builtins() {
    let dir = scratch("hybrid-eval");
    let entry = dir.join("hybrid.mjs");
    #[cfg(feature = "sqlite")]
    {
        std::fs::write(
            &entry,
            r#"import { Database } from "xmas:sqlite";
function fastAdd(a, b) { return a + b; }
globalThis.__xmasDb = Database;
const fromEval = eval("(() => { const db = new globalThis.__xmasDb(':memory:'); db.exec('CREATE TABLE t (n INT)'); db.prepare('INSERT INTO t VALUES (?)').run(40); const r = db.prepare('SELECT n FROM t').get(); db.close(); return r.n + 2; })()");
console.log("hybrid=" + fromEval + ",fast=" + fastAdd(20, 22));
"#,
        )
        .unwrap();
        assert_run_build_parity(&dir, &entry, "hybrid=42,fast=42");
    }
    #[cfg(not(feature = "sqlite"))]
    {
        std::fs::write(
            &entry,
            r#"import path from "node:path";
function fastAdd(a, b) { return a + b; }
globalThis.__xmasPath = path;
const fromEval = eval("globalThis.__xmasPath.join('x', 'y')");
console.log("hybrid=" + fromEval + ",fast=" + fastAdd(20, 22));
"#,
        )
        .unwrap();
        assert_run_build_parity(&dir, &entry, "hybrid=x/y,fast=42");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_dynamic_import() {
    let dir = scratch("dyn-import");
    let helper = dir.join("helper.mjs");
    std::fs::write(
        &helper,
        "export const answer = 42;
export function greet(name) { return 'hi ' + name; }
",
    )
    .unwrap();
    let entry = dir.join("dyn.mjs");
    let helper_str = helper.to_string_lossy().replace('\\', "/");
    std::fs::write(
        &entry,
        format!(
            r#"async function main() {{
  const mod = await import("{helper_str}");
  console.log("dyn=" + mod.answer + ":" + mod.greet("xmas"));
}}
main();
"#
        ),
    )
    .unwrap();
    assert_run_build_parity(&dir, &entry, "dyn=42:hi xmas");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "wasm")]
#[test]
fn parity_wasm_module() {
    let dir = scratch("wasm");
    let entry = dir.join("wasm.mjs");
    // Minimal valid WebAssembly module exporting add(i32, i32) -> i32
    std::fs::write(
        &entry,
        r#"const raw = atob("AGFzbQEAAAABBwFgAn9/AX8DAgEABwcBA2FkZAAACgkBBwAgACABags=");
const bytes = new Uint8Array(raw.length);
for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
const mod = new WebAssembly.Module(bytes);
const inst = new WebAssembly.Instance(mod);
console.log("wasm_add=" + inst.exports.add(19, 23));
"#,
    )
    .unwrap();
    assert_run_build_parity(&dir, &entry, "wasm_add=42");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(feature = "libc")]
#[test]
fn parity_ffi_dlopen_and_jscallback() {
    let dir = scratch("ffi");
    let entry = dir.join("ffi.mjs");
    let libc_name = if cfg!(target_os = "linux") {
        "libc.so.6"
    } else if cfg!(target_os = "macos") {
        "/usr/lib/libSystem.B.dylib"
    } else {
        "ucrtbase.dll"
    };
    std::fs::write(
        &entry,
        format!(
            r#"import {{ dlopen, ptr, CString, JSCallback, read }} from "xmas:ffi";
const lib = dlopen({libc_name:?}, {{
  strlen: {{ args: ["ptr"], returns: "u64" }},
  qsort: {{ args: ["ptr", "usize", "usize", "function"], returns: "void" }},
}});
const buf = new TextEncoder().encode("hello-xmas ");
const p = ptr(buf);
const len = lib.symbols.strlen(p);
const cmp = new JSCallback((a, b) => read.i32(a) - read.i32(b), {{ args: ["ptr", "ptr"], returns: "i32" }});
const nums = new Int32Array([9, -2, 5, 1]);
lib.symbols.qsort(nums, nums.length, 4, cmp);
cmp.close();
lib.close();
console.log("ffi=" + len + ":" + new CString(p).toString() + ":" + Array.from(nums).join(","));
"#
        ),
    )
    .unwrap();
    assert_run_build_parity(&dir, &entry, "ffi=10:hello-xmas:-2,1,5,9");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parity_single_file_tsx() {
    let dir = scratch("tsx");
    let entry = dir.join("view.tsx");
    std::fs::write(
        &entry,
        r#"function h(tag: string, props: Record<string, unknown> | null, ...children: unknown[]): string {
  const attrs = props ? Object.entries(props).map(([k, v]) => k + "=" + v).join(" ") : "";
  return "<" + tag + (attrs ? " " + attrs : "") + ">" + children.join("") + "</" + tag + ">";
}
const label: string = "hello";
console.log(<div id="root">{label}</div>);
"#,
    )
    .unwrap();
    assert_run_build_parity(&dir, &entry, "<div id=root>hello</div>");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn direct_xmas_runtime_run_aot_image() {
    let source = r#"import path from "node:path";
globalThis.__aot_direct_out = path.join("xmas", "aot", "ok");
"#;
    let (image, _out) = tachyon_aot::compile_source_to_image(
        "direct.mjs",
        source,
        tachyon_aot::SourceKind::JavaScript,
        tachyon_aot::ParseGoal::Module,
        codegen_core::OptimizationLevel::O2,
        0,
    )
    .expect("compile_source_to_image failed");

    let mut rt = libxmasrt::XmasRuntime::new().expect("XmasRuntime::new failed");
    let rc = rt.run_aot_image(&image).expect("run_aot_image failed");
    assert_eq!(rc, 0);
    let val = rt
        .driver_mut()
        .eval("globalThis.__aot_direct_out")
        .expect("eval global failed");
    assert_eq!(
        libxmasrt::testkit::text_of(&val).as_deref(),
        Some("xmas/aot/ok")
    );
}
/// Builds `entry` with `xmas build --stub <xmas-stub>`, copies ONLY the produced binary
/// into a brand-new empty directory (no source files, no node_modules), runs it there,
/// and verifies stdout.
fn assert_standalone_isolated(dir: &Path, entry: &Path, expected_stdout: &str) {
    let out_exe = dir.join(if cfg!(windows) { "app.exe" } else { "app.bin" });
    let build_out = xmas()
        .arg("build")
        .arg(entry)
        .arg("-o")
        .arg(&out_exe)
        .arg("--stub")
        .arg(xmas_stub())
        .current_dir(dir)
        .output()
        .expect("xmas build failed to spawn");
    let (build_stdout, build_stderr) = text(&build_out);
    assert!(
        build_out.status.success(),
        "xmas build failed ({:?}):
stdout: {build_stdout}
stderr: {build_stderr}",
        build_out.status,
    );

    let isolated = scratch("isolated-run");
    let copied = isolated.join(if cfg!(windows) {
        "standalone.exe"
    } else {
        "standalone"
    });
    std::fs::copy(&out_exe, &copied).expect("copy standalone exe");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&copied, std::fs::Permissions::from_mode(0o755));
    }

    let run_out = Command::new(&copied)
        .current_dir(&isolated)
        .output()
        .expect("standalone executable failed to spawn");
    let (stdout, stderr) = text(&run_out);
    let _ = std::fs::remove_dir_all(&isolated);
    assert!(
        run_out.status.success(),
        "standalone executable failed ({:?}):
stdout: {stdout}
stderr: {stderr}",
        run_out.status,
    );
    assert_eq!(stdout.trim(), expected_stdout, "standalone stdout mismatch");
}

#[test]
fn standalone_multi_module_ts_and_tsconfig_paths() {
    let dir = scratch("multi-ts");
    std::fs::create_dir_all(dir.join("src/lib")).unwrap();
    std::fs::write(
        dir.join("tsconfig.json"),
        r#"{ "compilerOptions": { "baseUrl": ".", "paths": { "@lib/*": ["src/lib/*"] } } }"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("src/lib/math.ts"),
        "export const FACTOR: number = 6;
export function mul(a: number, b: number): number { return a * b; }
",
    )
    .unwrap();
    let entry = dir.join("src/entry.ts");
    std::fs::write(
        &entry,
        "import { mul, FACTOR } from '@lib/math';
console.log('multi=' + mul(7, FACTOR));
",
    )
    .unwrap();
    assert_standalone_isolated(&dir, &entry, "multi=42");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standalone_cross_module_tachyon_struct() {
    let dir = scratch("struct-cross");
    std::fs::write(
        dir.join("types.ts"),
        r#"//@tachyon struct
export interface Vec2 {
  x: f64;
  y: f64;
}
"#,
    )
    .unwrap();
    let entry = dir.join("main.ts");
    std::fs::write(
        &entry,
        r#"import type { Vec2 } from "./types";
import unsafe from "tachyon:unsafe";
const sz = unsafe.sizeof<Vec2>();
const offY = unsafe.offsetof<Vec2>("y");
console.log("struct=" + sz + ":" + offY);
"#,
    )
    .unwrap();
    assert_standalone_isolated(&dir, &entry, "struct=16:8");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standalone_esm_cjs_node_modules_and_dynamic_chunks() {
    let dir = scratch("esm-cjs-dyn");
    let pkg = dir.join("node_modules/cjs-pkg");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::write(
        pkg.join("package.json"),
        r#"{ "name": "cjs-pkg", "main": "./index.cjs" }"#,
    )
    .unwrap();
    std::fs::write(
        pkg.join("index.cjs"),
        "const helper = require('./helper.cjs');
module.exports = { compute: (n) => helper.add(n, 10) };
",
    )
    .unwrap();
    std::fs::write(
        pkg.join("helper.cjs"),
        "exports.add = function(a, b) { return a + b; };
",
    )
    .unwrap();
    std::fs::write(
        dir.join("chunk.ts"),
        "export const tag: string = 'chunk-ok';
",
    )
    .unwrap();
    let entry = dir.join("entry.ts");
    std::fs::write(
        &entry,
        r#"import pkg from "cjs-pkg";
const cryptoMod = await import("node:crypto");
const lazy = await import("./chunk");
const hash = cryptoMod.createHash("sha256").update("xmas").digest("hex").slice(0, 8);
console.log("interop=" + pkg.compute(32) + ":" + lazy.tag + ":" + hash.length);
"#,
    )
    .unwrap();
    assert_standalone_isolated(&dir, &entry, "interop=42:chunk-ok:8");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn standalone_http_fetch_fs_crypto() {
    let dir = scratch("http-fetch-fs");
    let entry = dir.join("server_client.ts");
    std::fs::write(
        &entry,
        r#"import http from "node:http";
import fs from "node:fs";
import crypto from "node:crypto";
import os from "node:os";
import path from "node:path";

const tmpFile = path.join(os.tmpdir(), "xmas-aot-fs-" + process.pid + ".txt");
fs.writeFileSync(tmpFile, "hello-fs");
const fsVal = fs.readFileSync(tmpFile, "utf8");
fs.unlinkSync(tmpFile);
const digest = crypto.createHash("sha256").update(fsVal).digest("hex").slice(0, 6);

const server = http.createServer((_req, res) => {
  res.writeHead(200, { "content-type": "text/plain" });
  res.end("ok:" + digest);
});
await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
const addr = server.address();
const port = typeof addr === "object" && addr ? addr.port : 0;
const resp = await fetch("http://127.0.0.1:" + port + "/ping");
const body = await resp.text();
server.close();
console.log("http=" + resp.status + ":" + body + ":" + fsVal);
"#,
    )
    .unwrap();
    assert_standalone_isolated(&dir, &entry, "http=200:ok:c4f3b0:hello-fs");
    let _ = std::fs::remove_dir_all(&dir);
}
