//! Integration tests for `xmas run --watch` and `xmas serve --watch`.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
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
            "xmas-watch-test-{prefix}-{}-{id}",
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

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind ephemeral port")
        .local_addr()
        .expect("local_addr")
        .port()
}

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn pid(&self) -> u32 {
        self.0.as_ref().expect("child").id()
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

fn http_get(port: u16, path: &str) -> Result<String, String> {
    let mut stream =
        TcpStream::connect(format!("127.0.0.1:{port}")).map_err(|e| format!("connect: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| format!("timeout: {e}"))?;
    let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("write: {e}"))?;
    let mut buf = String::new();
    stream
        .read_to_string(&mut buf)
        .map_err(|e| format!("read: {e}"))?;
    Ok(buf.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
}

fn wait_for_http_body(port: u16, expected: &str, timeout: Duration) -> String {
    let deadline = Instant::now() + timeout;
    let mut last = String::new();
    while Instant::now() < deadline {
        if let Ok(body) = http_get(port, "/") {
            if body.trim() == expected {
                return body;
            }
            last = body;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    panic!("timed out waiting for HTTP body '{expected}'; last body: '{last}'");
}

#[cfg(target_os = "linux")]
fn count_zombie_children(parent_pid: u32) -> usize {
    let mut zombies = 0;
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let stat_path = entry.path().join("stat");
        let Ok(stat) = std::fs::read_to_string(stat_path) else {
            continue;
        };
        if let Some(after_comm) = stat.rsplit_once(')').map(|(_, rest)| rest.trim()) {
            let mut fields = after_comm.split_whitespace();
            let state = fields.next().unwrap_or("");
            let ppid = fields
                .next()
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            if ppid == parent_pid && state == "Z" {
                zombies += 1;
            }
        }
    }
    zombies
}

#[test]
fn run_watch_entry_file_restarts_cleanly_without_zombies() {
    let dir = TempDir::new("case");
    let entry = dir.path().join("app.ts");
    std::fs::write(
        &entry,
        "console.log('BOOT_V1'); setInterval(() => {}, 60_000);\n",
    )
    .unwrap();

    let mut cmd = Command::new(xmas_bin());
    cmd.arg("run")
        .arg("--watch")
        .arg(&entry)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().expect("spawn xmas run --watch");
    let stdout_rx = spawn_line_reader(child.stdout.take().unwrap());
    let _stderr_rx = spawn_line_reader(child.stderr.take().unwrap());
    let guard = ChildGuard::new(child);

    wait_for_line(&stdout_rx, "BOOT_V1", Duration::from_secs(10));

    // Edit 1: update running script
    std::fs::write(
        &entry,
        "console.log('BOOT_V2'); setInterval(() => {}, 60_000);\n",
    )
    .unwrap();
    wait_for_line(&stdout_rx, "BOOT_V2", Duration::from_secs(10));

    // Edit 2: introduce an error (watcher must stay alive)
    std::fs::write(&entry, "throw new Error('boom');\n").unwrap();
    std::thread::sleep(Duration::from_millis(300));

    // Edit 3: recover cleanly
    std::fs::write(
        &entry,
        "console.log('BOOT_V3'); setInterval(() => {}, 60_000);\n",
    )
    .unwrap();
    wait_for_line(&stdout_rx, "BOOT_V3", Duration::from_secs(10));

    #[cfg(target_os = "linux")]
    assert_eq!(
        count_zombie_children(guard.pid()),
        0,
        "watched supervisor left zombie child processes behind"
    );
}

#[test]
fn run_watch_package_script_restarts_on_edit() {
    let dir = TempDir::new("case");
    let marker = dir.path().join("data.txt");
    std::fs::write(&marker, "ALPHA").unwrap();
    std::fs::write(
        dir.path().join("package.json"),
        r#"{"name":"watch-script-test","version":"1.0.0","scripts":{"dev":"cat data.txt && echo ''"}}"#,
    )
    .unwrap();

    let mut cmd = Command::new(xmas_bin());
    cmd.current_dir(dir.path())
        .arg("run")
        .arg("--watch")
        .arg("dev")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().expect("spawn xmas run --watch dev");
    let stdout_rx = spawn_line_reader(child.stdout.take().unwrap());
    let _stderr_rx = spawn_line_reader(child.stderr.take().unwrap());
    let _guard = ChildGuard::new(child);

    wait_for_line(&stdout_rx, "ALPHA", Duration::from_secs(10));

    std::fs::write(&marker, "BETA").unwrap();
    wait_for_line(&stdout_rx, "BETA", Duration::from_secs(10));
}

#[test]
fn serve_watch_restarts_workers_cleanly_without_port_conflict_or_stale_state() {
    let dir = TempDir::new("case");
    let entry = dir.path().join("server.ts");
    std::fs::write(
        &entry,
        r#"let hits = 0;
export default {
  fetch() {
    hits += 1;
    return new Response("v1:" + hits);
  }
};
"#,
    )
    .unwrap();

    let port = free_port();
    let mut cmd = Command::new(xmas_bin());
    cmd.arg("serve")
        .arg("--watch")
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("--workers")
        .arg("1")
        .arg(&entry)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn().expect("spawn xmas serve --watch");
    let _stdout_rx = spawn_line_reader(child.stdout.take().unwrap());
    let stderr_rx = spawn_line_reader(child.stderr.take().unwrap());
    let _guard = ChildGuard::new(child);

    wait_for_line(&stderr_rx, "listening on", Duration::from_secs(10));
    assert_eq!(
        wait_for_http_body(port, "v1:1", Duration::from_secs(5)),
        "v1:1"
    );
    assert_eq!(http_get(port, "/").unwrap(), "v1:2");

    // Edit 1: reload cleanly -> port reused without EADDRINUSE and hits resets to 1
    std::fs::write(
        &entry,
        r#"let hits = 0;
export default {
  fetch() {
    hits += 1;
    return new Response("v2:" + hits);
  }
};
"#,
    )
    .unwrap();
    wait_for_line(&stderr_rx, "restarted on", Duration::from_secs(10));
    assert_eq!(
        wait_for_http_body(port, "v2:1", Duration::from_secs(5)),
        "v2:1"
    );

    // Edit 2: syntax error must not crash the watcher
    std::fs::write(&entry, "export default { fetch( { };\n").unwrap();
    wait_for_line(&stderr_rx, "reload failed", Duration::from_secs(10));

    // Edit 3: recover cleanly on the same port
    std::fs::write(
        &entry,
        r#"let hits = 0;
export default {
  fetch() {
    hits += 1;
    return new Response("v3:" + hits);
  }
};
"#,
    )
    .unwrap();
    wait_for_line(&stderr_rx, "restarted on", Duration::from_secs(10));
    assert_eq!(
        wait_for_http_body(port, "v3:1", Duration::from_secs(5)),
        "v3:1"
    );
}
