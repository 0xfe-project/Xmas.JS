//! node:querystring: parse and stringify form encoding, the way Node spells it.
//!
//! Nothing here reaches the host: it is string work, so the module is one JS file and a definition.

const PRELUDE: &str = include_str!("../../js/querystring.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("querystring prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__querystring_module")
        .map_err(|error| format!("__querystring_module: {error}"))?;
    let names = ["parse", "stringify", "escape", "unescape", "default"];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "querystring", exports)
}
