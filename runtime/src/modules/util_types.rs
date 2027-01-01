//! node:util/types: the brand-test predicates, answered from JS.
//!
//! Object.prototype.toString carries the builtin tag, so most of this is one call per predicate.
//! The two that cannot be answered (isProxy, isModuleNamespaceObject) say so in js/util_types.js
//! rather than pretending to a result.

const PRELUDE: &str = include_str!("../../js/util_types.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("util/types prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__util_types_module")
        .map_err(|error| format!("__util_types_module: {error}"))?;
    let names = [
        "isDate",
        "isRegExp",
        "isMap",
        "isSet",
        "isWeakMap",
        "isWeakSet",
        "isPromise",
        "isArgumentsObject",
        "isArrayBuffer",
        "isSharedArrayBuffer",
        "isDataView",
        "isAnyArrayBuffer",
        "isArrayBufferView",
        "isTypedArray",
        "isNativeError",
        "isBoxedPrimitive",
        "isNumberObject",
        "isStringObject",
        "isBooleanObject",
        "isSymbolObject",
        "isBigIntObject",
        "isGeneratorObject",
        "isAsyncFunction",
        "isGeneratorFunction",
        "isExternal",
        "isProxy",
        "isModuleNamespaceObject",
        "isMapIterator",
        "isSetIterator",
        "isKeyObject",
        "isCryptoKey",
        "isInt8Array",
        "isUint8Array",
        "isUint8ClampedArray",
        "isInt16Array",
        "isUint16Array",
        "isInt32Array",
        "isUint32Array",
        "isFloat32Array",
        "isFloat64Array",
        "isBigInt64Array",
        "isBigUint64Array",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_name(driver, "node:util/types", exports.clone())?;
    super::define_name(driver, "util/types", exports)
}
