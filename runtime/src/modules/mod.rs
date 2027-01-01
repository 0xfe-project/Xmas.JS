//! Modules carried over from the old runtime, one at a time, in dependency order.
//!
//! Every module installs itself: it puts its API on the global object and also
//! registers a synthetic module under `name` and `node:name`. Host capabilities
//! come from `crate::host` and nothing here reaches for tokio.

pub mod abort;
pub mod assert;
pub mod async_hooks;
pub mod buffer;
pub mod bytes;
pub mod child_process;
pub mod console;
pub mod crypto;
pub mod diagnostics_channel;
pub mod dns;
pub mod event;
pub mod exception;
pub mod exec;
pub mod fetch;
#[cfg(feature = "ffi")]
pub mod ffi;
pub mod fs;
pub mod http;
pub mod http2;
pub mod https;
#[cfg(feature = "image-module")]
pub mod image;
pub mod intl;
pub mod module;
pub mod net;
pub mod os;
pub mod path;
pub mod perf_hooks;
pub mod process;
pub mod pty;
pub mod querystring;
pub mod readline;
pub mod readline_promises;
pub mod realm;
pub mod semver;
pub mod server;
pub mod sockets;
#[cfg(feature = "sqlite")]
pub mod sqlite;
pub mod stream;
pub mod stream_web;
pub mod string_decoder;
pub mod temporal;
pub mod testing;
pub mod timers;
pub mod tls;
pub mod tty;
pub mod url;
pub mod util;
pub mod util_types;
#[cfg(feature = "wasm")]
pub mod wasm;
pub mod websocket;
pub mod worker;
pub mod worker_threads;
pub mod zlib;
pub mod zstd;

use crate::driver::Driver;
use tachyon::engine::api::core::Value;

pub(crate) use buffer::buffer_hex;

/// Install everything, in dependency order.
pub fn install(driver: &mut Driver) -> Result<(), String> {
    exception::install(driver)?;
    assert::install(driver)?;
    console::install(driver)?;
    timers::install(driver)?;
    event::install(driver)?;
    driver
        .eval(include_str!("../../js/structured_clone.js"))
        .map_err(|error| format!("structuredClone: {error}"))?;
    perf_hooks::install(driver)?;
    diagnostics_channel::install(driver)?;
    async_hooks::install(driver)?;
    abort::install(driver)?;
    url::install(driver)?;
    buffer::install(driver)?;
    path::install(driver)?;
    process::install(driver)?;
    tty::install(driver)?;
    util::install(driver)?;
    os::install(driver)?;
    module::install(driver)?;
    temporal::install(driver)?;
    intl::install(driver)?;
    fs::install(driver)?;
    crypto::install(driver)?;
    string_decoder::install(driver)?;
    zlib::install(driver)?;
    zstd::install(driver)?;
    stream::install(driver)?;
    stream_web::install(driver)?;
    // wasm needs nothing: it is the WebAssembly namespace and the engine behind it.
    #[cfg(feature = "wasm")]
    wasm::install(driver)?;
    // fetch needs Blob, ReadableStream and DOMException, so it comes last
    fetch::install(driver)?;
    // sockets needs ReadableStream and WritableStream, and nothing else
    sockets::install(driver)?;
    // the server builds a Request out of a parsed head, so it needs Headers and Response
    server::install(driver)?;
    websocket::install(driver)?;
    // realm evaluates a source string as a module; it needs the module table and nothing above it
    realm::install(driver)?;
    semver::install(driver)?;
    #[cfg(feature = "sqlite")]
    sqlite::install(driver)?;
    #[cfg(feature = "image-module")]
    image::install(driver)?;
    // xmas:ffi needs Buffer (toBuffer) and nothing else; only the libc build has it.
    #[cfg(feature = "ffi")]
    ffi::install(driver)?;
    // $ runs a command through the platform shell, and needs nothing above it.
    exec::install(driver)?;
    pty::install(driver)?;
    // child_process builds Readables and Writables out of the same host, so it comes after stream
    // node:net/http/readline for @botiverse/oar compatibility
    net::install(driver)?;
    readline::install(driver)?;
    http::install(driver)?;
    // dns is the platform resolver behind node:dns/promises, and needs nothing above it
    dns::install(driver)?;
    // https wraps http, so it comes after it
    https::install(driver)?;
    // http2 uses Tokio + rustls + pure-Rust h2 directly
    http2::install(driver)?;
    // string work with no host behind it: querystring and util/types are answered in JS
    querystring::install(driver)?;
    util_types::install(driver)?;
    // tls and worker_threads exist for their names: what they cannot do is said at the call
    tls::install(driver)?;
    // Worker and URL.createObjectURL need EventTarget, Event, Blob and URL.
    worker::install(driver)?;
    // node:worker_threads starts its workers through the same host functions, and reads its
    // workerData with worker.js's message decoder, so it comes after it.
    worker_threads::install(driver)?;
    // readline/promises wraps node:readline, so it comes after it
    readline_promises::install(driver)?;
    child_process::install(driver)?;
    Ok(())
}

/// Build a TypeError to throw at JS. Host functions report bad user input this
/// way: `Invariant` means the embedder broke its own contract, not the script.
pub(crate) fn throw(
    scope: &mut tachyon::engine::api::core::Scope<'_>,
    message: &str,
) -> tachyon::engine::api::core::RuntimeError {
    use tachyon::engine::api::core::{NativeErrorKind, RuntimeError};
    match scope.new_native_error(NativeErrorKind::Type, message) {
        Ok(value) => RuntimeError::Exception(value),
        Err(error) => error,
    }
}

/// Read a list of exports off an object, skipping the ones that are undefined.
fn collect(
    driver: &mut Driver,
    object: &Value,
    names: &[&str],
) -> Result<Vec<(String, Value)>, String> {
    use tachyon::engine::api::core::{Js, JsString, PropertyKey};
    let Value::Object(source) = object else {
        return Err("expected an object of exports".into());
    };
    let mut exports = Vec::new();
    for name in names {
        let key = PropertyKey::from_js_string(JsString::try_from_utf8(name).expect("export name"));
        let value = driver
            .context()
            .get_property(source, &key)
            .map_err(|error| format!("{name}: {error}"))?;
        if matches!(value, Value::Undefined) {
            continue;
        }
        exports.push(((*name).to_string(), value));
    }
    Ok(exports)
}

/// Register a set of exports under one module name.
pub(crate) fn define_name(
    driver: &mut Driver,
    name: &str,
    exports: Vec<(String, Value)>,
) -> Result<(), String> {
    // The loader resolves specifiers; a module the engine defines itself must not be looked for on
    // disk, so it is recorded where the loader can see it.
    driver.host.modules.declare_native(name);
    driver
        .context()
        .define_module(name, exports)
        .map_err(|error| format!("define_module {name}: {error}"))
}

/// Register a set of exports under both `name` and the `node:` prefixed alias.
pub(crate) fn define_with_alias(
    driver: &mut Driver,
    name: &str,
    exports: Vec<(String, Value)>,
) -> Result<(), String> {
    define_name(driver, name, exports.clone())?;
    define_name(driver, &format!("node:{name}"), exports)
}

/// A string as a JSON string literal. Small and local on purpose: it is used to
/// hand install-time data to JS once, not to serialize anything at run time.
pub(crate) fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", other as u32)),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// process.platform / os.platform() spelling: Node says darwin, not macos.
pub(crate) fn node_platform() -> &'static str {
    match std::env::consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        other => other,
    }
}

/// process.arch / os.arch() spelling: Node says arm64 and x64.
pub(crate) fn node_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        "x86" => "ia32",
        other => other,
    }
}
