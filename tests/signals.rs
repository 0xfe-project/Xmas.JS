//! process.on('SIGTERM' | 'SIGINT' | 'SIGHUP'): the built binary, a real signal, a real exit code.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

/// A script file in a directory of its own, removed with it.
struct Script {
    dir: PathBuf,
    path: PathBuf,
}

impl Script {
    fn new(name: &str, source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("xmas-signals-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join(format!("{name}.mjs"));
        std::fs::write(&path, source).expect("write script");
        Script { dir, path }
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Run {
    child: Child,
    stdout: BufReader<ChildStdout>,
    seen: String,
}

impl Run {
    fn start(script: &Script) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_xmas"))
            .arg(&script.path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("spawn xmas");
        let stdout = BufReader::new(child.stdout.take().expect("stdout"));
        Run {
            child,
            stdout,
            seen: String::new(),
        }
    }

    /// Read lines until `line` has been printed.
    fn expect_line(&mut self, line: &str) {
        let mut next = String::new();
        loop {
            next.clear();
            let read = self.stdout.read_line(&mut next).expect("read stdout");
            assert!(
                read > 0,
                "the program ended before printing {line:?}; it printed {:?}",
                self.seen
            );
            self.seen.push_str(&next);
            if next.trim_end() == line {
                return;
            }
        }
    }

    fn kill(&self, signal: libc::c_int) {
        let status = unsafe { libc::kill(self.child.id() as libc::pid_t, signal) };
        assert_eq!(status, 0, "kill failed");
    }

    /// The whole stdout and how the process ended: Ok(code) or Err(signal).
    fn finish(mut self) -> (String, Result<i32, i32>) {
        let mut rest = String::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait") {
                break status;
            }
            if Instant::now() > deadline {
                let _ = self.child.kill();
                panic!("xmas did not exit; it printed {:?}", self.seen);
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        self.stdout.read_to_string(&mut rest).expect("read stdout");
        self.seen.push_str(&rest);
        use std::os::unix::process::ExitStatusExt;
        let ended = match status.code() {
            Some(code) => Ok(code),
            None => Err(status.signal().expect("signal")),
        };
        (self.seen, ended)
    }
}

const CATCH: &str = r#"import process from "node:process";
process.on("__SIG__", (name, number) => {
  process.stdout.write("CAUGHT_" + name + " " + (typeof number) + "\n");
  process.exit(0);
});
process.stdout.write("READY\n");
setInterval(() => {}, 1000);
"#;

fn caught(name: &str, signal: libc::c_int) {
    let script = Script::new(&name.to_lowercase(), &CATCH.replace("__SIG__", name));
    let mut run = Run::start(&script);
    run.expect_line("READY");
    run.kill(signal);
    let (out, ended) = run.finish();
    assert_eq!(out, format!("READY\nCAUGHT_{name} number\n"));
    assert_eq!(ended, Ok(0));
}

#[test]
fn sigterm_reaches_its_listener() {
    caught("SIGTERM", libc::SIGTERM);
}

#[test]
fn sigint_reaches_its_listener() {
    caught("SIGINT", libc::SIGINT);
}

#[test]
fn sighup_reaches_its_listener() {
    caught("SIGHUP", libc::SIGHUP);
}

/// The repro from the issue, as written.
#[test]
fn the_reported_script() {
    let script = Script::new(
        "repro",
        r#"import process from "node:process";
process.on("SIGTERM", () => { process.stdout.write("CAUGHT_SIGTERM\n"); process.exit(0); });
process.stdout.write("READY\n");
setInterval(() => {}, 1000);
"#,
    );
    let mut run = Run::start(&script);
    run.expect_line("READY");
    run.kill(libc::SIGTERM);
    let (out, ended) = run.finish();
    assert_eq!(out, "READY\nCAUGHT_SIGTERM\n");
    assert_eq!(ended, Ok(0));
}

/// A listener that was taken off again leaves SIGTERM to its default: the kernel ends the process.
#[test]
fn off_restores_the_default() {
    let script = Script::new(
        "off",
        r#"import process from "node:process";
const listener = () => { process.stdout.write("SHOULD_NOT_RUN\n"); };
process.on("SIGTERM", listener);
process.off("SIGTERM", listener);
process.stdout.write("READY\n");
setInterval(() => {}, 1000);
"#,
    );
    let mut run = Run::start(&script);
    run.expect_line("READY");
    run.kill(libc::SIGTERM);
    let (out, ended) = run.finish();
    assert_eq!(out, "READY\n");
    assert_eq!(ended, Err(libc::SIGTERM));
}

/// removeAllListeners does the same.
#[test]
fn remove_all_listeners_restores_the_default() {
    let script = Script::new(
        "remove-all",
        r#"import process from "node:process";
process.on("SIGTERM", () => { process.stdout.write("SHOULD_NOT_RUN\n"); });
process.on("SIGTERM", () => { process.stdout.write("SHOULD_NOT_RUN\n"); });
process.removeAllListeners("SIGTERM");
process.stdout.write("READY\n");
setInterval(() => {}, 1000);
"#,
    );
    let mut run = Run::start(&script);
    run.expect_line("READY");
    run.kill(libc::SIGTERM);
    let (out, ended) = run.finish();
    assert_eq!(out, "READY\n");
    assert_eq!(ended, Err(libc::SIGTERM));
}

/// once runs for the first signal only; the second one finds no listener and ends the process.
#[test]
fn once_runs_once() {
    let script = Script::new(
        "once",
        r#"import process from "node:process";
process.once("SIGTERM", () => { process.stdout.write("ONCE\n"); });
process.stdout.write("READY\n");
setInterval(() => {}, 1000);
"#,
    );
    let mut run = Run::start(&script);
    run.expect_line("READY");
    run.kill(libc::SIGTERM);
    run.expect_line("ONCE");
    run.kill(libc::SIGTERM);
    let (out, ended) = run.finish();
    assert_eq!(out, "READY\nONCE\n");
    assert_eq!(ended, Err(libc::SIGTERM));
}

/// A signal listener does not keep the program alive, as in Node.
#[test]
fn a_listener_does_not_keep_the_loop_alive() {
    let script = Script::new(
        "idle",
        r#"import process from "node:process";
process.on("SIGTERM", () => {});
process.stdout.write("DONE\n");
"#,
    );
    let run = Run::start(&script);
    let (out, ended) = run.finish();
    assert_eq!(out, "DONE\n");
    assert_eq!(ended, Ok(0));
}

/// SIGKILL and SIGSTOP cannot be caught; Node throws when a listener is added, and so does this.
#[test]
fn sigkill_and_sigstop_refuse_a_listener() {
    let script = Script::new(
        "refuse",
        r#"import process from "node:process";
for (const name of ["SIGKILL", "SIGSTOP"]) {
  try {
    process.on(name, () => {});
    process.stdout.write(name + " accepted\n");
  } catch (error) {
    process.stdout.write(name + " " + error.code + " " + error.syscall + " " + process.listenerCount(name) + "\n");
  }
}
"#,
    );
    let run = Run::start(&script);
    let (out, ended) = run.finish();
    assert_eq!(
        out,
        "SIGKILL EINVAL uv_signal_start 0\nSIGSTOP EINVAL uv_signal_start 0\n"
    );
    assert_eq!(ended, Ok(0));
}

/// The listener runs promptly even while the loop sleeps on a long timer.
#[test]
fn a_signal_does_not_wait_for_the_next_timer() {
    let script = Script::new(
        "prompt",
        r#"import process from "node:process";
process.on("SIGUSR1", () => { process.stdout.write("USR1\n"); process.exit(0); });
process.stdout.write("READY\n");
setTimeout(() => { process.stdout.write("TIMEOUT\n"); }, 30000);
"#,
    );
    let mut run = Run::start(&script);
    run.expect_line("READY");
    let sent = Instant::now();
    run.kill(libc::SIGUSR1);
    let (out, ended) = run.finish();
    assert!(
        sent.elapsed() < Duration::from_secs(10),
        "took {:?}",
        sent.elapsed()
    );
    assert_eq!(out, "READY\nUSR1\n");
    assert_eq!(ended, Ok(0));
}
