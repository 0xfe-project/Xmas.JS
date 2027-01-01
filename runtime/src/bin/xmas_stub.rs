//! Prebuilt linkerless AOT runtime host binary (`xmas-stub`).
//!
//! `xmas build` appends a `Tachyon Image v1` + 16-byte `TACHEND1` EOF trailer
//! directly to a copy of this binary — zero `clang` / `ld` invocation required.
//!
//! At startup, `xmas-stub` initializes the exact same `libxmasrt::XmasRuntime`
//! (built-in `xmas:*` / `node:*` modules, `ModuleLoader`, `tokio::task::LocalSet`)
//! used by `xmas run`, then executes the embedded image inside it.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut rt = match libxmasrt::XmasRuntime::new_standalone() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("xmas-stub init error: {err}");
            return ExitCode::from(1);
        }
    };
    match rt.run_embedded_aot_image() {
        Ok(rc) => ExitCode::from(rc as u8),
        Err(err) => {
            eprintln!("xmas-stub error: {err}");
            ExitCode::from(1)
        }
    }
}
