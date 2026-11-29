//! node:readline/promises: node:readline's interface, with await instead of listeners.

const PRELUDE: &str = include_str!("../../js/readline_promises.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("readline/promises prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__readline_promises_module")
        .map_err(|error| format!("__readline_promises_module: {error}"))?;
    let exports = super::collect(driver, &module, &["createInterface", "default"])?;
    super::define_name(driver, "node:readline/promises", exports.clone())?;
    super::define_name(driver, "readline/promises", exports)
}
