# FFI: `xmas:ffi`

A foreign function interface in the shape of [`bun:ffi`](https://bun.sh/docs/api/ffi): open a
shared library, call its C functions, give C a JS function as a function pointer (one C may call from
any thread, if it is made `threadsafe`), compile C source in memory with TinyCC (`cc()`), read and
write raw memory. Code written against `bun:ffi` runs once its import says `xmas:ffi` (and it stays inside
what is listed below).

```js
import { dlopen, FFIType, JSCallback, read, suffix } from 'xmas:ffi';

const libc = process.platform === 'linux' ? 'libc.so.6'
  : process.platform === 'darwin' ? '/usr/lib/libSystem.B.dylib' : 'ucrtbase.dll';

const { symbols, close } = dlopen(libc, {
  strlen: { args: ['cstring'], returns: 'usize' },
  qsort: { args: ['ptr', 'usize', 'usize', 'function'], returns: 'void' },
});

symbols.strlen('hello'); // 5n

const compare = new JSCallback((a, b) => read.i32(a) - read.i32(b), {
  args: ['ptr', 'ptr'],
  returns: 'i32',
});
const numbers = new Int32Array([3, 1, 2]);
symbols.qsort(numbers, numbers.length, 4, compare); // numbers is now 1, 2, 3
compare.close();
close();
```

## Which build has it

Only the **libc build**. xmas is released twice for every target:

| Asset | Build | `xmas --version` | `xmas:ffi` |
| --- | --- | --- | --- |
| `xmas-<tag>-<target>.tar.gz` / `.zip` | default | `xmas 0.10.0` | no |
| `xmas-libc-<tag>-<target>.tar.gz` / `.zip` | `--features libc` | `xmas 0.10.0 (libc)` | yes |

Both binaries are called `xmas`. Both are listed in the release's `SHA256SUMS`. With
[setup-xmas](https://github.com/0xfe-project/setup-xmas), `variant: libc` picks the libc asset.

From source: `cargo build --release --features libc`. The `libc` feature turns on `ffi`, which is the
module itself (`ffi` alone builds the same thing; `libc` is the name the release uses). Neither is in
the default features, and the default build has neither libffi nor libloading in its dependency tree.

In a build without it, `import 'xmas:ffi'` (or `require`) fails with:

```
'xmas:ffi' is not in this build of xmas: FFI ships only in the libc build (the
xmas-libc-<version>-<target> release assets, or cargo build --features libc); see docs/ffi.md
```

`bun:ffi` is not registered as an alias, in either build: the runtime's own modules are `xmas:*`
(that is the direction the earlier `bun:*` → `xmas:*` move took), and a second name for the same
module would be one more name to keep. Importing `bun:ffi` fails with a message that names
`xmas:ffi` instead, so a port from Bun is told what to change.

## What is there

| Export | Notes |
| --- | --- |
| `dlopen(path, symbols)` | `{ symbols, close() }`. Each symbol is looked up by its key, and each bound function has its address as `.ptr`. `path` is a string, a `URL`, or `null` for the running program (and everything it already linked). A library or symbol that cannot be found throws an `Error`. |
| `cc({ source, symbols, include?, define?, flags? })` | C compiled in memory by TinyCC, bound as `dlopen` binds a library: `{ symbols, close() }`. See [cc()](#cc). |
| `linkSymbols(symbols)` | the same, over addresses you already have: each declaration has a `ptr` (number or BigInt). |
| `CFunction({ args, returns, ptr })` | one function, as `linkSymbols` binds it; it has a `close()`. |
| `FFIType` | Bun's numbering, with every alias as a key (below). |
| `JSCallback(fn, { args, returns, threadsafe? })` | a libffi closure: `.ptr`, `.threadsafe`, `.close()`, `[Symbol.dispose]`. |
| `ptr(view, byteOffset?)` | the address of a TypedArray's, DataView's or ArrayBuffer's first byte. |
| `toArrayBuffer(ptr, byteOffset?, byteLength?, context?, deallocator?)` | an ArrayBuffer **over** the memory, not a copy. Without `byteLength` the memory is read as a NUL-terminated string. |
| `toBuffer(...)` | the same, as a `Buffer`. |
| `CString(ptr, byteOffset?, byteLength?)` | a `String` subclass with `ptr`, `byteOffset`, `byteLength`; the text is a copy (UTF-8, invalid bytes replaced). |
| `read.{i8,u8,i16,u16,i32,u32,i64,u64,f32,f64,ptr,intptr}(ptr, byteOffset?)` | one value. `i64`/`u64` are BigInts, `ptr`/`intptr` numbers. |
| `suffix` | `"so"`, `"dylib"` or `"dll"`. |

### Types

| Type (and its other names) | C | Argument from JS | Result in JS |
| --- | --- | --- | --- |
| `void` | `void` | – | `undefined` |
| `bool` | `bool` | boolean (or number) | boolean |
| `char` | `char` | number | number |
| `i8` `int8_t` | `int8_t` | number | number |
| `u8` `uint8_t` | `uint8_t` | number | number |
| `i16` `int16_t` | `int16_t` | number | number |
| `u16` `uint16_t` | `uint16_t` | number | number |
| `i32` `int32_t` `int` | `int32_t` | number | number |
| `u32` `uint32_t` | `uint32_t` | number | number |
| `i64` `int64_t` `isize` | `int64_t` | number or BigInt | **BigInt**, always |
| `u64` `uint64_t` `usize` | `uint64_t` | number or BigInt | **BigInt**, always |
| `i64_fast` | `int64_t` | number or BigInt | number when exact (≤ 2^53), else BigInt |
| `u64_fast` | `uint64_t` | number or BigInt | number when exact (≤ 2^53), else BigInt |
| `f32` `float` | `float` | number | number |
| `f64` `double` | `double` | number | number |
| `ptr` `pointer` `void*` `char*` | `void *` | number, BigInt, `null`, TypedArray, DataView, ArrayBuffer | number, or `null` for NULL |
| `cstring` | `char *` | a JS string (copied, NUL-terminated, freed when the call returns), or anything `ptr` takes | string (copied), or `null` for NULL |
| `function` `fn` `callback` | function pointer | a `JSCallback`, a number/BigInt, or `null` | number, or `null` |
| `buffer` | `char *` | a TypedArray or DataView only | – (argument only) |

Numbers going into integer types are truncated and wrapped to the width, as a typed array element is.
A BigInt going into a 64-bit type is wrapped the same way.

## What is checked

FFI is unsafe: a wrong declaration, a dangling pointer or a C function that writes past a buffer
crashes the process, and nothing can stop that. What JS can see is checked before C runs, and
throws instead:

- the number of arguments (`TypeError: abs expects 1 argument(s), got 0`);
- the kind of each argument (`TypeError: argument 0 (i32) must be a number, got a string`), including
  negative or fractional pointers and strings for a `ptr`;
- unknown type names in a declaration, and `napi_env`/`napi_value` (TypeError);
- a call through a symbol whose library was `close()`d (`Error: abs: the library this symbol came from
  is closed`) – the function never jumps into an unloaded library;
- passing a closed `JSCallback` (TypeError) – C never gets a pointer to a freed closure;
- `toArrayBuffer`/`read`/`CString` of a NULL pointer (TypeError).

## Callbacks and threads

A `JSCallback` is a libffi closure. Made without `threadsafe`, C may call it **only on the JS thread,
and only while an FFI call made from JS is running** – `qsort`'s comparator, an `EnumWindows`
callback, a visitor passed to a walk function. That covers callbacks that are called before the C
function returns.

Anything else has no engine to run the function in, and so it stops the process:

- called from **another thread**: xmas prints `xmas:ffi: a JSCallback was called from a thread other
  than the JS thread ...; aborting` and aborts;
- called on the JS thread **when no FFI call is running** (C kept the pointer and calls it later, from a
  signal handler, or from a deallocator run by the garbage collector): xmas prints `xmas:ffi: a
  JSCallback was called on the JS thread while no FFI call was running ...; aborting` and aborts.

Returning a made-up value to C instead would let it go on with garbage.

### `threadsafe: true`

A callback made with `threadsafe: true` may be called from **any thread, at any time**: a thread C
started, a thread pool, Windows calling a service's `ServiceMain` on a thread of its own. A call that
cannot run where it is made – on another thread, or on the JS thread with no FFI call running – is
posted to the JS thread: its arguments are copied (a `cstring` argument is read into a string before C
gets control back), C gets **zero** back at once, and the function runs on a later turn of the event
loop, in the order the calls were made. A call on the JS thread during an FFI call runs at once, as
any callback does.

So what a threadsafe callback returns reaches C only when it runs at once; give C a callback whose
result C does not need (`void`, or a value C ignores), as with Bun. What it throws is printed, as a
timer callback's is. A threadsafe callback does not keep the process alive by itself. Closing it while
C may still call it is the same mistake as freeing memory C still uses.

If the JS function throws, the exception cannot unwind through C. The callback returns zero to C,
any further callback within the same FFI call returns zero without running, and the FFI call rethrows
the exception once C returns.

A `JSCallback` keeps its function alive until `close()`. One that is never closed is never freed.

## Differences from Bun

- **`cc()`** has `source`, `symbols`, `include`, `define` and `flags`; `library` is refused (open the
  library with `dlopen` and hand the C code its function pointers). `napi_env`/`napi_value`,
  `buffer_length` and `viewSource` are not there.
- **`cstring` results** are plain strings (or `null`), not `CString` objects; `new CString(ptr)` is
  still there when the pointer is wanted too.
- **A `toArrayBuffer` deallocator** is called when the engine frees the buffer; it must be a native
  function, not a `JSCallback` (that would be a callback with no FFI call running, which aborts).
- **Errors**: argument-count and argument-type mistakes are TypeErrors checked before C runs, and
  calls after `close()` throw.
- **No JIT**: Bun compiles a trampoline per symbol; here every call goes through libffi's `ffi_call`,
  so a call costs more than in Bun. It is still a direct call, not a message to another thread.

## cc()

```js
import { cc } from 'xmas:ffi';

const { symbols, close } = cc({
  source: new URL('./add.c', import.meta.url), // a path, a file: URL, or an array of them
  define: { SHIFT: '100' },                     // -DSHIFT=100
  symbols: { add: { args: ['i32', 'i32'], returns: 'i32' } },
});
symbols.add(2, 3); // 105
close();           // frees the compiled code
```

[TinyCC](https://bellard.org/tcc/) is linked into the libc build (`runtime/third_party/tinycc`, the
fork Bun's own `cc()` is built from) and compiles the files into memory: no C compiler on the machine,
no file written. It is built for the CPU xmas is built for, x86_64 or arm64; on any other, `cc()`
throws `cc() is not in this build of xmas`.

- **No C library headers are shipped.** Declare what the code uses (`unsigned long strlen(const char *);`),
  or pass `include` paths to headers on the machine.
- **Calling out.** On Linux and macOS a function the source declares but does not define is looked up
  in the running process, the way `tcc -run` does, so the C library xmas already has loaded is
  there. On Windows nothing is looked up: the code calls what it is given, as a function pointer
  (`dlopen(...).symbols.GetLastError.ptr`, a `JSCallback`).
- **Errors** are thrown as an `Error` whose message is TinyCC's (`cc: /tmp/x.c did not compile:` and
  the lines tcc printed); a declared symbol the source does not define throws as with `dlopen`.
- `flags` is TinyCC's command-line options (`'-O2'`, `['-Wall', '-DX']`); the defaults are
  `-std=c11 -nostdlib`.

## How it is built

`libffi` (the `libffi-sys` crate) compiles libffi's C and assembly from source in its build script,
statically, so the binary needs no libffi on the machine it runs on:

| Target | How libffi is built |
| --- | --- |
| `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | libffi's own `configure` and `make`, with the runner's `cc` |
| `x86_64-apple-darwin`, `aarch64-apple-darwin` | the same, with Apple's clang |
| `x86_64-pc-windows-msvc` | no configure: the C files with `cl`, and `win64_intel.S` preprocessed by `cl` and assembled by `ml64` (the `cc` crate finds both through the Visual Studio install). No extra feature is needed. |

So the libc build needs a C compiler (and on unix, `make`) at build time, which the default build
does not. libloading is pure Rust over `dlopen`/`LoadLibraryW`.

TinyCC is compiled by `runtime/build.rs` with the `cc` crate, as one C file
(`runtime/src/modules/ffi_cc.c` includes `libtcc.c`), for `TCC_TARGET_X86_64` or `TCC_TARGET_ARM64`,
plus `TCC_TARGET_PE` on Windows and `TCC_TARGET_MACHO` on macOS. Its licence is the LGPL 2.1, and it
is linked statically into the libc build only: see `runtime/third_party/tinycc/XMAS.md`.

## Where the code is

| File | Holds |
| --- | --- |
| `runtime/src/modules/ffi.rs` | libraries, calls, closures (threadsafe ones post through the realm's mailbox, `host/pending.rs`), every touch of raw memory |
| `runtime/src/modules/ffi_cc.rs`, `ffi_cc.c` | `cc()`: TinyCC's API, and the one switch it needs |
| `runtime/third_party/tinycc` | TinyCC's source, and what was changed (`XMAS.md`) |
| `runtime/js/ffi.js` | the API's shape: `FFIType`, declarations, `CString`, `read`, `toBuffer` |
| `runtime/tests/ffi.rs` | end to end against the system C library (and kernel32 on Windows): threadsafe callbacks from C's own threads, `cc()` with eta's error-code shim, a Worker posting from inside a blocking call; and the import error of the default build |
| `tests/windows_service.rs` | Windows only: a real service run by xmas, started and stopped by the Service Control Manager |
| `types/modules/ffi.d.ts` | the declarations |
