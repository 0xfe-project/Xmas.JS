//! End-to-end integration tests for `xmas run --hmr`.

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

fn xmas_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_xmas"))
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "xmas-hmr-test-{prefix}-{}-{id}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create tempdir");
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            #[cfg(unix)]
            {
                let pid = child.id();
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn spawn_line_reader<R: Read + Send + 'static>(stream: R) -> mpsc::Receiver<String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let reader = BufReader::new(stream);
        for line in reader.lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

fn wait_for_line(rx: &mpsc::Receiver<String>, needle: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(remaining.min(Duration::from_millis(50))) {
            Ok(line) => {
                if line.contains(needle) {
                    return line;
                }
                seen.push(line);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    panic!("timed out waiting for '{needle}'; saw lines: {seen:?}");
}

fn spawn_hmr(
    entry: &std::path::Path,
) -> (ChildGuard, mpsc::Receiver<String>, mpsc::Receiver<String>) {
    let mut cmd = Command::new(xmas_bin());
    cmd.arg("run")
        .arg("--hmr")
        .arg(entry)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().expect("spawn xmas run --hmr");
    let stdout_rx = spawn_line_reader(child.stdout.take().unwrap());
    let stderr_rx = spawn_line_reader(child.stderr.take().unwrap());
    (ChildGuard::new(child), stdout_rx, stderr_rx)
}

#[test]
fn hmr_self_accept_swaps_exports_preserves_state_and_runs_dispose() {
    let dir = TempDir::new("self-accept");
    let greeter = dir.path().join("greeter.ts");
    let entry = dir.path().join("entry.ts");

    std::fs::write(
        &greeter,
        r#"export function greet(name: string): string {
  return "v1:" + name;
}
if (import.meta.hot) {
  import.meta.hot.accept();
  import.meta.hot.dispose((data) => {
    data.disposed = (data.disposed || 0) + 1;
    console.log("DISPOSED:" + data.disposed);
  });
}
"#,
    )
    .unwrap();

    std::fs::write(
        &entry,
        r#"import { greet } from "./greeter.ts";
let ticks = 0;
console.log("INIT:" + greet("world"));
setInterval(() => {
  ticks += 1;
  console.log("TICK:" + ticks + ":" + greet("world"));
}, 40);
"#,
    )
    .unwrap();

    let (_guard, stdout_rx, _stderr_rx) = spawn_hmr(&entry);
    wait_for_line(&stdout_rx, "INIT:v1:world", Duration::from_secs(10));
    wait_for_line(&stdout_rx, "TICK:2:v1:world", Duration::from_secs(10));

    // Edit greeter.ts -> should hot-swap greet() in place without resetting `ticks`.
    std::fs::write(
        &greeter,
        r#"export function greet(name: string): string {
  return "v2:" + name;
}
if (import.meta.hot) {
  import.meta.hot.accept();
  import.meta.hot.dispose((data) => {
    data.disposed = (data.disposed || 0) + 1;
    console.log("DISPOSED:" + data.disposed);
  });
}
"#,
    )
    .unwrap();

    wait_for_line(&stdout_rx, "DISPOSED:1", Duration::from_secs(10));
    let line = wait_for_line(&stdout_rx, ":v2:world", Duration::from_secs(10));
    let tick_num: u64 = line
        .split(':')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    assert!(
        tick_num >= 2,
        "expected preserved state (ticks >= 2), got line: {line}"
    );
}

#[test]
fn hmr_dep_accept_notifies_importer_with_new_module() {
    let dir = TempDir::new("dep-accept");
    let dep = dir.path().join("dep.ts");
    let entry = dir.path().join("entry.ts");

    std::fs::write(
        &dep,
        "export const value = 'ONE';
",
    )
    .unwrap();
    std::fs::write(
        &entry,
        r#"import { value } from "./dep.ts";
let bootCount = 0;
bootCount += 1;
console.log("START:" + bootCount + ":" + value);
if (import.meta.hot) {
  import.meta.hot.accept("./dep.ts", (mod) => {
    console.log("ACCEPTED:" + bootCount + ":" + mod?.value + ":" + value);
  });
}
setInterval(() => {}, 60_000);
"#,
    )
    .unwrap();

    let (_guard, stdout_rx, _stderr_rx) = spawn_hmr(&entry);
    wait_for_line(&stdout_rx, "START:1:ONE", Duration::from_secs(10));

    std::fs::write(
        &dep,
        "export const value = 'TWO';
",
    )
    .unwrap();
    wait_for_line(&stdout_rx, "ACCEPTED:1:TWO:TWO", Duration::from_secs(10));
}

#[test]
fn hmr_without_accept_boundary_falls_back_to_clean_restart() {
    let dir = TempDir::new("fallback");
    let plain = dir.path().join("plain.ts");
    let entry = dir.path().join("entry.ts");

    std::fs::write(
        &plain,
        "export const msg = 'M1';
",
    )
    .unwrap();
    std::fs::write(
        &entry,
        r#"import { msg } from "./plain.ts";
console.log("BOOT:" + msg);
setInterval(() => {}, 60_000);
"#,
    )
    .unwrap();

    let (_guard, stdout_rx, stderr_rx) = spawn_hmr(&entry);
    wait_for_line(&stdout_rx, "BOOT:M1", Duration::from_secs(10));

    std::fs::write(
        &plain,
        "export const msg = 'M2';
",
    )
    .unwrap();
    wait_for_line(
        &stderr_rx,
        "falling back to full restart",
        Duration::from_secs(10),
    );
    wait_for_line(&stdout_rx, "BOOT:M2", Duration::from_secs(10));
}
