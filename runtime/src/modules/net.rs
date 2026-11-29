//! node:net: TCP and local-domain sockets.
//!
//! The socket itself is js/net.js, built on the id-keyed primitives sockets.rs exposes.
//! What is left here is the part that belongs in Rust: the address predicates, and the
//! errno behind a failure, which JS cannot read off a message without depending on the
//! platform's wording.
//!
//! net and sockets.js hand ids to the same native table, so js/net.js starts its counter
//! at 0x40000000 instead of at 1.

use std::io::ErrorKind;

use quickjs_oxide::engine::api::core::{JsString, Scope, Value};

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/net.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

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
        .context()
        .define_function(
            &global,
            "__net_error_code",
            1,
            |_scope: &mut Scope<'_>, message: String| {
                Ok(Value::String(JsString::from_static(
                    error_code(&message).unwrap_or(""),
                )))
            },
        )
        .map_err(|error| format!("__net_error_code: {error}"))?;

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("net.js: {error}"))?;
    let module = driver
        .eval("globalThis.__net_module")
        .map_err(|error| format!("net module: {error}"))?;
    let names = [
        "default",
        "Socket",
        "Stream",
        "Server",
        "createServer",
        "connect",
        "createConnection",
        "isIP",
        "isIPv4",
        "isIPv6",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "net", exports)
}

/// The errno the native layer stamped into a failure message, when it left one.
fn errno_of(message: &str) -> Option<i32> {
    let marker = "(os error ";
    let start = message.rfind(marker)? + marker.len();
    let rest = &message[start..];
    let end = rest.find(')')?;
    rest[..end].trim().parse::<i32>().ok()
}

/// The code node callers branch on. It comes from the errno rather than from the message,
/// so EADDRINUSE means the same thing on every platform. A name that does not resolve
/// carries no errno here, so those are recognised by what the resolver reports instead.
fn error_code(message: &str) -> Option<&'static str> {
    // The native layer's own refusals, which carry no errno.
    if message.contains("is closed") {
        return Some("ENOTCONN");
    }
    if let Some(errno) = errno_of(message) {
        return Some(match std::io::Error::from_raw_os_error(errno).kind() {
            ErrorKind::AddrInUse => "EADDRINUSE",
            ErrorKind::AddrNotAvailable => "EADDRNOTAVAIL",
            ErrorKind::ConnectionRefused => "ECONNREFUSED",
            ErrorKind::ConnectionReset => "ECONNRESET",
            ErrorKind::ConnectionAborted => "ECONNABORTED",
            ErrorKind::NotConnected => "ENOTCONN",
            ErrorKind::BrokenPipe => "EPIPE",
            ErrorKind::PermissionDenied => "EACCES",
            ErrorKind::NotFound => "ENOENT",
            ErrorKind::AlreadyExists => "EEXIST",
            ErrorKind::TimedOut => "ETIMEDOUT",
            ErrorKind::WouldBlock => "EAGAIN",
            ErrorKind::InvalidInput => "EINVAL",
            ErrorKind::NetworkUnreachable => "ENETUNREACH",
            ErrorKind::HostUnreachable => "EHOSTUNREACH",
            _ => return None,
        });
    }
    let lowered = message.to_ascii_lowercase();
    if lowered.contains("did not resolve")
        || lowered.contains("failed to lookup")
        || lowered.contains("name or service not known")
        || lowered.contains("nodename nor servname")
    {
        return Some("ENOTFOUND");
    }
    if lowered.contains("timed out") {
        return Some("ETIMEDOUT");
    }
    None
}
