//! node:http: createServer that speaks the Node callback shape.
//!
//! The server itself is xmas:server. This module only builds IncomingMessage and
//! ServerResponse on the JS side and registers them as node:http.

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/http.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .eval(PRELUDE)
        .map_err(|error| format!("http.js: {error}"))?;
    let module = driver
        .eval("globalThis.__http_module")
        .map_err(|error| format!("http module: {error}"))?;
    let names = [
        "default",
        "createServer",
        "Server",
        "IncomingMessage",
        "ServerResponse",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "http", exports)
}
