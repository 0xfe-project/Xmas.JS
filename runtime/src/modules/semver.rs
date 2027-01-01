//! xmas:semver: semver comparison, Bun.semver-compatible.
//!
//! Wraps the node-semver crate to expose version comparison. The JS layer mirrors Bun.semver.order,
//! which returns -1 | 0 | 1 for version ordering.

use node_semver::Version;
use tachyon::engine::api::core::{Scope, Value};

use crate::driver::Driver;

const PRELUDE: &str = include_str!("../../js/semver.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    driver
        .context()
        .define_function(
            &global,
            "__semver_order",
            2,
            |scope: &mut Scope<'_>, a: String, b: String| {
                let va = Version::parse(&a)
                    .map_err(|e| super::throw(scope, &format!("Invalid version {}: {}", a, e)))?;
                let vb = Version::parse(&b)
                    .map_err(|e| super::throw(scope, &format!("Invalid version {}: {}", b, e)))?;
                match va.cmp(&vb) {
                    std::cmp::Ordering::Less => Ok(Value::Int(-1)),
                    std::cmp::Ordering::Equal => Ok(Value::Int(0)),
                    std::cmp::Ordering::Greater => Ok(Value::Int(1)),
                }
            },
        )
        .map_err(|error| format!("__semver_order: {error}"))?;

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("semver prelude: {error}"))?;

    let module = driver
        .context()
        .eval("globalThis.__semver_module")
        .map_err(|error| format!("__semver_module: {error}"))?;

    let exports = super::collect(driver, &module, &["order", "default"])?;
    super::define_name(driver, "xmas:semver", exports)
}
