<div align="center">

![XMASJS LOGO](./Xmas.JS.svg)
> **The logo does not represent any religious affiliation.**

# Xmas.JS

**A JavaScript & TypeScript runtime and linkerless native AOT toolchain in pure Rust — powered by [Tachyon](https://github.com/0xfe-project/tachyon) and Tokio.**

[![License: Apache-2.0 OR GPL-3.0](https://img.shields.io/badge/License-Apache%202.0%20OR%20GPL%203.0-blue.svg)](#license)
[![WinterTC](https://img.shields.io/badge/WinterTC-compatible-green.svg)](https://wintertc.org/)
[![Pure Rust](https://img.shields.io/badge/build-100%25%20RUST-orange.svg)](#how-it-stays-small)

</div>

---

## Overview

Xmas.JS is a compact, batteries-included JavaScript/TypeScript runtime and toolchain split into two clean crates:

- **`libxmasrt`** (`runtime/`): The embeddable runtime library and `xmas-stub` AOT host binary. Embeds the **Tachyon** JS/TS engine, drives host I/O on **`tokio::task::LocalSet`** + **Trillium**, and provides all `xmas:*` and `node:*` built-in modules, WebAssembly (optional **WNJR**), and the unified `Tachyon Image v1` loader.
- **`xmascli`** (workspace root, binary `xmas`): The Cargo-like CLI and toolchain — package manager (`install`, `add`, `remove`, `why`, `x`), runner (`run`, `serve`, `test`), bundler (`bundle`), and **linkerless native AOT compiler** (`build`, `compile`, `check`, `init`).

Both interpreted execution (`xmas run`) and standalone native AOT binaries (`xmas build` + `xmas-stub`) initialize the **exact same `libxmasrt::XmasRuntime`**: identical globals, `xmas:*` / `node:*` built-in registry, `ModuleLoader`, Tokio event loop, and hybrid interpreter fallback for `eval()` / `new Function()` and dynamic `await import(...)`.

### Highlights

- **Linkerless Native AOT (`xmas build`).** Bundles TypeScript/ESM/CJS and `node_modules` via Rolldown (keeping `xmas:*`, `node:*`, and `tachyon:unsafe` external), compiles directly to native machine code via **Tachyon NJVM**, and appends a `Tachyon Image v1` payload to `xmas-stub` — **zero `clang` or `ld` required** (`--linker` remains available when linking external C static libraries).
- **TypeScript & TSX out of the box.** Tachyon erases TypeScript types in-process with zero build step (custom JSX uses OXC), with on-disk compile caching in `node_modules/.xmas/compile` ([runtime/docs/compile-cache.md](runtime/docs/compile-cache.md)).
- **HTTP/1.1, HTTP/2, WebSocket & SSE.** `export default { fetch }` + `xmas serve` on `trillium-tokio` (one isolated realm per worker thread), plus pure-Rust `node:http2` client (`h2` + `tokio-rustls`), `fetch`, `WebSocket`, and WinterTC `cloudflare:sockets` TCP/UDP.
- **Zero-`libffi` C-ABI Interop.** `xmas:ffi` provides thin `dlopen`/`dlsym` (`libloading`) and a static `global_asm!` `JSCallback` trampoline (including threadsafe callbacks), delegating C calls and C-ABI struct layouts directly to Tachyon's `"tachyon:unsafe"` and `//@tachyon struct`.
- **Modular Feature Profiles.** Strip optional subsystems (`wasm`, `sqlite`, `image-module`, `ffi`/`libc`, `compile`) at compile time — `small-embed` excludes WNJR, SQLite, image codecs, bundler, FFI, and direct `libc::*` calls.
- **Broad Node & Web Compatibility.** `node:fs`, `node:crypto` (Web Crypto `subtle`, HMAC, HKDF, AES-GCM/CBC, RSA/ECDSA/Ed25519/X25519), `node:http`, `node:https`, `node:http2`, `node:sqlite` (`DatabaseSync`), streaming `node:zlib` & `zstd`, `node:stream`, `node:worker_threads` + Web `Worker`, `node:child_process`, `Temporal`, `Intl`, `xmas:realm` (with `turnTimeoutMs` & scope timeout interrupts), `xmas:exec` (`$`), `xmas:pty`, and CommonJS (`require`, `require.cache`, `.cjs`).

---

## Architecture

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                         xmascli (binary: xmas)                          │
│  package manager · run · serve · test · check · init · bundle · build   │
│             Rolldown bundler  +  tachyon-aot (NJVM backend)             │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ links / packs Tachyon Image v1
                                ▼
┌─────────────────────────────────────────────────────────────────────────┐
│               libxmasrt (library + xmas-stub AOT host)                  │
│  XmasRuntime::new()  (shared by xmas run and xmas build executables)    │
│  • Tachyon JS/TS engine + tachyon-abi image_loader (W^X veneers)        │
│  • tokio::task::LocalSet event loop + trillium-tokio HTTP/WS/SSE        │
│  • Built-in registry: xmas:* · node:* · tachyon:unsafe · Web APIs       │
│  • Optional features: wasm (WNJR) · sqlite · image-module · ffi/libc    │
└─────────────────────────────────────────────────────────────────────────┘
```

---

## Quick Examples

### 1. Run and Build a Standalone Native Executable

```ts
// app.ts
import path from "node:path";
import { DatabaseSync } from "node:sqlite";

const db = new DatabaseSync(":memory:");
const row = db.prepare("SELECT 42 AS answer").get() as { answer: number };
console.log(path.join("xmas", "aot"), row.answer);
db.close();
```

```bash
# Interpret directly
xmas run app.ts

# Compile to a standalone native binary (linkerless: bundles TS/node_modules + Tachyon AOT)
xmas build app.ts -o app
./app
```

### 2. HTTP Server

```ts
// server.ts
export default {
  fetch(request: Request) {
    return new Response("hello from " + new URL(request.url).pathname + "
");
  },
};
```

```bash
xmas serve server.ts --port 8000 --workers 4
```

### 3. WebAssembly (Optional `wasm` Feature, Backed by WNJR)

```ts
const { instance } = await WebAssembly.instantiate(bytes, {
  env: { log: (n: number) => console.log(n) },
});
instance.exports.run();
```

`memory.buffer` maps WebAssembly linear memory directly without copying, and `memory.grow()` detaches the previous `ArrayBuffer` per spec. See [runtime/docs/wasm.md](runtime/docs/wasm.md).

### 4. C-ABI Interop (`xmas:ffi` + `tachyon:unsafe`)

```ts
import { dlopen, JSCallback, read } from "xmas:ffi";

const lib = dlopen("libc.so.6", {
  qsort: { args: ["ptr", "u64", "u64", "ptr"], returns: "void" },
});
const cmp = new JSCallback((a, b) => read.i32(a) - read.i32(b), {
  args: ["ptr", "ptr"],
  returns: "i32",
});
const nums = new Int32Array([9, -2, 5, 1]);
lib.symbols.qsort(nums, nums.length, 4, cmp);
cmp.close();
lib.close();
```

`xmas:ffi` requires no `libffi` or C compiler: dynamic libraries load via `libloading`, C calls and struct layouts run on Tachyon's `"tachyon:unsafe"` / `//@tachyon struct`, and `JSCallback` uses a static `global_asm!` trampoline pool (with threadsafe mailbox support for C worker threads). Available in `standalone` and `full-embed` builds (`--features libc`). See [runtime/docs/ffi.md](runtime/docs/ffi.md).

### 5. Sockets, HTTP/2, Workers, CommonJS & URL Imports

- **Sockets**: WinterTC `import { connect } from "cloudflare:sockets"` (TCP) and `UDPSocket` ([runtime/docs/sockets.md](runtime/docs/sockets.md)).
- **HTTP/2**: Pure-Rust `node:http2` client over Tokio + `rustls` + `h2`.
- **Workers**: Standard `Worker` (`postMessage`, `URL.createObjectURL`) and `node:worker_threads` in every build ([runtime/docs/worker.md](runtime/docs/worker.md)).
- **CommonJS**: Static-scanned `require`, `require.cache`, `module.exports`, `__dirname`, and `.cjs` alongside ESM ([runtime/docs/modules.md](runtime/docs/modules.md)).
- **URL Imports**: `import * as mod from "https://..."` and `data:` URLs cached under `.xmas/remote` ([runtime/docs/remote.md](runtime/docs/remote.md)).

---

## Install & Build from Source

Xmas.JS pins Rust 1.100 (see `Cargo.toml`) and needs no system C libraries.

```bash
git clone https://github.com/0xfe-project/Xmas.JS
cd Xmas.JS

# Build the CLI (xmas) and the linkerless AOT stub (xmas-stub)
cargo build --release
cargo build --release -p libxmasrt --bin xmas-stub

./target/release/xmas --help
```

### Feature Profiles & Release Builds

`xmas --version` prints the active build profile:

| Profile | Cargo features | Included |
| --- | --- | --- |
| `standalone` (CLI default) | `libc, compile, sqlite, image-module, wasm` | Everything: Rolldown bundler, `xmas build` / `compile`, `xmas:ffi`, `xmas:sqlite` / `node:sqlite`, `xmas:image`, `WebAssembly` (WNJR) |
| `full-embed` | `libc, sqlite, image-module, wasm` | Full runtime + `xmas-stub` without bundler |
| `embed` / `small-embed` | `--no-default-features --features small-embed` | Minimal runtime: excludes `wasm` (WNJR), `sqlite`, `image-module`, `ffi`/`libc`, and `compile` (zero direct `libc::*` calls) |

```bash
# Minimal embeddable runtime + stub
cargo build --release -p libxmasrt --no-default-features --features small-embed --bins

# Full embeddable runtime + stub
cargo build --release -p libxmasrt --no-default-features --features full-embed --bins
```

### GitHub Actions

[setup-xmas](https://github.com/0xfe-project/setup-xmas) installs a released `xmas` binary on Linux, macOS, and Windows runners, verifies `SHA256SUMS`, and caches the binary and `.xmas/store`:

```yaml
- uses: actions/checkout@v7
- uses: 0xfe-project/setup-xmas@v1
  with:
    xmas-version: latest   # or rc, 0.10.0-rc.3, ^0.10; or xmas-version-file: .xmas-version
- run: xmas install --immutable
- run: xmas test
```

### TypeScript Types

`xmas-types` (in [types/](types/README.md)) declares every global (including `tachyonUnsafe`) and every `node:*` / `xmas:*` module implemented by the runtime. Do not install `@types/node` alongside it:

```bash
pnpm add -D xmas-types@github:0xfe-project/Xmas.JS#types
```

```jsonc
{ "compilerOptions": { "lib": ["esnext"], "types": ["xmas-types"] } }
```

---

## Commands

```text
xmas [OPTIONS] [COMMAND]

Runtime & Toolchain:
  run      Run a JS/TS file or a script defined in package.json
  build    Bundle and compile JS/TS into a standalone native executable via Tachyon AOT (linkerless)
  compile  Bundle a program and append it to an embedded VFS runtime binary
  bundle   Bundle a program and its imports into JavaScript via Rolldown
  check    Syntax-check and AOT-analyze JS/TS entry files
  init     Initialize a new Xmas.JS project (xmas.toml, package.json, src/main.ts)
  serve    Serve a module as an HTTP/WebSocket app
  test     Run tests (*.test.ts, *_test.ts, *.spec.ts)

Package Manager:
  install  Install packages defined in package.json (alias: i)
  add      Add packages to package.json (alias: a)
  remove   Remove packages from package.json (alias: rm)
  update   Prepare and save a newly planned lockfile
  upgrade  Update packages to the latest available version
  clean    Clean node_modules and cache
  exec     Execute a command (not a script)
  why      Find all uses of a given package
  create   Create a new project from a starter kit
  x        Download and execute a package (like npx)

Global Options:
  -v, --verbose
      --immutable                  Refuse to modify the lockfile
      --working-dir <WORKING_DIR>  Run in a custom working directory (alias: --cwd)
      --preload <FILE>             Load a module before the entry script or each test file
```

- **`xmas build <ENTRY>`**: `-o/--output <FILE>`, `--stub <PATH>`, `-O/--opt-level 0..3` (default `2`), `--linker` (system C linker fallback), `--script`. Bundles local relative imports and `node_modules` automatically while keeping `xmas:*`, `node:*`, and `tachyon:unsafe` external.
- **`xmas serve <ENTRY>`**: `--port` (default `8000`), `--host` (default `0.0.0.0`), `--workers` (default one per core).
- **`xmas bundle <ENTRIES>...`**: `-o/--out-dir`, `--outfile`, `--clean`, `--minify`, `--split`/`--no-split`, `--format esm|cjs`, `--sourcemap`, `--define K=V`, `--tsconfig`, `--packages bundle|deps|external`, `--external`/`--no-external`, `--asset`. See [runtime/docs/bundle.md](runtime/docs/bundle.md).
- **`xmas compile <ENTRY>`**: Packs a bundle, workers, and assets onto a read-only embedded VFS appended to a runtime binary. See [runtime/docs/compile.md](runtime/docs/compile.md).
- **`xmas <file> [args]`**: Direct shorthand to execute a module.

---

## How It Stays Small & Pure Rust

- **No JS JIT.** Uses the [Tachyon](https://github.com/0xfe-project/tachyon) interpreter for instant startup and Tachyon NJVM AOT for native compilation — no V8 or JSC binary bloat.
- **Zero system C dependencies.** TLS is `rustls` with pure-Rust crypto; HTTP/2 is `h2`; compression (`flate2`/`brotli`/`ruzstd`) and crypto (RustCrypto) are pure Rust; `xmas:ffi` uses zero `libffi`. A dedicated `purity` test (`cargo test -p libxmasrt --no-default-features --features small-embed --test purity`) fails if `openssl`, `native-tls`, `aws-lc-sys`, `libz-sys`, or `zstd-sys` enter the dependency tree.
- **Tokio runtime.** Shared async I/O with `tokio::task::LocalSet` per realm thread — one isolated JS heap per worker, zero cross-thread GC contention.

---

## Built-in Modules & Docs

| Area | Modules / APIs | Guide |
| --- | --- | --- |
| Bundling & Packaging | `xmas bundle`, `xmas compile`, compile cache | [bundle.md](runtime/docs/bundle.md) · [compile.md](runtime/docs/compile.md) · [compile-cache.md](runtime/docs/compile-cache.md) |
| Modules & Remote | ESM, CJS (`require`, `require.cache`), `https:` / `data:` imports | [modules.md](runtime/docs/modules.md) · [remote.md](runtime/docs/remote.md) |
| HTTP, TLS & Sockets | `xmas serve`, `fetch`, `node:http`, `node:https`, `node:http2`, `WebSocket`, `cloudflare:sockets` | [server.md](runtime/docs/server.md) · [fetch.md](runtime/docs/fetch.md) · [https.md](runtime/docs/https.md) · [sockets.md](runtime/docs/sockets.md) |
| Native Interop & Wasm | `xmas:ffi`, `tachyon:unsafe`, `WebAssembly` (WNJR) | [ffi.md](runtime/docs/ffi.md) · [wasm.md](runtime/docs/wasm.md) · [wnjr.md](runtime/docs/wnjr.md) |
| Processes & Workers | `xmas:exec` (`$`), `xmas:pty`, `node:child_process`, `Worker`, `node:worker_threads` | [exec.md](runtime/docs/exec.md) · [child-process.md](runtime/docs/child-process.md) · [worker.md](runtime/docs/worker.md) |
| Crypto, Streams & Compression | `node:crypto`, `crypto.subtle`, `node:stream`, Web Streams, streaming `node:zlib`, `zstd` | [webcrypto.md](runtime/docs/webcrypto.md) · [stream-web.md](runtime/docs/stream-web.md) · [string-decoder-and-zlib.md](runtime/docs/string-decoder-and-zlib.md) |
| Data, Time & System | `xmas:sqlite`, `node:sqlite`, `xmas:image`, `xmas:realm`, `Temporal`, `Intl`, `node:os`, `node:process`, `node:path`, `node:util` | [temporal.md](runtime/docs/temporal.md) · [intl.md](runtime/docs/intl.md) · [process-and-os.md](runtime/docs/process-and-os.md) · [path.md](runtime/docs/path.md) · [util-and-assert.md](runtime/docs/util-and-assert.md) |

---

## Status

Pre-1.0. Core runtime, Tokio I/O, linkerless AOT (`xmas build`), `node:http2`, `node:sqlite`, streaming `zlib`, expanded `node:crypto`, and `xmas:realm` timeout interrupts are implemented and covered by integration tests. Pin your versions in production.

Console output matches Node: `log`, `info`, `debug`, and `dir` write to stdout with no level prefix; `warn`, `error`, `trace`, and failed assertions write to stderr.

Still in progress: `import.meta.resolve`, `new WebAssembly.Table()` / `Global()` JS constructors, non-x86_64 `JSCallback` trampolines, and full end-to-end runtime benchmarks.

---

## License

Dual-licensed under **Apache-2.0 OR GPL-3.0**. Choose Apache-2.0 for almost everything. GPL-3.0 applies if you want to offer Xmas.JS as a managed service.

## Thanks

- [Tachyon](https://github.com/0xfe-project/tachyon) — JavaScript/TypeScript engine and NJVM native AOT compiler.
- [WNJR](https://github.com/0xfe-project/wnjr) — WebAssembly runtime.
- [Trillium](https://trillium.rs/) & [Tokio](https://tokio.rs/) — async HTTP and I/O stack.
- [Rolldown](https://rolldown.rs/) & [OXC](https://oxc-project.github.io/) — bundling, CommonJS analysis, and configurable JSX transforms.
- [QuickJS](https://bellard.org/quickjs/) by Fabrice Bellard and [txiki.js](https://github.com/saghul/txiki.js) for early inspiration.

<div align="center">

Made by LemonHX and the Xmas.JS team.

</div>
