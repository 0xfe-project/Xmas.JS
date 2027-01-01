//! Integration tests for `process.stdin`, binary `process.stdout`/`stderr` writes,
//! per-descriptor `child_process.spawn` `stdio` options, and CLI `-e`/`--eval`.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

fn xmas() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xmas"))
}

#[test]
fn eval_forwards_argv_after_double_dash_and_exit_code() {
    let out = xmas()
        .args([
            "-e",
            "console.log(JSON.stringify(process.argv.slice(1)))",
            "--",
            "--env-prefix",
            "keep-arg",
            "--",
            "end",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run xmas -e");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(stdout.trim(), r#"["--env-prefix","keep-arg","--","end"]"#);

    let exit = xmas()
        .args(["--eval", "process.exit(42)"])
        .stdin(Stdio::null())
        .status()
        .expect("run xmas --eval exit");
    assert_eq!(exit.code(), Some(42));
}

#[test]
fn stdout_write_preserves_uint8array_bytes() {
    let out = xmas()
        .args([
            "-e",
            "process.stdout.write(new TextEncoder().encode('{\"ok\":true}\\n'))",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run xmas -e stdout Uint8Array");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "{\"ok\":true}\n");
}

#[test]
fn process_stdin_streams_utf8_and_buffer_and_ends_on_eof() {
    let mut child = xmas()
        .args([
            "-e",
            "import process from 'node:process'; \
             process.stdin.setEncoding('utf8'); \
             let buf = ''; \
             process.stdin.on('data', (c) => { buf += c; }); \
             process.stdin.on('end', () => { process.stdout.write('got:' + buf); });",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn xmas stdin utf8");

    {
        let mut stdin = child.stdin.take().expect("stdin");
        stdin.write_all(b"hello ").expect("write 1");
        stdin.write_all(b"world\n").expect("write 2");
    }
    let out = child.wait_with_output().expect("wait");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "got:hello world\n");

    let mut raw_child = xmas()
        .args([
            "-e",
            "import { Buffer } from 'node:buffer'; \
             const parts = []; \
             process.stdin.on('data', (c) => parts.push(Buffer.from(c))); \
             process.stdin.on('end', () => { \
               const text = Buffer.concat(parts).toString('utf8'); \
               console.log(parts.every((p) => Buffer.isBuffer(p)) + ':' + text); \
             });",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn xmas stdin buffer");
    {
        let mut stdin = raw_child.stdin.take().expect("stdin");
        stdin.write_all(b"raw-bytes").expect("write raw");
    }
    let raw_out = raw_child.wait_with_output().expect("wait raw");
    assert!(
        raw_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&raw_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&raw_out.stdout).trim(),
        "true:raw-bytes"
    );
}

#[test]
fn process_stdin_pause_releases_event_loop() {
    let mut child = xmas()
        .args([
            "-e",
            "const fn = () => {}; \
             process.stdin.on('data', fn); \
             setTimeout(() => { process.stdin.off('data', fn); console.log('released'); }, 20);",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn");
    // Keep parent write end open while child detaches its listener.
    let _hold_stdin = child.stdin.take().expect("stdin");
    let mut stdout = String::new();
    child
        .stdout
        .take()
        .expect("stdout")
        .read_to_string(&mut stdout)
        .expect("read stdout");
    let status = child.wait().expect("wait");
    assert!(status.success());
    assert_eq!(stdout.trim(), "released");
}

#[test]
fn child_process_inherits_stdin_to_grandchild() {
    let mut wrapper = xmas()
        .args([
            "-e",
            "import { spawn } from 'node:child_process'; \
             const child = spawn(process.execPath, ['-e', \
               \"process.stdin.setEncoding('utf8'); let s=''; process.stdin.on('data', d=>s+=d); process.stdin.on('end', ()=>process.stdout.write('echo:' + s));\"\
             ], { stdio: ['inherit', 'pipe', 'pipe'] }); \
             let out = ''; \
             child.stdout.on('data', (d) => { out += Buffer.from(d).toString('utf8'); }); \
             child.on('close', (code) => { process.stdout.write(out); process.exit(code ?? 1); });",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn wrapper");
    {
        let mut stdin = wrapper.stdin.take().expect("stdin");
        stdin.write_all(b"through-inherit").expect("write");
    }
    let out = wrapper.wait_with_output().expect("wait wrapper");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), "echo:through-inherit");
}

#[cfg(unix)]
#[test]
fn child_process_forwards_sigterm_to_eval_child() {
    let out = xmas()
        .args([
            "-e",
            "import { spawn } from 'node:child_process'; \
             const c = spawn(process.execPath, ['-e', \"console.log('READY'); setInterval(() => {}, 10000);\"], { stdio: ['pipe', 'pipe', 'pipe'] }); \
             let s = ''; \
             c.stdout.on('data', (d) => { s += Buffer.from(d).toString('utf8'); if (s.includes('READY')) c.kill('SIGTERM'); }); \
             c.on('close', (code, sig) => { console.log(String(code) + ':' + String(sig)); });",
        ])
        .stdin(Stdio::null())
        .output()
        .expect("run signal test");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "null:SIGTERM");
}

#[test]
fn script_preload_runs_before_entry_and_strips_flag_from_argv() {
    let dir = std::env::temp_dir().join(format!("xmas-preload-script-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let preload = dir.join("pre.ts");
    let entry = dir.join("main.ts");
    std::fs::write(
        &preload,
        "globalThis.__preOrder = (globalThis.__preOrder || '') + 'pre:';\n",
    )
    .unwrap();
    std::fs::write(
        &entry,
        "import process from 'node:process'; console.log(globalThis.__preOrder + JSON.stringify(process.argv.slice(2)));\n",
    )
    .unwrap();
    let out = xmas()
        .arg("--preload")
        .arg(&preload)
        .arg(&entry)
        .arg("--port")
        .arg("0")
        .output()
        .expect("run script with preload");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        r#"pre:["--port","0"]"#
    );
}

#[test]
fn parallel_test_runner_runs_multiple_files_and_supports_preloads() {
    let dir = std::env::temp_dir().join(format!("xmas-parallel-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("pre.ts"), "globalThis.__pre = 42;\n").unwrap();
    std::fs::write(
        dir.join("a.test.ts"),
        "import { test, expect } from 'xmas:test';\ntest('a1', () => { expect((globalThis as any).__pre).toBe(42); });\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.test.ts"),
        "import { test, expect } from 'xmas:test';\ntest('b1', () => { expect(2 + 2).toBe(4); });\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("sub-a.test.ts"),
        "import { test, expect } from 'xmas:test';\ntest('sa', () => { expect(1).toBe(1); });\n",
    )
    .unwrap();

    let out = xmas()
        .current_dir(&dir)
        .args(["--preload", "pre.ts", "test", "--concurrency", "2"])
        .stdin(Stdio::null())
        .output()
        .expect("run xmas test --concurrency 2");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("3 pass"), "stdout:\n{stdout}");
    assert!(stdout.contains("0 fail"), "stdout:\n{stdout}");
    assert!(stdout.contains("across 3 files."), "stdout:\n{stdout}");
}

#[cfg(unix)]
#[test]
fn mkdir_mode_700_is_preserved_under_umask_022() {
    let dir = std::env::temp_dir().join(format!("xmas-mkdir-umask-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let script = format!(
        "import fs, {{ promises as fsp }} from 'node:fs';\n\
         fs.mkdirSync({d1:?}, {{ recursive: true, mode: 0o700 }});\n\
         await fsp.mkdir({d2:?}, {{ recursive: true, mode: 0o700 }});\n\
         console.log((fs.statSync({d1:?}).mode & 0o777).toString(8) + ':' + (fs.statSync({d2:?}).mode & 0o777).toString(8));\n",
        d1 = dir.join("a/sub1"),
        d2 = dir.join("b/sub2"),
    );
    let out = Command::new("/bin/sh")
        .args(["-c", "umask 022 && exec \"$0\" -e \"$1\""])
        .arg(env!("CARGO_BIN_EXE_xmas"))
        .arg(script)
        .stdin(Stdio::null())
        .output()
        .expect("run umask 022 test");
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert_eq!(stdout.trim(), "700:700");
}

#[test]
fn worker_runner_does_not_hang_on_grandchild_holding_stdio() {
    let dir = std::env::temp_dir().join(format!("xmas-worker-eof-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.test.ts"),
        "import { spawn } from 'node:child_process';\n\
         import { tmpdir } from 'node:os';\n\
         import { test, expect } from 'xmas:test';\n\
         test('spawns grandchild inheriting stdio', () => {\n\
           const c = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 8000)'], {\n\
             cwd: tmpdir(),\n\
             stdio: ['ignore', 'inherit', 'inherit'],\n\
             detached: true,\n\
           });\n\
           c.unref();\n\
           expect(typeof c.pid).toBe('number');\n\
         });\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("b.test.ts"),
        "import { test, expect } from 'xmas:test';\n\
         test('second file', () => { expect(1).toBe(1); });\n",
    )
    .unwrap();

    let started = std::time::Instant::now();
    let out = xmas()
        .current_dir(&dir)
        .args(["test", "--concurrency", "2"])
        .stdin(Stdio::null())
        .output()
        .expect("run xmas test --concurrency 2");
    let elapsed = started.elapsed();
    let _ = std::fs::remove_dir_all(&dir);
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.contains("2 pass"), "stdout:\n{stdout}");
    assert!(stdout.contains("0 fail"), "stdout:\n{stdout}");
    assert!(
        elapsed < std::time::Duration::from_secs(6),
        "test runner blocked {elapsed:?} waiting for grandchild pipe EOF"
    );
}

#[test]
fn detached_grandchild_does_not_hold_parent_stdout_pipe() {
    let script = r#"
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { tmpdir } from 'node:os';
import process from 'node:process';

if (process.env.CHILD_ROLE === 'child') {
  const grand = spawn(process.execPath, ['-e', 'setTimeout(() => {}, 10000)'], {
    cwd: tmpdir(),
    stdio: 'ignore',
    detached: true,
    windowsHide: true,
  });
  grand.unref();
  process.stdout.write(JSON.stringify({ pid: grand.pid }) + '\n');
  process.exit(0);
}

const started = Date.now();
const child = spawn(process.execPath, ['-e', process.env.SELF_SCRIPT], {
  cwd: tmpdir(),
  stdio: ['ignore', 'pipe', 'inherit'],
  env: { ...process.env, CHILD_ROLE: 'child' },
});
let out = '';
child.stdout.on('data', (chunk) => { out += String(chunk); });
const [code] = await once(child, 'close');
const elapsed = Date.now() - started;
let pid = 0;
try {
  pid = JSON.parse(out.trim()).pid;
} finally {
  if (pid > 0) {
    try { process.kill(pid); } catch {}
  }
}
if (code !== 0) throw new Error('child exited ' + code);
if (elapsed >= 3000) throw new Error('parent blocked ' + elapsed + 'ms on close');
console.log('ok:' + elapsed);
"#;
    let out = xmas()
        .env("SELF_SCRIPT", script)
        .args(["-e", script])
        .stdin(Stdio::null())
        .output()
        .expect("run detached_grandchild_does_not_hold_parent_stdout_pipe");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "stdout:\n{stdout}\nstderr:\n{stderr}");
    assert!(stdout.trim().starts_with("ok:"), "stdout:\n{stdout}");
}
