//! node:worker_threads: one-thread parts real, the thread itself refused.
//!
//! MessageChannel and MessagePort deliver in order on this thread, which is what the types mean;
//! Worker needs a second realm, and this runtime has one realm per runtime. A Worker that ran the
//! module inline would answer nothing and deadlock the first time a caller waited for a message,
//! so it is refused where it is constructed, with the reason.

const PRELUDE: &str = include_str!("../../js/worker_threads.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("worker_threads prelude: {error}"))?;
    let module = driver
        .context()
        .eval("globalThis.__worker_threads_module")
        .map_err(|error| format!("__worker_threads_module: {error}"))?;
    let names = [
        "isMainThread",
        "threadId",
        "workerData",
        "parentPort",
        "resourceLimits",
        "SHARE_ENV",
        "Worker",
        "MessageChannel",
        "MessagePort",
        "receiveMessageOnPort",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "worker_threads", exports)
}
