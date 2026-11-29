//! node:readline: createInterface that reads lines from a stream.
//!
//! Used by oar to split a credential pipe and a bridge stdin into lines. The
//! whole thing is JS; this file only injects it and registers the module.

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/readline.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .eval(PRELUDE)
        .map_err(|error| format!("readline.js: {error}"))?;
    let module = driver
        .eval("globalThis.__readline_module")
        .map_err(|error| format!("readline module: {error}"))?;
    let names = ["default", "createInterface", "Interface"];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "readline", exports)
}
