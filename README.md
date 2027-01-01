<div align="center">

# Xmas.JS

**A compact, pure-Rust JavaScript &amp; TypeScript runtime, package manager, and linkerless AOT toolchain powered by [Tachyon](https://github.com/0xfe-project/tachyon).**

[![License: Apache 2.0 / GPL 3.0](https://img.shields.io/badge/License-Apache%202.0%20OR%20GPL%203.0-blue.svg)](#license)
[![WinterTC](https://img.shields.io/badge/WinterTC-compatible-green.svg)](https://wintertc.org/)
[![Pure Rust](https://img.shields.io/badge/build-100%25%20RUST-orange.svg)](#architecture)

</div>

---

## What Xmas.JS Adds on Top of Tachyon

Tachyon provides the JavaScript/TypeScript engine, NJVM AOT compiler, GPU compute, and `tachyon:unsafe` C ABI (see [Tachyon Benchmarks &amp; Docs](https://github.com/0xfe-project/tachyon)). **Xmas.JS** turns it into a complete, batteries-included runtime and developer toolchain:

- **Zero-Linker Multi-Module AOT (`xmas build`).** Uses a concurrent cached module resolver (`DashMap`), `rayon` parallel `tsrs` module-graph scanner with incremental disk cache, and direct multi-module `tachyon-aot` linking on top of `xmas-stub` — zero `clang`, zero `ld`, zero OXC/Rolldown. Dynamic `import()`, CJS/ESM `node_modules`, and assets automatically pack into a companion read-only VFS (`XMASPK3`).
- **Fast Dev Loop (`--watch` &amp; `--hmr`).** Supervised process-group restarts for `xmas run --watch` and clean Worker Realm reload for `xmas serve --watch`, plus optional `xmas run --hmr` with `import.meta.hot` (`accept`, `dispose`, `data`) and single-pass `tsrs` export-slot hot swapping.
- **Built-In Package Manager &amp; Test Runner.** `xmas install`, `add`, `remove`, `update`, `why`, `x`, and `xmas test` out of the box.
- **WinterTC, `node:*`, and `xmas:*` Standard Library.** Multi-worker HTTP/1.1 &amp; HTTP/2 server (`tokio::LocalSet` + Trillium), WebSocket, SSE, `fetch`, `node:fs`, `node:crypto`, `node:sqlite` / `xmas:sqlite`, `node:zlib`, `node:worker_threads`, `Temporal`, `Intl`, `xmas:ffi` (zero-`libffi` `dlopen`/`JSCallback`), and optional WebAssembly via **WNJR** (`WebAssembly.*` &amp; `xmas:wasi`).

---

## Quick Start

```bash
# Run TypeScript or JavaScript directly
xmas run app.ts

# Dev mode with file watching or hot module replacement
xmas run --watch app.ts
xmas run --hmr app.ts

# Start a multi-worker HTTP server (export default { fetch })
xmas serve --watch server.ts

# Install dependencies & run tests
xmas install
xmas test

# Build a standalone native executable (no C compiler or linker needed)
xmas build app.ts -o ./app
./app
```

---

## Architecture

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                         xmascli (binary: xmas)                          │
│     run (--watch/--hmr) · serve · test · install/add/remove · build     │
│  Concurrent Resolver · rayon Graph Scanner · tachyon-aot Multi-Module   │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ packs Tachyon Image v1 (+ XMASPK3 VFS)
                                ▼
┌─────────────────────────────────────────────────────────────────────────┐
│               libxmasrt (library + xmas-stub AOT host)                  │
│   XmasRuntime::new() (shared by xmas run and xmas build executables)    │
│   Tachyon Engine · tokio LocalSet · Trillium · WNJR · xmas:* / node:*   │
└─────────────────────────────────────────────────────────────────────────┘
```

Both `xmas run` and `xmas build` executables initialize the exact same `libxmasrt::XmasRuntime`, preserving identical globals, `xmas:*` / `node:*` modules, and 3-tier module resolution (static AOT -> companion VFS -> host filesystem) with hybrid interpreter fallback for `eval()` and dynamic `import()`.

---

## Modular Feature Profiles

Strip optional subsystems at compile time via Cargo features:

| Profile | Included | Use Case |
| :--- | :--- | :--- |
| `standalone` (default) | Full CLI, `xmas build`, `sqlite`, `image-module`, `wasm` (WNJR) | Developer workstation &amp; servers |
| `full-embed` | Full `libxmasrt` runtime without CLI build tools | Embedded host &amp; AOT stub |
| `small-embed` | Minimal `libxmasrt` (no WNJR, SQLite, image codecs, or FFI) | Minimal footprint deployments |
| `libc` | Adds `xmas:ffi` (`dlopen`/`dlsym` + `JSCallback`) | Native shared-library interop |

See [runtime/docs/compile-cache.md](runtime/docs/compile-cache.md) for on-disk compile caching details.

## License

Dual-licensed under Apache-2.0 OR GPL-3.0.
