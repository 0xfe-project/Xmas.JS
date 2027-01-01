//! Built-in module tables shared by the runtime and AOT toolchain.

/// `import 'fs'` of one of these is the runtime's (or, for one xmas does not have, an error the
/// runtime reports where the program runs): never something to look for in node_modules.
pub const NODE_BUILTINS: &[&str] = &[
    "_http_agent",
    "_http_client",
    "_http_common",
    "_http_incoming",
    "_http_outgoing",
    "_http_server",
    "_stream_duplex",
    "_stream_passthrough",
    "_stream_readable",
    "_stream_transform",
    "_stream_wrap",
    "_stream_writable",
    "_tls_common",
    "_tls_wrap",
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "child_process",
    "cluster",
    "console",
    "constants",
    "crypto",
    "dgram",
    "diagnostics_channel",
    "dns",
    "dns/promises",
    "domain",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "inspector",
    "inspector/promises",
    "module",
    "net",
    "os",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "process",
    "punycode",
    "querystring",
    "readline",
    "readline/promises",
    "repl",
    "stream",
    "stream/consumers",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "sys",
    "timers",
    "timers/promises",
    "tls",
    "trace_events",
    "tty",
    "url",
    "util",
    "util/types",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
];

/// The node modules this runtime ships (runtime/src/modules), as node names them.
pub const SHIPPED_NODE_BUILTINS: &[&str] = &[
    "assert",
    "assert/strict",
    "async_hooks",
    "buffer",
    "child_process",
    "console",
    "crypto",
    "diagnostics_channel",
    "dns",
    "dns/promises",
    "events",
    "fs",
    "fs/promises",
    "http",
    "http2",
    "https",
    "module",
    "net",
    "os",
    "path",
    "path/posix",
    "path/win32",
    "perf_hooks",
    "process",
    "querystring",
    "readline",
    "readline/promises",
    "stream",
    "stream/promises",
    "stream/web",
    "string_decoder",
    "timers",
    "timers/promises",
    "tls",
    "tty",
    "url",
    "util",
    "util/types",
    "worker_threads",
    "zlib",
];

/// Node modules that are prefix-only (`node:sqlite` is never bare `sqlite`) and shipped by this build.
pub const SHIPPED_PREFIX_ONLY_NODE_BUILTINS: &[&str] = &[
    #[cfg(feature = "sqlite")]
    "sqlite",
];

/// A node module the runtime does not ship, by the name it was asked for: `node:vm`, `vm`,
/// `node:inspector`, or `node:sqlite` when compiled without the `sqlite` feature.
pub fn missing_node_builtin(specifier: &str) -> Option<&str> {
    match specifier.strip_prefix("node:") {
        Some(name) => {
            let shipped = SHIPPED_NODE_BUILTINS.contains(&name)
                || SHIPPED_PREFIX_ONLY_NODE_BUILTINS.contains(&name);
            (!shipped).then_some(name)
        }
        None if NODE_BUILTINS.contains(&specifier) => {
            (!SHIPPED_NODE_BUILTINS.contains(&specifier)).then_some(specifier)
        }
        None => None,
    }
}

/// Whether `specifier` is a built-in module (`xmas:*`, `tachyon:*`, `node:*`, or bare Node core).
pub fn is_builtin(specifier: &str) -> bool {
    specifier.starts_with("xmas:")
        || specifier.starts_with("tachyon:")
        || specifier.starts_with("node:")
        || NODE_BUILTINS.contains(&specifier)
}

/// The npm package name of a bare specifier (`@scope/pkg/sub` -> `@scope/pkg`, `pkg/sub` -> `pkg`).
pub fn package_name(specifier: &str) -> Option<&str> {
    if specifier.is_empty()
        || specifier.starts_with('.')
        || specifier.starts_with('/')
        || specifier.starts_with('#')
        || specifier.contains(':')
    {
        return None;
    }
    if let Some(rest) = specifier.strip_prefix('@') {
        let (scope, after) = rest.split_once('/')?;
        if scope.is_empty() || after.is_empty() {
            return None;
        }
        let pkg = after.split('/').next()?;
        if pkg.is_empty() {
            return None;
        }
        let end = 1 + scope.len() + 1 + pkg.len();
        Some(&specifier[..end])
    } else {
        let pkg = specifier.split('/').next()?;
        (!pkg.is_empty()).then_some(pkg)
    }
}
