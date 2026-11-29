//! node:net: the subset oar actually imports.
//!
//! Socket is a class so `instanceof Socket` works. isIP, isIPv4 and isIPv6 are
//! std's address parsers. A connected Socket is not implemented here: the callers
//! that need a connection use xmas sockets directly.

use quickjs_oxide::engine::api::core::{Scope, Value};
use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/net.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    // isIP family - simple pure functions
    driver
        .context()
        .define_function(
            &global,
            "isIP",
            1,
            |_scope: &mut Scope<'_>, input: String| {
                if input.parse::<std::net::Ipv4Addr>().is_ok() {
                    Ok(Value::Int(4))
                } else if input.parse::<std::net::Ipv6Addr>().is_ok() {
                    Ok(Value::Int(6))
                } else {
                    Ok(Value::Int(0))
                }
            },
        )
        .map_err(|error| format!("isIP: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "isIPv4",
            1,
            |_scope: &mut Scope<'_>, input: String| {
                Ok(Value::Bool(input.parse::<std::net::Ipv4Addr>().is_ok()))
            },
        )
        .map_err(|error| format!("isIPv4: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "isIPv6",
            1,
            |_scope: &mut Scope<'_>, input: String| {
                Ok(Value::Bool(input.parse::<std::net::Ipv6Addr>().is_ok()))
            },
        )
        .map_err(|error| format!("isIPv6: {error}"))?;

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("net.js: {error}"))?;
    let module = driver
        .eval("globalThis.__net_module")
        .map_err(|error| format!("net module: {error}"))?;
    let names = ["default", "Socket", "isIP", "isIPv4", "isIPv6"];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "net", exports)
}
