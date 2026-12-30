//! End-to-end integration tests for `xmas build` + `xmas-stub` linkerless AOT parity
//! against `xmas run` (interpreter mode), plus direct `XmasRuntime::run_aot_image`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;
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
        let out = cmd.output().expect("failed to invoke cargo build for xmas-stub");
        assert!(
            out.status.success(),
            "building xmas-stub failed:
stdout: {}
stderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );

        let xmas_exe = PathBuf::from(env!("CARGO_BIN_EXE_xmas"));
        let exe_name = if cfg!(windows) { "xmas-stub.exe" } else { "xmas-stub" };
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
    assert!(out_exe.is_file(), "xmas build did not produce {}", out_exe.display());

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

    assert_eq!(run_stdout.trim(), expected_stdout, "xmas run stdout mismatch");
    assert_eq!(aot_stdout.trim(), run_stdout.trim(), "AOT vs interpreter stdout mismatch");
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

#[cfg(feature = "compile")]
#[test]
fn parity_multifile_ts_and_node_modules_from_separate_cwd() {
    let src_dir = scratch("multifile-src");
    let run_dir = scratch("multifile-run");

    std::fs::write(
        src_dir.join("dep.ts"),
        "export function add(a: number, b: number): number { return a + b; }
export const label: string = 'ts-dep';
",
    )
    .unwrap();

    let pkg_dir = src_dir.join("node_modules").join("mini-math");
    std::fs::create_dir_all(&pkg_dir).unwrap();
    std::fs::write(
        pkg_dir.join("package.json"),
        r#"{ "name": "mini-math", "type": "module", "main": "index.js" }"#,
    )
    .unwrap();
    std::fs::write(
        pkg_dir.join("index.js"),
        "export function mul(a, b) { return a * b; }
",
    )
    .unwrap();

    let entry = src_dir.join("entry.ts");
    std::fs::write(
        &entry,
        r#"import path from "node:path";
import { add, label } from "./dep.ts";
import { mul } from "mini-math";
const total: number = mul(add(2, 5), 6);
console.log(label + "=" + total + ":" + path.join("x", "y"));
"#,
    )
    .unwrap();

    let run_out = xmas()
        .arg("run")
        .arg(&entry)
        .current_dir(&src_dir)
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

    let out_exe = run_dir.join(if cfg!(windows) { "bundled.exe" } else { "bundled.bin" });
    let build_out = xmas()
        .arg("build")
        .arg(&entry)
        .arg("-o")
        .arg(&out_exe)
        .arg("--stub")
        .arg(xmas_stub())
        .current_dir(&src_dir)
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

    // Remove source tree before running the built binary from an isolated directory
    // so ./dep.ts and node_modules cannot accidentally resolve from disk.
    let _ = std::fs::remove_dir_all(&src_dir);

    let aot_out = Command::new(&out_exe)
        .current_dir(&run_dir)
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

    assert_eq!(run_stdout.trim(), "ts-dep=42:x/y");
    assert_eq!(aot_stdout.trim(), run_stdout.trim());

    let _ = std::fs::remove_dir_all(&run_dir);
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
    assert_eq!(libxmasrt::testkit::text_of(&val).as_deref(), Some("xmas/aot/ok"));
}
