<div align="center">

# Xmas.JS

**A compact, pure-Rust JavaScript &amp; TypeScript runtime with linkerless native AOT and GPU compute.**

[![License: Apache 2.0 / GPL 3.0](https://img.shields.io/badge/License-Apache%202.0%20OR%20GPL%203.0-blue.svg)](#license)
[![WinterTC](https://img.shields.io/badge/WinterTC-compatible-green.svg)](https://wintertc.org/)
[![Pure Rust](https://img.shields.io/badge/build-100%25%20RUST-orange.svg)](#architecture)

</div>

---

## Why Xmas.JS

- **Linkerless Native AOT (`xmas build`).** Bundles TypeScript/ESM/CJS and `node_modules` with Rolldown, compiles directly to native machine code via **Tachyon NJVM**, and packs a standalone executable on top of `xmas-stub` — **zero `clang` or `ld` required**.
- **Full JS/TS Engine Speed.** Powered by **Tachyon** (multi-statement inlining, fixed-point SRA, inline bump-pointer allocation, range-based integer arithmetic, LICM/RLE/BCE, zero-copy `SlicedOneByte` strings, non-moving sticky-mark GC), outperforming Node.js (V8) on **19/22** same-source TypeScript benchmarks (up to **16.1×** on object shapes, **3.89×** on integer loops, **3.84×** on closures, **3.66×** on generators, **3.41×** on tree GC).
- **Native GPU Compute (`tachyon:gpu` + `//@tachyon kernel`).** Write GPU compute kernels in TypeScript and compile them directly to **SPIR-V 1.5** (Vulkan/wgpu) or **Metal MSL 3.x** with zero external shader compilers.
- **Zero-`libffi` C-ABI Interop (`xmas:ffi` + `//@tachyon struct`).** Thin `dlopen`/`dlsym` plus a built-in `global_asm!` `JSCallback` trampoline backed by Tachyon's `"tachyon:unsafe"` LP64 `repr(C)` struct layouts.
- **Batteries-Included Runtime &amp; Toolchain.** Package manager (`xmas install`, `add`, `remove`, `x`), runner (`run`, `serve`, `test`), bundler (`bundle`), and AOT compiler (`build`, `compile`), with HTTP/1.1, HTTP/2, WebSocket, SSE, `node:fs`, `node:crypto`, `node:sqlite`, `node:zlib`, `node:worker_threads`, `Temporal`, `Intl`, and optional WebAssembly (**WNJR**).

---

## Quick Start

```bash
# Run TypeScript or JavaScript directly
xmas run app.ts

# Start a multi-worker HTTP server (export default { fetch })
xmas serve server.ts

# Compile to a standalone native executable (no C compiler/linker needed)
xmas build app.ts -o ./app
./app
```

---

## Architecture

```text
┌─────────────────────────────────────────────────────────────────────────┐
│                         xmascli (binary: xmas)                          │
│  package manager · run · serve · test · check · init · bundle · build   │
│             Rolldown bundler  +  tachyon-aot (NJVM backend)             │
└───────────────────────────────┬─────────────────────────────────────────┘
                                │ packs Tachyon Image v1
                                ▼
┌─────────────────────────────────────────────────────────────────────────┐
│               libxmasrt (library + xmas-stub AOT host)                  │
│  XmasRuntime::new()  (shared by xmas run and xmas build executables)    │
│  Tachyon JS/TS/GPU Engine · tokio LocalSet · Trillium · xmas:* / node:* │
└─────────────────────────────────────────────────────────────────────────┘
```

Both `xmas run` and `xmas build` executables initialize the exact same `libxmasrt::XmasRuntime`, preserving identical globals, `xmas:*` / `node:*` modules, and hybrid interpreter fallback for `eval()` / dynamic `import()`.

---

## Modular Feature Profiles

Strip optional subsystems (`wasm`, `sqlite`, `image-module`, `ffi`, `compile`) at compile time. Use `small-embed` to exclude WNJR, SQLite, image codecs, bundler, and FFI for minimal embedded footprints. See [runtime/docs/compile-cache.md](runtime/docs/compile-cache.md) for on-disk compile caching details.

## License

Dual-licensed under Apache-2.0 OR GPL-3.0.
