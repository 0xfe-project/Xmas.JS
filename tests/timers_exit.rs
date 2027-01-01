//! End to end, through the built binary: a timer that was cleared or unref'd does not keep the
//! process alive, and one that was not still fires.
//!
//! The timers here are 30 seconds long and the bound is a few seconds, so a process that waits for
//! a timer it should have forgotten fails by a wide margin, while a slow CI machine starting a
//! debug binary does not.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const BOUND: Duration = Duration::from_secs(5);
const KILL: Duration = Duration::from_secs(40);

struct Outcome {
    code: Option<i32>,
    stdout: String,
    elapsed: Duration,
}

fn run(name: &str, source: &str) -> Outcome {
    let dir = std::env::temp_dir().join(format!("xmas-timers-exit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script: PathBuf = dir.join(format!("{name}.js"));
    std::fs::write(&script, source).unwrap();

    let started = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_xmas"))
        .arg(&script)
        .current_dir(&dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > KILL {
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let elapsed = started.elapsed();
    let output = child.wait_with_output().unwrap();
    Outcome {
        code: status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        elapsed,
    }
}

fn exits_promptly(name: &str, source: &str) -> Outcome {
    let outcome = run(name, source);
    assert_eq!(outcome.code, Some(0), "{name}: {}", outcome.stdout);
    assert!(
        outcome.elapsed < BOUND,
        "{name}: took {:?}, the cleared or unref'd timer kept the process alive",
        outcome.elapsed
    );
    outcome
}

#[test]
fn cleared_timeout_lets_the_process_exit() {
    exits_promptly(
        "clear_timeout",
        "const a = setTimeout(() => console.log('fired'), 30000); clearTimeout(a);",
    );
}

#[test]
fn cleared_interval_lets_the_process_exit() {
    exits_promptly(
        "clear_interval",
        "const a = setInterval(() => console.log('fired'), 30000); clearInterval(a);",
    );
}

#[test]
fn clearing_by_number_lets_the_process_exit() {
    exits_promptly(
        "clear_number",
        "const a = setTimeout(() => console.log('fired'), 30000); clearTimeout(Number(a));",
    );
}

#[test]
fn clearing_from_another_timer_lets_the_process_exit() {
    let outcome = exits_promptly(
        "clear_later",
        "const a = setTimeout(() => console.log('fired'), 30000);
         setTimeout(() => { clearTimeout(a); console.log('cleared'); }, 50);",
    );
    assert!(outcome.stdout.contains("cleared"), "{}", outcome.stdout);
    assert!(!outcome.stdout.contains("fired"), "{}", outcome.stdout);
}

#[test]
fn unrefd_timers_do_not_keep_the_process_alive() {
    let outcome = exits_promptly(
        "unref",
        "setTimeout(() => console.log('timeout fired'), 30000).unref();
         setInterval(() => console.log('interval fired'), 30000).unref();
         const t = setTimeout(() => {}, 30000);
         t.unref();
         console.log('hasRef', t.hasRef());",
    );
    assert!(
        outcome.stdout.contains("hasRef false"),
        "{}",
        outcome.stdout
    );
    assert!(!outcome.stdout.contains("fired"), "{}", outcome.stdout);
}

#[test]
fn unrefd_timer_still_fires_while_something_else_holds_the_loop() {
    let outcome = exits_promptly(
        "unref_alive",
        "setTimeout(() => console.log('unrefd fired'), 20).unref();
         setTimeout(() => console.log('keeper fired'), 200);",
    );
    assert!(
        outcome.stdout.contains("unrefd fired"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("keeper fired"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn timers_that_are_not_cleared_still_fire() {
    let outcome = exits_promptly(
        "fires",
        "const started = Date.now();
         const t = setTimeout(() => console.log('reffed fired', Date.now() - started >= 250), 300);
         t.unref();
         t.ref();
         let n = 0;
         const i = setInterval(() => { n++; if (n === 3) { clearInterval(i); console.log('ticks', n); } }, 20);",
    );
    assert!(
        outcome.stdout.contains("reffed fired true"),
        "{}",
        outcome.stdout
    );
    assert!(outcome.stdout.contains("ticks 3"), "{}", outcome.stdout);
}

#[test]
fn refresh_restarts_the_timer() {
    let outcome = exits_promptly(
        "refresh",
        "const started = Date.now();
         const t = setTimeout(() => console.log('refreshed fired', Date.now() - started >= 450), 300);
         setTimeout(() => t.refresh(), 200);",
    );
    assert!(
        outcome.stdout.contains("refreshed fired true"),
        "{}",
        outcome.stdout
    );
}
