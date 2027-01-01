//! node:dns: names to addresses, over the platform resolver.
//!
//! getaddrinfo blocks and std has no async form of it, so the call runs on Tokio's pool and the answer
//! comes back through the pending channel like every other host call in this runtime.
//!
//! One host function, not five: it returns every address the resolver found, with its family, and
//! js/dns.js shapes that into what a caller expecting Node sees -- one address, or an array, or an
//! error with a code. Splitting there keeps the Rust side to the one thing it can do.

use std::net::{IpAddr, ToSocketAddrs};

use tachyon::engine::api::core::{
    Context, JsString, NativeErrorKind, PromiseCapability, RuntimeError, Scope, Value,
};

use crate::driver::Driver;
use crate::host::Payload;
use crate::host::pending::{Job, Pending, Reply};

const PRELUDE: &str = include_str!("../../js/dns.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let pending = driver.host.pending.clone();

    // __dns_lookup(hostname, family) -> a promise of [{"address": "...", "family": 4}, ...].
    //
    // family is 0 for either, 4 or 6 to ask for one. The family is applied here rather than in JS
    // because the resolver's answer is already in hand and filtering it costs nothing.
    driver
        .context()
        .define_function(
            &global,
            "__dns_lookup",
            2,
            move |scope: &mut Scope<'_>, hostname: String, family: i32| {
                start(scope, &pending, async move {
                    let answer =
                        crate::host::unblock(move || resolve(&hostname, family.clamp(0, 6) as u8))
                            .await?;
                    Ok(Payload::Text(answer))
                })
            },
        )
        .map_err(|error| format!("__dns_lookup: {error}"))?;

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("dns prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__dns_module")
        .map_err(|error| format!("__dns_module: {error}"))?;
    let names = ["lookup", "resolve", "resolve4", "resolve6", "default"];
    let exports = super::collect(driver, &module, &names)?;
    // node:dns/promises is the name Node gives this surface and the one a caller writes; the bare
    // dns/promises is what it looks like after a bundler has stripped the prefix.
    super::define_name(driver, "node:dns/promises", exports.clone())?;
    super::define_name(driver, "dns/promises", exports)?;

    // The same four calls with a callback: node:dns is what a caller that does not await imports.
    let callback_module = driver
        .context()
        .eval("globalThis.__dns_callback_module")
        .map_err(|error| format!("__dns_callback_module: {error}"))?;
    let callback_names = ["lookup", "resolve", "resolve4", "resolve6", "default"];
    let callback_exports = super::collect(driver, &callback_module, &callback_names)?;
    super::define_with_alias(driver, "dns", callback_exports)
}

/// Every address the resolver gives back, as JSON, filtered to one family when one is asked for.
fn resolve(hostname: &str, family: u8) -> Result<String, String> {
    let wanted = match family {
        4 => AddressFamily::V4,
        6 => AddressFamily::V6,
        _ => AddressFamily::Either,
    };

    // A literal is already an answer, and asking a resolver about it would be wrong twice: the
    // platform may refuse to look up a bare address, and the family is written in it.
    let addresses: Vec<IpAddr> = match hostname.parse::<IpAddr>() {
        Ok(address) => vec![address],
        Err(_) => {
            // Port 0: the port is not part of the question, only a way to spell the type.
            let found = (hostname, 0u16)
                .to_socket_addrs()
                .map_err(|error| format!("ENOTFOUND: {hostname} ({error})"))?;
            found.map(|address| address.ip()).collect()
        }
    };

    let mut listed = String::from("[");
    let mut first = true;
    for address in addresses {
        let family = if address.is_ipv4() { 4 } else { 6 };
        let keep = match wanted {
            AddressFamily::V4 => family == 4,
            AddressFamily::V6 => family == 6,
            AddressFamily::Either => true,
        };
        if !keep {
            continue;
        }
        if !first {
            listed.push(',');
        }
        first = false;
        listed.push_str(&format!(
            "{{\"address\":\"{address}\",\"family\":{family}}}"
        ));
    }
    listed.push(']');
    if first {
        return Err(format!("ENOTFOUND: {hostname}"));
    }
    Ok(listed)
}

enum AddressFamily {
    V4,
    V6,
    Either,
}

/// The promise plumbing every host call in this runtime uses: park the settlement closure, run the
/// work on Tokio's pool, settle where the realm lives.
fn start<F>(scope: &mut Scope<'_>, pending: &Pending, job: F) -> Result<Value, RuntimeError>
where
    F: Future<Output = Reply> + Send + 'static,
{
    let capability = scope.new_promise()?;
    let promise = capability.promise.clone();
    let parked = park(pending, capability);
    crate::host::io_runtime().spawn(async move { parked.finish(job.await) });
    Ok(Value::Object(promise))
}

fn park(pending: &Pending, capability: PromiseCapability) -> Job {
    pending.park(Box::new(move |context: &mut Context, reply: Reply| {
        settle(context, capability, reply);
    }))
}

fn settle(context: &mut Context, capability: PromiseCapability, reply: Reply) {
    match reply {
        Ok(Payload::Text(text)) => {
            let value = match JsString::try_from_utf8(&text) {
                Ok(text) => Value::String(text),
                Err(_) => Value::Undefined,
            };
            let _ = capability.resolve(context, value);
        }
        Ok(Payload::Bytes(bytes)) => {
            let value = crate::modules::bytes::give(context, &bytes).unwrap_or(Value::Undefined);
            let _ = capability.resolve(context, value);
        }
        Err(message) => {
            // "CODE: detail" is how every host call here reports a failure. The code lands on the
            // error object, which is where a caller of node:dns looks for ENOTFOUND.
            let (code, detail) = match message.split_once(": ") {
                Some((code, detail))
                    if code.len() <= 16 && code.chars().all(|c| c.is_ascii_uppercase()) =>
                {
                    (code, detail.to_string())
                }
                _ => ("EAI_FAIL", message.clone()),
            };
            let value = match context.new_native_error(NativeErrorKind::Internal, &detail) {
                Ok(Value::Object(object)) => with_code(context, object, code),
                Ok(other) => other,
                Err(_) => Value::Undefined,
            };
            let _ = capability.reject(context, value);
        }
    }
}

/// Sets .code on an error object, so a caller can tell ENOTFOUND from EAI_AGAIN.
fn with_code(
    context: &mut Context,
    object: tachyon::engine::api::core::ObjectRef,
    code: &str,
) -> Value {
    use tachyon::engine::api::core::{Js, JsString, PropertyKey};
    let key = PropertyKey::from_js_string(JsString::try_from_utf8("code").expect("key"));
    if let Ok(text) = JsString::try_from_utf8(code) {
        let _ = context.set_property(&object, &key, Value::String(text));
    }
    Value::Object(object)
}
