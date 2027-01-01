//! A real Windows service, run by the built xmas: the Service Control Manager starts it, calls its
//! ServiceMain, sends it a stop, and sees it stop.
//!
//! The script is shaped like eta's service shell (apps/daemon/src/windows-shell.ts): a Worker makes
//! the blocking StartServiceCtrlDispatcherW call, Windows calls ServiceMain on a thread of its own
//! (a threadsafe JSCallback, posted to the JS thread), and HandlerEx on the Worker's thread, inside
//! the blocking call, which posts the control back to the JS thread.
//!
//! Creating a service needs an administrator, which the CI runners are; the test is in the libc
//! build only, and only on Windows.
#![cfg(all(windows, feature = "libc"))]

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

const SCRIPT: &str = r#"
import { dlopen, FFIType, JSCallback } from 'xmas:ffi';
import { appendFileSync } from 'node:fs';

const NAME = __NAME__;
const LOG = __LOG__;
const log = (line) => appendFileSync(LOG, line + '\n');

const DISPATCHER = String.raw`
import { dlopen, FFIType, JSCallback, ptr } from "xmas:ffi";
self.onmessage = ({ data }) => {
  const { symbols } = dlopen("advapi32.dll", {
    StartServiceCtrlDispatcherW: { args: [FFIType.ptr], returns: FFIType.i32 },
  });
  const handler = new JSCallback((control) => {
    postMessage({ control });
    return 0;
  }, {
    args: [FFIType.u32, FFIType.u32, FFIType.ptr, FFIType.ptr],
    returns: FFIType.u32,
  });
  postMessage({ handler: handler.ptr });
  const name = new Uint8Array(Buffer.from(data.name + "\0", "utf16le"));
  const table = new BigUint64Array(4);
  table[0] = BigInt(ptr(name));
  table[1] = BigInt(data.serviceMain);
  const ok = symbols.StartServiceCtrlDispatcherW(ptr(table));
  postMessage({ returned: ok, keep: [handler.ptr, name.length, table.length] });
};
`;

const advapi32 = dlopen('advapi32.dll', {
  RegisterServiceCtrlHandlerExW: { args: ['ptr', 'ptr', 'ptr'], returns: 'ptr' },
  SetServiceStatus: { args: ['ptr', 'ptr'], returns: 'i32' },
}).symbols;

const SERVICE_STOPPED = 1;
const SERVICE_STOP_PENDING = 3;
const SERVICE_RUNNING = 4;
const wideName = new Uint8Array(Buffer.from(NAME + '\0', 'utf16le'));
let handler = 0;
let status = null;
const report = (state) => {
  // SERVICE_STATUS: own process, the state, stop accepted while running, no exit code, no hints.
  const block = new Uint32Array([0x10, state, state === SERVICE_RUNNING ? 1 : 0, 0, 0, 0, 0]);
  return advapi32.SetServiceStatus(status, block);
};

const worker = new Worker(URL.createObjectURL(new Blob([DISPATCHER], { type: 'application/typescript' })));
const serviceMain = new JSCallback((argc) => {
  status = advapi32.RegisterServiceCtrlHandlerExW(wideName, handler, null);
  log(`ServiceMain argc=${argc} handler=${handler !== 0} status=${status !== null}`);
  log(`running reported=${report(SERVICE_RUNNING)}`);
}, { args: [FFIType.u32, FFIType.ptr], returns: FFIType.void, threadsafe: true });

worker.onmessage = ({ data }) => {
  if (data.handler !== undefined) handler = data.handler;
  if (data.control !== undefined) {
    log(`control ${data.control}`);
    if (data.control === 1) {
      report(SERVICE_STOP_PENDING);
      log(`stopped reported=${report(SERVICE_STOPPED)}`);
      setTimeout(() => process.exit(0), 200);
    }
  }
  if (data.returned !== undefined) log(`dispatcher returned ${data.returned}`);
};
worker.postMessage({ name: NAME, serviceMain: serviceMain.ptr });
log('started');
setInterval(() => wideName.length, 2 ** 30);
"#;

struct Service {
    name: String,
    dir: PathBuf,
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = Command::new("sc.exe").args(["stop", &self.name]).output();
        let _ = Command::new("sc.exe").args(["delete", &self.name]).output();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn sc(args: &[&str]) -> String {
    let out = Command::new("sc.exe")
        .args(args)
        .output()
        .expect("sc.exe runs");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn wait_for(service: &Service, log: &PathBuf, state: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let query = sc(&["query", &service.name]);
        if query.contains(state) {
            return query;
        }
        if Instant::now() > deadline {
            panic!(
                "{} never reached {state}:\n{query}\nlog:\n{}",
                service.name,
                std::fs::read_to_string(log).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[test]
fn the_service_control_manager_starts_and_stops_an_xmas_service() {
    let name = format!("xmas-test-{}", std::process::id());
    let dir = std::env::temp_dir().join(&name);
    std::fs::create_dir_all(&dir).unwrap();
    let service = Service {
        name: name.clone(),
        dir: dir.clone(),
    };
    let log = dir.join("service.log");
    let script = dir.join("service.mjs");
    let quote = |text: &str| format!("{text:?}");
    std::fs::write(
        &script,
        SCRIPT
            .replace("__NAME__", &quote(&name))
            .replace("__LOG__", &quote(&log.to_string_lossy())),
    )
    .unwrap();
    let bin = format!(
        "\"{}\" \"{}\"",
        env!("CARGO_BIN_EXE_xmas"),
        script.display()
    );
    let created = sc(&["create", &name, "binPath=", &bin, "start=", "demand"]);
    assert!(created.contains("SUCCESS"), "sc create: {created}");

    let started = sc(&["start", &name]);
    assert!(
        !started.contains("FAILED"),
        "sc start: {started}\nlog:\n{}",
        std::fs::read_to_string(&log).unwrap_or_default()
    );
    wait_for(&service, &log, "RUNNING");

    let stopping = sc(&["stop", &name]);
    assert!(!stopping.contains("FAILED"), "sc stop: {stopping}");
    wait_for(&service, &log, "STOPPED");

    let written = std::fs::read_to_string(&log).unwrap_or_default();
    println!("{written}");
    assert!(
        written.contains("ServiceMain argc=1 handler=true status=true"),
        "{written}"
    );
    assert!(written.contains("running reported=1"), "{written}");
    assert!(written.contains("control 1"), "{written}");
    assert!(written.contains("stopped reported=1"), "{written}");
}
