//! node:tls: the name, and a refusal with a reason.
//!
//! TLS lives under the JS surface here: fetch's client does the handshake and owns the trust store.
//! Nothing above it can hand out a TLSSocket or accept a TLS connection, so the module exists to
//! resolve imports and to say that clearly at the call.

const PRELUDE: &str = include_str!("../../js/tls.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("tls prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__tls_module")
        .map_err(|error| format!("__tls_module: {error}"))?;
    let names = [
        "connect",
        "createConnection",
        "createServer",
        "TLSSocket",
        "SecureContext",
        "DEFAULT_MIN_VERSION",
        "DEFAULT_MAX_VERSION",
        "rootCertificates",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "tls", exports)
}
