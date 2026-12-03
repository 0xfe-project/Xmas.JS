//! node:https: the https side of node:http.
//!
//! The two differ by TLS, and TLS lives under the JS surface: fetch does the handshake with its own
//! pool, so an https URL is already a TLS request and the request/response machinery is node:http's.
//! js/https.js is therefore a wrapper, and this file only puts it in place and names it.
//!
//! The server is node:http's with a TLS acceptor in front of it: the native half
//! (`__https_configure`, and the TLS branch of the accept loop) is in modules/http.rs, beside the
//! connections it wraps.

const PRELUDE: &str = include_str!("../../js/https.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("https prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__https_module")
        .map_err(|error| format!("__https_module: {error}"))?;
    let names = [
        "request",
        "get",
        "createServer",
        "Server",
        "Agent",
        "globalAgent",
        "STATUS_CODES",
        "METHODS",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "https", exports)
}
