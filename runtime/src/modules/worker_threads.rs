//! node:worker_threads: Node's Worker, parentPort and workerData over the same threads and realms
//! as the web's Worker (worker.rs), plus MessageChannel and MessagePort on one thread.
//!
//! A worker's realm is built on its own thread, and that thread knows before the realm exists
//! whether it is a worker, which one, and what workerData it was given (`worker::this_thread`). That
//! is handed to the prelude first, so `isMainThread`, `threadId`, `workerData` and `parentPort` are
//! plain values from the start, as in Node.

const PRELUDE: &str = include_str!("../../js/worker_threads.js");

use crate::driver::Driver;

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let init = match super::worker::this_thread() {
        Some(init) => format!(
            "globalThis.__worker_threads_init = {{ threadId: {}, data: {}, node: {} }};",
            init.thread_id,
            super::quote(&init.data),
            init.node
        ),
        None => "globalThis.__worker_threads_init = null;".to_owned(),
    };
    driver.eval(&init)?;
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
        "markAsUncloneable",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "worker_threads", exports)
}
