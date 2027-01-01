//! CLI behavior tests for `xmas bundle` (placeholder) and removed `xmas compile`.

use std::process::Command;

fn xmas() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xmas"))
}

#[test]
fn bundle_prints_working_on_it_and_exits_2() {
    let out = xmas()
        .args(["bundle", "foo.ts"])
        .output()
        .expect("run xmas bundle");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stderr.trim() == "working on it" || stdout.trim() == "working on it",
        "expected 'working on it', got stdout={stdout:?} stderr={stderr:?}"
    );
}

#[test]
fn bundle_with_flags_prints_working_on_it_and_exits_2() {
    let out = xmas()
        .args(["bundle", "--outfile", "out.js", "foo.ts"])
        .output()
        .expect("run xmas bundle");
    assert_eq!(out.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(stderr.trim(), "working on it");
}

#[test]
fn compile_subcommand_is_removed() {
    let out = xmas()
        .args(["compile", "foo.ts"])
        .output()
        .expect("run xmas compile");
    assert!(
        !out.status.success(),
        "xmas compile should fail as unknown subcommand"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unrecognized subcommand"),
        "expected unrecognized subcommand error, got: {stderr:?}"
    );
}
