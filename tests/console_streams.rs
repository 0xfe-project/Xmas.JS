//! End to end: the built `xmas` binary writes console output the way Node does. A line is exactly
//! the formatted text plus a newline (no `[log]` prefix), log goes to stdout and error to stderr,
//! so stdout can carry a protocol such as JSON lines.

use std::process::Command;

#[test]
fn console_log_is_bare_stdout_and_error_is_stderr() {
    let dir = std::env::temp_dir().join(format!("xmas-console-streams-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let script = dir.join("x.js");
    std::fs::write(
        &script,
        "console.log('{\"a\":1}'); console.error('oops');\n",
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_xmas"))
        .arg(&script)
        .output()
        .expect("run xmas");
    let _ = std::fs::remove_dir_all(&dir);

    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "{\"a\":1}\n");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "oops\n");
}
