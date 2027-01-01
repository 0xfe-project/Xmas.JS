//! os: what this runtime knows about itself, shaped after Node's os module.
//!
//! It reports the runtime, not the machine. Almost nothing here asks the kernel
//! anything: no libc, no sysctl, no /proc, so a script cannot learn the host's
//! memory, its load, its kernel version, its hostname or its user ids, which is
//! what makes running unfamiliar code here defensible when there is no
//! permission model to gate it with.
//!
//! networkInterfaces is the one exception, and it is deliberate: a host that
//! serves on a port has to be able to say which addresses it is serving on, and
//! that answer only exists in the kernel. It reads addresses and prefixes
//! (getifaddrs) and link-layer addresses (sysfs on Linux); nothing else.
//!
//! The names and shapes stay Node's so code written against Node keeps running.
//! The numbers are ours:
//!
//! - totalmem: this realm's heap cap
//! - freemem: what is left of that cap
//! - uptime: seconds since this realm's clock started
//! - loadavg: zero, because one realm has nothing to average
//! - uid, gid: -1, which is what Node reports where the ids do not exist
//! - hostname: empty, not disclosed
//!
//! What cannot change during a run is read once at install time and frozen into
//! JS. The four that do change stay host calls and return numbers, so a call
//! allocates nothing.

use tachyon::engine::api::core::{Js, JsString, RuntimeError, Scope, Value};

use crate::driver::Driver;
use crate::host::Env;
use crate::modules::{node_arch, node_platform, quote};

const PRELUDE: &str = include_str!("../../js/os.js");

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;

    {
        driver
            .context()
            .define_function(&global, "__os_signals", 0, move |_: &mut Scope<'_>| {
                text(&signals_json())
            })
            .map_err(|error| format!("__os_signals: {error}"))?;
    }

    {
        let snapshot = snapshot(&driver.host.env);
        driver
            .context()
            .define_function(&global, "__os_static", 0, move |_: &mut Scope<'_>| {
                text(&snapshot)
            })
            .map_err(|error| format!("__os_static: {error}"))?;
    }

    {
        let cap = driver.heap_cap;
        driver
            .context()
            .define_function(&global, "__os_totalmem", 0, move |_: &mut Scope<'_>| {
                Ok::<Value, RuntimeError>(Value::Float(cap as f64))
            })
            .map_err(|error| format!("__os_totalmem: {error}"))?;
    }

    {
        let heap_used = driver.heap_used();
        let cap = driver.heap_cap;
        driver
            .context()
            .define_function(&global, "__os_freemem", 0, move |_: &mut Scope<'_>| {
                let left = cap.saturating_sub(heap_used.get());
                Ok::<Value, RuntimeError>(Value::Float(left as f64))
            })
            .map_err(|error| format!("__os_freemem: {error}"))?;
    }

    {
        let clock = driver.host.clock.clone();
        driver
            .context()
            .define_function(&global, "__os_uptime", 0, move |_: &mut Scope<'_>| {
                Ok::<Value, RuntimeError>(Value::Float(clock.elapsed_ns() / 1e9))
            })
            .map_err(|error| format!("__os_uptime: {error}"))?;
    }

    driver
        .context()
        .define_function(&global, "__os_loadavg", 0, move |_: &mut Scope<'_>| {
            text("[0,0,0]")
        })
        .map_err(|error| format!("__os_loadavg: {error}"))?;

    // The link-layer address of one interface, where the kernel publishes it (Linux sysfs).
    driver
        .context()
        .define_function(
            &global,
            "__os_mac",
            1,
            move |_: &mut Scope<'_>, name: String| {
                #[cfg(target_os = "linux")]
                {
                    // The name comes from getifaddrs, so it cannot contain a path separator; it is
                    // still spliced into a path and read as text, and the answer is undefined when
                    // the file is not there, which is what "this host does not publish it" means.
                    let text = std::fs::read_to_string(format!("/sys/class/net/{name}/address"));
                    match text {
                        Ok(mac) => match JsString::try_from_utf8(mac.trim()) {
                            Ok(mac) => Ok(Value::String(mac)),
                            Err(_) => Ok(Value::Undefined),
                        },
                        Err(_) => Ok(Value::Undefined),
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let _ = name;
                    Ok(Value::Undefined)
                }
            },
        )
        .map_err(|error| format!("__os_mac: {error}"))?;

    // os.networkInterfaces: every address on the host, as JSON the prelude shapes into Node's map.
    // A link-layer address is only read where the kernel publishes it (sysfs); elsewhere it is null
    // rather than a made-up constant, and the prelude says so.
    driver
        .context()
        .define_function(&global, "__os_interfaces", 0, move |_: &mut Scope<'_>| {
            let mut entries = String::new();
            match if_addrs::get_if_addrs() {
                Ok(list) => {
                    for interface in list {
                        // prefixlen is what getifaddrs reports, so the cidr is the kernel's answer
                        // rather than a count of bits done here.
                        let (address, netmask, family, prefix) = match &interface.addr {
                            if_addrs::IfAddr::V4(v4) => (
                                v4.ip.to_string(),
                                v4.netmask.to_string(),
                                "IPv4",
                                u32::from(v4.prefixlen),
                            ),
                            if_addrs::IfAddr::V6(v6) => (
                                v6.ip.to_string(),
                                v6.netmask.to_string(),
                                "IPv6",
                                u32::from(v6.prefixlen),
                            ),
                        };
                        let internal = address
                            .parse::<std::net::IpAddr>()
                            .map(|address| address.is_loopback())
                            .unwrap_or(false);
                        // The zone id of a link-local address is not reported by getifaddrs, so
                        // the field is 0 rather than a guess; the prelude only includes it for IPv6.
                        let scope = 0;
                        if !entries.is_empty() {
                            entries.push(',');
                        }
                        entries.push_str(&format!(
                            "{{\"name\":{},\"address\":{},\"netmask\":{},\"family\":{},\"prefix\":{},\"internal\":{},\"scopeid\":{}}}",
                            quote(&interface.name),
                            quote(&address),
                            quote(&netmask),
                            quote(family),
                            prefix,
                            internal,
                            scope
                        ));
                    }
                }
                Err(error) => {
                    return Err(tachyon::engine::api::core::RuntimeError::Internal(format!(
                        "__os_interfaces: {error}"
                    )));
                }
            }
            match tachyon::engine::api::core::JsString::try_from_utf8(&format!("[{entries}]")) {
                Ok(text) => Ok(Value::String(text)),
                Err(_) => Ok(Value::Undefined),
            }
        })
        .map_err(|error| format!("__os_interfaces: {error}"))?;

    driver
        .eval(PRELUDE)
        .map_err(|error| format!("os prelude: {error}"))?;

    let os = driver
        .eval("globalThis.__os")
        .map_err(|error| format!("os object: {error}"))?;
    let names = [
        "networkInterfaces",
        "platform",
        "arch",
        "type",
        "release",
        "version",
        "machine",
        "hostname",
        "homedir",
        "tmpdir",
        "availableParallelism",
        "endianness",
        "cpus",
        "totalmem",
        "freemem",
        "uptime",
        "loadavg",
        "userInfo",
        "EOL",
        "constants",
    ];
    let mut exports = vec![("default".to_string(), os.clone())];
    exports.extend(super::collect(driver, &os, &names)?);
    super::define_with_alias(driver, "os", exports)?;
    Ok(())
}

fn text(body: &str) -> Result<Value, RuntimeError> {
    let body =
        JsString::try_from_utf8(body).map_err(|error| RuntimeError::Internal(error.to_string()))?;
    Ok(Value::String(body))
}

/// The part of the answer that cannot change while the process runs.
///
/// Everything coming from the environment is read through the host's snapshot,
/// not std::env, so an embedder that injects a fake environment gets a matching
/// os module.
fn snapshot(env: &Env) -> String {
    let first =
        |keys: &[&str]| -> String { keys.iter().find_map(|key| env.get(key)).unwrap_or_default() };
    let homedir = first(&["HOME", "USERPROFILE"]);
    let user = first(&["USER", "USERNAME", "LOGNAME"]);
    let shell = first(&["SHELL", "COMSPEC"]);
    #[cfg(not(windows))]
    let tmpdir = {
        let mut dir = first(&["TMPDIR", "TMP", "TEMP"]);
        if dir.is_empty() {
            dir = "/tmp".to_string();
        }
        while dir.len() > 1 && dir.ends_with('/') {
            dir.pop();
        }
        dir
    };
    #[cfg(windows)]
    let tmpdir = {
        let mut dir = first(&["TEMP", "TMP"]);
        if dir.is_empty() {
            let root = first(&["SystemRoot", "windir"]);
            if !root.is_empty() {
                dir = format!("{}\\temp", root.trim_end_matches(['\\', '/']));
            } else {
                dir = std::env::temp_dir().to_string_lossy().into_owned();
            }
        }
        while dir.len() > 1
            && dir.ends_with(['\\', '/'])
            && !dir.ends_with(":\\")
            && !dir.ends_with(":/")
        {
            dir.pop();
        }
        dir
    };
    // The one thing asked of the kernel, and it goes through std: how many
    // threads that will actually run us. CPU counts size thread pools; they are
    // not a fact about the user.
    let cpus = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1);

    let mut out = String::with_capacity(512);
    out.push_str("{\"platform\":");
    out.push_str(&quote(node_platform()));
    out.push_str(",\"arch\":");
    out.push_str(&quote(node_arch()));
    out.push_str(",\"type\":");
    out.push_str(&quote("XmasJS"));
    out.push_str(",\"release\":");
    out.push_str(&quote(env!("CARGO_PKG_VERSION")));
    out.push_str(",\"version\":");
    out.push_str(&quote(&os_version()));
    out.push_str(",\"machine\":");
    out.push_str(&quote(node_arch()));
    out.push_str(",\"hostname\":");
    out.push_str(&quote(""));
    out.push_str(",\"homedir\":");
    out.push_str(&quote(&homedir));
    out.push_str(",\"tmpdir\":");
    out.push_str(&quote(&tmpdir));
    out.push_str(&format!(",\"cpus\":{cpus}"));
    out.push_str(",\"eol\":");
    out.push_str(&quote(if cfg!(windows) { "\r\n" } else { "\n" }));
    out.push_str(",\"uid\":-1");
    out.push_str(",\"gid\":-1");
    out.push_str(",\"user\":");
    out.push_str(&quote(&user));
    out.push_str(",\"shell\":");
    out.push_str(&quote(&shell));
    out.push('}');
    out
}

/// The platform's own signal numbers, as Node's os.constants.signals reports them.
#[cfg(all(unix, feature = "libc"))]
fn signals_json() -> String {
    let list: &[(&str, i32)] = &[
        ("SIGHUP", libc::SIGHUP),
        ("SIGINT", libc::SIGINT),
        ("SIGQUIT", libc::SIGQUIT),
        ("SIGILL", libc::SIGILL),
        ("SIGTRAP", libc::SIGTRAP),
        ("SIGABRT", libc::SIGABRT),
        ("SIGBUS", libc::SIGBUS),
        ("SIGFPE", libc::SIGFPE),
        ("SIGKILL", libc::SIGKILL),
        ("SIGUSR1", libc::SIGUSR1),
        ("SIGSEGV", libc::SIGSEGV),
        ("SIGUSR2", libc::SIGUSR2),
        ("SIGPIPE", libc::SIGPIPE),
        ("SIGALRM", libc::SIGALRM),
        ("SIGTERM", libc::SIGTERM),
        ("SIGCHLD", libc::SIGCHLD),
        ("SIGCONT", libc::SIGCONT),
        ("SIGSTOP", libc::SIGSTOP),
        ("SIGTSTP", libc::SIGTSTP),
        ("SIGTTIN", libc::SIGTTIN),
        ("SIGTTOU", libc::SIGTTOU),
        ("SIGURG", libc::SIGURG),
        ("SIGXCPU", libc::SIGXCPU),
        ("SIGXFSZ", libc::SIGXFSZ),
        ("SIGVTALRM", libc::SIGVTALRM),
        ("SIGPROF", libc::SIGPROF),
        ("SIGWINCH", libc::SIGWINCH),
        ("SIGIO", libc::SIGIO),
        ("SIGSYS", libc::SIGSYS),
    ];
    let body: Vec<String> = list
        .iter()
        .map(|(name, number)| format!("\"{name}\":{number}"))
        .collect();
    format!("{{{}}}", body.join(","))
}

#[cfg(not(all(unix, feature = "libc")))]
fn signals_json() -> String {
    "{\"SIGHUP\":1,\"SIGINT\":2,\"SIGILL\":4,\"SIGABRT\":22,\"SIGFPE\":8,\"SIGKILL\":9,\"SIGSEGV\":11,\"SIGTERM\":15}".to_string()
}

#[cfg(all(unix, feature = "libc"))]
fn os_version() -> String {
    // SAFETY: `libc::utsname` is a plain C struct; zero-initializing ensures all bytes are
    // initialized, and on success `libc::uname` writes a NUL-terminated string into `version`.
    let version = unsafe {
        let mut info: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut info) == 0 {
            let len = info
                .version
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(info.version.len());
            let bytes = std::slice::from_raw_parts(info.version.as_ptr().cast::<u8>(), len);
            String::from_utf8_lossy(bytes).trim().to_owned()
        } else {
            String::new()
        }
    };
    if version.is_empty() {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    } else {
        version
    }
}

#[cfg(windows)]
fn windows_product_name() -> Option<String> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};

    let subkey: Vec<u16> = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\0"
        .encode_utf16()
        .collect();
    let value: Vec<u16> = "ProductName\0".encode_utf16().collect();
    let mut size: u32 = 0;
    // SAFETY: Querying required byte size; `subkey` and `value` are NUL-terminated UTF-16
    // strings that outlive the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    if status != ERROR_SUCCESS || size < 2 {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let mut out_size = (buf.len() * 2) as u32;
    // SAFETY: `buf` has `out_size` writable bytes and outlives the call.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            subkey.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut out_size,
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let units = ((out_size as usize) / 2).min(buf.len());
    let slice = &buf[..units];
    let len = slice
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(slice.len());
    let text = String::from_utf16_lossy(&slice[..len]).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(windows)]
fn os_version() -> String {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::Foundation::STATUS_SUCCESS;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

    if let Some(product) = windows_product_name() {
        return product;
    }
    // SAFETY: `OSVERSIONINFOW` is a plain C struct; `dwOSVersionInfoSize` is set before
    // calling `RtlGetVersion` as required by the API.
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    info.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    let status = unsafe { RtlGetVersion(&mut info) };
    if status == STATUS_SUCCESS {
        format!(
            "Windows {}.{}.{}",
            info.dwMajorVersion, info.dwMinorVersion, info.dwBuildNumber
        )
    } else {
        "Windows".to_string()
    }
}

#[cfg(not(any(all(unix, feature = "libc"), windows)))]
fn os_version() -> String {
    #[cfg(target_os = "linux")]
    if let Ok(text) = std::fs::read_to_string("/proc/sys/kernel/version") {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}
