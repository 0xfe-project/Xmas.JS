//! xmas:ffi, end to end against the C library every OS already has loaded.
//!
//! With the `ffi` feature (the libc build) the module is called for real: strlen, abs, qsort with
//! a JSCallback comparator, the 64-bit integer rules, raw memory through ptr/toArrayBuffer/read,
//! and the errors that must be TypeErrors instead of crashes. Without it, importing the module must
//! say which build has it.

use xmas_runtime::testkit::{Harness, text_of};

/// Runs `body` as the body of a function in a module that imported xmas:ffi as `ffi` (and every
/// export by name), and returns what it returned, as text.
#[cfg(feature = "ffi")]
fn run(h: &mut Harness, name: &str, body: &str) -> Result<String, String> {
    let source = format!(
        "import * as ffi from 'xmas:ffi';\n\
         const {{ dlopen, cc, linkSymbols, CFunction, FFIType, JSCallback, CString, ptr, toArrayBuffer, toBuffer, read, suffix }} = ffi;\n\
         export const result = String((() => {{ {body} }})());\n"
    );
    let namespace = h.module(name, &source)?;
    let value = h.property(&namespace, "result")?;
    Ok(text_of(&value).unwrap_or_default())
}

#[cfg(not(feature = "ffi"))]
#[test]
fn without_the_feature_importing_says_which_build_has_it() {
    let mut h = Harness::with_modules();
    let namespace = h
        .module(
            "no-ffi.mjs",
            "export const result = await import('xmas:ffi').then(
               () => 'imported',
               (error) => String(error && error.message || error));
             export const bun = await import('bun:ffi').then(
               () => 'imported',
               (error) => String(error && error.message || error));",
        )
        .expect("the probe module runs");
    let error = text_of(&h.property(&namespace, "result").unwrap()).unwrap();
    assert!(error.contains("'xmas:ffi' is not in this build of xmas"), "{error}");
    assert!(error.contains("libc build"), "{error}");
    assert!(error.contains("docs/ffi.md"), "{error}");
    let bun = text_of(&h.property(&namespace, "bun").unwrap()).unwrap();
    assert!(bun.contains("'xmas:ffi'"), "{bun}");
}

#[cfg(feature = "ffi")]
mod enabled {
    use super::*;

    /// The C library, as each OS names it.
    const LIBC: &str = if cfg!(target_os = "linux") {
        "libc.so.6"
    } else if cfg!(target_os = "macos") {
        "/usr/lib/libSystem.B.dylib"
    } else {
        // ucrtbase, not msvcrt: the legacy msvcrt.dll has no C99 strtof/strtoll/strtoull/llabs.
        "ucrtbase.dll"
    };

    fn libc_run(name: &str, body: &str) -> String {
        let mut h = Harness::with_modules();
        let body = format!("const LIBC = {LIBC:?};\n{body}");
        run(&mut h, name, &body).unwrap_or_else(|error| panic!("{name}: {error}"))
    }

    #[test]
    fn strlen_and_abs() {
        let out = libc_run(
            "strlen.mjs",
            "const lib = dlopen(LIBC, {
               strlen: { args: ['cstring'], returns: 'usize' },
               abs: { args: [FFIType.int], returns: FFIType.i32 },
             });
             const fromString = lib.symbols.strlen('hello');
             const fromBuffer = lib.symbols.strlen(new TextEncoder().encode('four\\0tail'));
             const negative = lib.symbols.abs(-42);
             lib.close();
             return JSON.stringify([typeof fromString, String(fromString), String(fromBuffer), negative]);",
        );
        assert_eq!(out, r#"["bigint","5","4",42]"#);
    }

    #[test]
    fn suffix_names_the_platform() {
        let out = libc_run("suffix.mjs", "return suffix;");
        let expected = if cfg!(windows) { "dll" } else if cfg!(target_os = "macos") { "dylib" } else { "so" };
        assert_eq!(out, expected);
    }

    #[test]
    fn qsort_calls_back_into_js() {
        let out = libc_run(
            "qsort.mjs",
            "const { symbols: { qsort }, close } = dlopen(LIBC, {
               qsort: { args: ['ptr', 'usize', 'usize', 'function'], returns: 'void' },
             });
             let calls = 0;
             const compare = new JSCallback((a, b) => {
               calls++;
               return read.i32(a) - read.i32(b);
             }, { args: ['ptr', 'ptr'], returns: 'i32' });
             const numbers = new Int32Array([5, -3, 99, 0, 12, 7, -40]);
             const returned = qsort(numbers, numbers.length, 4, compare);
             close();
             compare.close();
             return JSON.stringify([Array.from(numbers), returned === undefined, calls > 0, compare.ptr]);",
        );
        assert_eq!(out, r#"[[-40,-3,0,5,7,12,99],true,true,null]"#);
    }

    #[test]
    fn a_callback_that_throws_makes_the_call_throw() {
        let out = libc_run(
            "qsort-throws.mjs",
            "const { symbols: { qsort } } = dlopen(LIBC, {
               qsort: { args: ['ptr', 'usize', 'usize', 'callback'], returns: 'void' },
             });
             let calls = 0;
             const compare = new JSCallback(() => { calls++; throw new RangeError('no thanks'); },
               { args: ['ptr', 'ptr'], returns: 'int' });
             const numbers = new Int32Array([3, 2, 1, 0]);
             try {
               qsort(numbers, 4, 4, compare.ptr);
               return 'did not throw';
             } catch (error) {
               return `${error.name}: ${error.message} after ${calls} call(s)`;
             }",
        );
        assert_eq!(out, "RangeError: no thanks after 1 call(s)");
    }

    #[test]
    fn link_symbols_and_cfunction_bind_a_pointer() {
        // A JSCallback's pointer is a C function like any other: binding it and calling it is a
        // C call that calls back into JS.
        let out = libc_run(
            "link.mjs",
            "const twice = new JSCallback((x) => x * 2, { args: ['i32'], returns: 'i32' });
             const lib = linkSymbols({ twice: { args: ['i32'], returns: 'i32', ptr: twice.ptr } });
             const viaLink = lib.symbols.twice(21);
             const fn = CFunction({ args: ['i32'], returns: 'i32', ptr: BigInt(twice.ptr) });
             const viaCFunction = fn(50);
             lib.close();
             let closed;
             try { lib.symbols.twice(1); } catch (error) { closed = error.message; }
             return JSON.stringify([viaLink, viaCFunction, closed]);",
        );
        assert_eq!(
            out,
            r#"[42,100,"twice: the library this symbol came from is closed"]"#
        );
    }

    #[test]
    fn pointers_array_buffers_and_reads() {
        let out = libc_run(
            "memory.mjs",
            "const { symbols: { malloc, free, memset, strcpy } } = dlopen(LIBC, {
               malloc: { args: ['usize'], returns: 'ptr' },
               free: { args: ['ptr'], returns: 'void' },
               memset: { args: ['ptr', 'i32', 'usize'], returns: 'ptr' },
               strcpy: { args: ['ptr', 'cstring'], returns: 'cstring' },
             });
             const block = malloc(16);
             memset(block, 0x41, 16);
             const view = new Uint8Array(toArrayBuffer(block, 0, 16));
             const before = view[15];
             view[0] = 0x7a;
             view[3] = 0;
             const written = read.u8(block, 0);
             const text = new CString(block);
             const sized = new CString(block, 1, 2);
             // A write through C shows in the ArrayBuffer: same bytes, not a copy.
             const copied = strcpy(block, 'xmas');
             const after = String.fromCharCode(...new Uint8Array(toArrayBuffer(block, 0, 4)));
             const nulTerminated = toArrayBuffer(block).byteLength;
             const buffer = toBuffer(block, 1, 3).toString('latin1');
             // ptr() of a view starts where the view starts, and memset writes into JS memory.
             const mine = new Uint8Array(8);
             const sub = mine.subarray(2);
             memset(sub, 7, 3);
             const offsetPtr = ptr(sub) - ptr(mine);
             const dv = new DataView(mine.buffer, 4);
             const viaDataView = ptr(dv) - ptr(mine);
             memset(ptr(mine, 6), 9, 2);
             const nullPtr = malloc(0) === null || true;
             free(block);
             return JSON.stringify([before, written, String(text), text.byteLength, String(sized),
               copied, after, nulTerminated, buffer, Array.from(mine), offsetPtr, viaDataView,
               typeof block, nullPtr]);",
        );
        assert_eq!(
            out,
            r#"[65,122,"zAA",3,"AA","xmas","xmas",4,"mas",[0,0,7,7,7,0,9,9],2,4,"number",true]"#
        );
    }

    #[test]
    fn sixty_four_bit_values() {
        let out = libc_run(
            "int64-values.mjs",
            "const lib = dlopen(LIBC, {
               strtoull: { args: ['cstring', 'ptr', 'i32'], returns: 'u64' },
               strtoll: { args: ['cstring', 'ptr', 'i32'], returns: 'i64' },
               llabs: { args: ['i64'], returns: 'i64_fast' },
             });
             const max = lib.symbols.strtoull('18446744073709551615', null, 10);
             const small = lib.symbols.strtoll('-42', null, 10);
             const fastSmall = lib.symbols.llabs(-7);
             const fastBigNumberIn = lib.symbols.llabs(-9007199254740993n);
             const fromBigIntArg = lib.symbols.llabs(-5n);
             return JSON.stringify([String(max), typeof max, String(small), typeof small,
               fastSmall, typeof fastSmall, String(fastBigNumberIn), typeof fastBigNumberIn,
               fromBigIntArg]);",
        );
        assert_eq!(
            out,
            r#"["18446744073709551615","bigint","-42","bigint",7,"number","9007199254740993","bigint",5]"#
        );
    }

    #[test]
    fn mistakes_js_can_see_are_type_errors() {
        let out = libc_run(
            "mistakes.mjs",
            "const { symbols: { abs, strlen } } = dlopen(LIBC, {
               abs: { args: ['i32'], returns: 'i32' },
               strlen: { args: ['ptr'], returns: 'usize' },
             });
             const caught = [];
             const attempt = (f) => { try { f(); caught.push('no error'); } catch (e) { caught.push(`${e.name}: ${e.message}`); } };
             attempt(() => abs());
             attempt(() => abs(1, 2));
             attempt(() => abs('12'));
             attempt(() => abs(1n));
             attempt(() => strlen('not a pointer'));
             attempt(() => strlen(-1));
             attempt(() => strlen(1.5));
             attempt(() => dlopen(LIBC, { abs: { args: ['int128'], returns: 'i32' } }));
             attempt(() => dlopen(LIBC, { abs: { args: ['napi_env'], returns: 'i32' } }));
             attempt(() => cc({ source: [], symbols: {} }));
             const closed = new JSCallback(() => 0, { args: [], returns: 'i32' });
             closed.close();
             attempt(() => linkSymbols({ f: { args: [], returns: 'i32', ptr: closed.ptr } }));
             attempt(() => toArrayBuffer(null, 0, 4));
             return caught.join('\\n');",
        );
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 12, "{out}");
        assert_eq!(lines[0], "TypeError: abs expects 1 argument(s), got 0");
        assert_eq!(lines[1], "TypeError: abs expects 1 argument(s), got 2");
        assert_eq!(lines[2], "TypeError: argument 0 (i32) must be a number, got a string");
        assert_eq!(lines[3], "TypeError: argument 0 (i32) must be a number, got a BigInt");
        assert!(lines[4].starts_with("TypeError: argument 0 (ptr) must be a pointer"), "{out}");
        assert!(lines[5].starts_with("TypeError: argument 0 (ptr) must be a pointer"), "{out}");
        assert!(lines[6].starts_with("TypeError: argument 0 (ptr) must be a pointer"), "{out}");
        assert_eq!(lines[7], "TypeError: abs argument 0: unknown FFI type \"int128\"");
        assert!(lines[8].starts_with("TypeError: abs argument 0: napi_env"), "{out}");
        assert_eq!(lines[9], "TypeError: cc needs a source");
        assert_eq!(lines[10], "TypeError: f: linkSymbols needs a ptr for every symbol");
        assert_eq!(lines[11], "TypeError: toArrayBuffer's ptr must be a non-null pointer");
    }

    #[test]
    fn close_stops_every_symbol_and_errors_are_plain() {
        let out = libc_run(
            "close.mjs",
            "const lib = dlopen(LIBC, { abs: { args: ['i32'], returns: 'i32' } });
             const abs = lib.symbols.abs;
             const before = abs(-1);
             lib.close();
             lib.close();
             const caught = [];
             try { abs(-1); } catch (e) { caught.push(`${e.name}: ${e.message}`); }
             try { dlopen('/no/such/library.' + suffix, {}); } catch (e) { caught.push(e.name); }
             try { dlopen(LIBC, { no_such_symbol_in_libc: { args: [], returns: 'void' } }); } catch (e) { caught.push(`${e.name}: ${e.message.split(':')[0]}`); }
             return JSON.stringify([before, ...caught]);",
        );
        assert_eq!(
            out,
            r#"[1,"Error: abs: the library this symbol came from is closed","Error","Error: symbol \"no_such_symbol_in_libc\" not found"]"#
        );
    }

    #[test]
    fn floats_and_small_integers() {
        let out = libc_run(
            "floats.mjs",
            "const lib = dlopen(LIBC, {
               strtod: { args: ['cstring', 'ptr'], returns: 'f64' },
               strtof: { args: ['cstring', 'ptr'], returns: 'f32' },
               toupper: { args: ['i32'], returns: 'u8' },
               isdigit: { args: ['i32'], returns: 'i32' },
             });
             const pass = new JSCallback((d, f, c, b, u) => d + f + c + (b ? 1 : 0) + u,
               { args: ['f64', 'f32', 'i8', 'bool', 'u16'], returns: 'f64' });
             const call = CFunction({ args: ['f64', 'f32', 'i8', 'bool', 'u16'], returns: 'f64', ptr: pass.ptr });
             return JSON.stringify([lib.symbols.strtod('2.5', null), lib.symbols.strtof('0.25', null),
               lib.symbols.toupper(97), lib.symbols.isdigit(55) !== 0, lib.symbols.isdigit(65) !== 0,
               call(1.5, 0.5, -3, true, 65535)]);",
        );
        assert_eq!(out, "[2.5,0.25,65,true,false,65535]");
    }

    #[cfg(windows)]
    #[test]
    fn kernel32() {
        let out = libc_run(
            "kernel32.mjs",
            "const { symbols } = dlopen('kernel32.dll', {
               GetCurrentProcessId: { args: [], returns: 'u32' },
               lstrlenA: { args: ['cstring'], returns: 'i32' },
             });
             return JSON.stringify([symbols.GetCurrentProcessId() > 0, symbols.lstrlenA('kernel32')]);",
        );
        assert_eq!(out, "[true,8]");
    }

    /// Like `libc_run`, with `await` allowed in the body.
    fn libc_run_async(name: &str, body: &str) -> String {
        let mut h = Harness::with_modules();
        let source = format!(
            "import * as ffi from 'xmas:ffi';\n\
             const {{ dlopen, cc, linkSymbols, CFunction, FFIType, JSCallback, CString, ptr, toArrayBuffer, toBuffer, read, suffix }} = ffi;\n\
             const LIBC = {LIBC:?};\n\
             export const result = String(await (async () => {{ {body} }})());\n"
        );
        let namespace = h.module(name, &source).unwrap_or_else(|error| panic!("{name}: {error}"));
        let value = h.property(&namespace, "result").unwrap();
        text_of(&value).unwrap_or_default()
    }

    /// Starts `count` native threads that each call `fn` once with its own argument, and waits for
    /// them: pthreads on unix, CreateThread on Windows. The threads are C's, not xmas's.
    const THREADS: &str = if cfg!(windows) {
        "const kernel32 = dlopen('kernel32.dll', {
           CreateThread: { args: ['ptr', 'usize', 'ptr', 'ptr', 'u32', 'ptr'], returns: 'ptr' },
           WaitForSingleObject: { args: ['ptr', 'u32'], returns: 'u32' },
           CloseHandle: { args: ['ptr'], returns: 'i32' },
         });
         const THREAD_RETURNS = 'u32';
         const onThreads = (fn, args) => {
           const handles = args.map((arg) => kernel32.symbols.CreateThread(null, 0, fn, arg, 0, null));
           for (const handle of handles) {
             kernel32.symbols.WaitForSingleObject(handle, 0xFFFFFFFF);
             kernel32.symbols.CloseHandle(handle);
           }
         };"
    } else {
        "const threads = dlopen(LIBC, {
           pthread_create: { args: ['ptr', 'ptr', 'ptr', 'ptr'], returns: 'i32' },
           pthread_join: { args: ['u64', 'ptr'], returns: 'i32' },
         });
         const THREAD_RETURNS = 'ptr';
         const onThreads = (fn, args) => {
           const ids = args.map((arg) => {
             const id = new BigUint64Array(1);
             if (threads.symbols.pthread_create(id, null, fn, arg) !== 0) throw new Error('pthread_create');
             return id[0];
           });
           for (const id of ids) threads.symbols.pthread_join(id, null);
         };"
    };

    #[test]
    fn a_threadsafe_callback_called_from_c_threads_runs_on_the_js_thread() {
        let body = format!(
            "{THREADS}
             const seen = [];
             let done;
             const all = new Promise((resolve) => {{ done = resolve; }});
             const callback = new JSCallback((arg) => {{
               seen.push(arg);
               if (seen.length === 3) done();
               return 0;
             }}, {{ args: ['ptr'], returns: THREAD_RETURNS, threadsafe: true }});
             onThreads(callback, [7, 9, 11]);
             // The threads have finished, and none of them ran JS: their calls wait for the loop.
             const before = seen.length;
             await all;
             callback.close();
             return JSON.stringify([callback.threadsafe, before, seen.sort((a, b) => a - b)]);"
        );
        let out = libc_run_async("threadsafe.mjs", &body);
        assert_eq!(out, "[true,0,[7,9,11]]");
    }

    #[test]
    fn a_threadsafe_callback_on_the_js_thread_runs_at_once() {
        let out = libc_run(
            "threadsafe-sync.mjs",
            "const { symbols: { qsort } } = dlopen(LIBC, {
               qsort: { args: ['ptr', 'usize', 'usize', 'function'], returns: 'void' },
             });
             const compare = new JSCallback((a, b) => read.i32(a) - read.i32(b),
               { args: ['ptr', 'ptr'], returns: 'i32', threadsafe: true });
             const numbers = new Int32Array([5, 3, 9, 1]);
             qsort(numbers, numbers.length, 4, compare);
             compare.close();
             return Array.from(numbers).join(',');",
        );
        assert_eq!(out, "1,3,5,9");
    }

    /// eta's shim (apps/daemon/src/windows-api.ts): a call and the error it set, read in C at once.
    const LAST_ERROR_C: &str = r#"
typedef unsigned long long u64;
typedef u64 (*win32_call)(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64);
static unsigned int (*get_last_error)(void);
static void (*set_last_error)(unsigned int);

void bind_errors(void *get, void *set) {
  get_last_error = (unsigned int (*)(void))get;
  set_last_error = (void (*)(unsigned int))set;
}

static u64 invoke(void *f, unsigned int *code, u64 a0, u64 a1, u64 a2, u64 a3, u64 a4, u64 a5,
                  u64 a6, u64 a7, u64 a8, u64 a9, u64 a10, u64 a11, u64 a12) {
  set_last_error(0);
  u64 result = ((win32_call)f)(a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12);
  *code = get_last_error();
  return result;
}

void *call_pointer(void *f, unsigned int *code, u64 a0, u64 a1, u64 a2, u64 a3, u64 a4, u64 a5,
                   u64 a6, u64 a7, u64 a8, u64 a9, u64 a10, u64 a11, u64 a12) {
  return (void *)invoke(f, code, a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12);
}

int call_int(void *f, unsigned int *code, u64 a0, u64 a1, u64 a2, u64 a3, u64 a4, u64 a5,
             u64 a6, u64 a7, u64 a8, u64 a9, u64 a10, u64 a11, u64 a12) {
  return (int)invoke(f, code, a0, a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12);
}
"#;

    fn c_file(name: &str, source: &str) -> String {
        let dir = std::env::temp_dir().join(format!("xmas-ffi-cc-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, source).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[test]
    fn cc_compiles_c_in_memory_and_binds_it() {
        let path = c_file("add.c", "int add(int a, int b) { return a + b + SHIFT; }\n\
                                    double half(double x) { return x / 2; }\n");
        let out = libc_run(
            "cc.mjs",
            &format!(
                "const lib = cc({{ source: {path:?}, define: {{ SHIFT: '100' }}, symbols: {{
                   add: {{ args: ['i32', 'i32'], returns: 'i32' }},
                   half: {{ args: ['f64'], returns: 'f64' }},
                 }} }});
                 const result = [lib.symbols.add(2, 3), lib.symbols.half(5), typeof lib.symbols.add.ptr];
                 lib.close();
                 try {{ lib.symbols.add(1, 1); }} catch (e) {{ result.push(e.message); }}
                 return JSON.stringify(result);"
            ),
        );
        assert_eq!(out, r#"[105,2.5,"number","add: the library this symbol came from is closed"]"#);
    }

    #[test]
    fn cc_says_why_it_did_not_compile() {
        let bad = c_file("bad.c", "int broken( { return 0; }\n");
        let good = c_file("good.c", "int there(void) { return 1; }\n");
        let out = libc_run(
            "cc-errors.mjs",
            &format!(
                "const caught = [];
                 try {{ cc({{ source: {bad:?}, symbols: {{}} }}); }} catch (e) {{ caught.push(e.message); }}
                 try {{ cc({{ source: {good:?}, symbols: {{ missing: {{ returns: 'i32' }} }} }}); }} catch (e) {{ caught.push(e.message); }}
                 try {{ cc({{ source: {good:?}, library: ['m'], symbols: {{}} }}); }} catch (e) {{ caught.push(e.message); }}
                 return caught.join('\\n');"
            ),
        );
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("cc: ") && lines[0].contains("did not compile"), "{out}");
        assert!(lines[1].contains("error"), "{out}");
        assert!(out.contains("symbol \"missing\" not found"), "{out}");
        assert!(out.contains("cc: library is not supported"), "{out}");
    }

    /// The C library is reachable from compiled code on unix, as from `tcc -run`.
    #[cfg(unix)]
    #[test]
    fn cc_code_calls_the_c_library_of_the_process() {
        let path = c_file("strlen.c", "unsigned long strlen(const char *);\n\
                                       int length(const char *text) { return (int)strlen(text); }\n");
        let out = libc_run(
            "cc-libc.mjs",
            &format!(
                "const {{ symbols }} = cc({{ source: {path:?}, symbols: {{ length: {{ args: ['cstring'], returns: 'i32' }} }} }});
                 return symbols.length('seven!!');"
            ),
        );
        assert_eq!(out, "7");
    }

    /// eta's error-code shim, compiled by cc() and bound to the error functions: on Windows the real
    /// GetLastError/SetLastError around a Win32 call that fails; elsewhere JS stands in for them.
    #[test]
    fn cc_compiles_etas_last_error_shim() {
        let path = c_file("last-error.c", LAST_ERROR_C);
        let setup = if cfg!(windows) {
            "const k = dlopen('kernel32.dll', {
               GetLastError: { args: [], returns: 'u32' },
               SetLastError: { args: ['u32'], returns: 'void' },
               CloseHandle: { args: ['ptr'], returns: 'i32' },
             }).symbols;
             symbols.bind_errors(k.GetLastError.ptr, k.SetLastError.ptr);
             // CloseHandle of a handle that is not one: FALSE, ERROR_INVALID_HANDLE (6).
             const failing = k.CloseHandle.ptr;
             const args = [0x12345678];"
        } else {
            "let last = 0;
             const get = new JSCallback(() => last, { args: [], returns: 'u32' });
             const set = new JSCallback((code) => { last = code; }, { args: ['u32'], returns: 'void' });
             symbols.bind_errors(get, set);
             const failing = new JSCallback((handle) => { last = 6; return 0; }, { args: ['ptr'], returns: 'i32' });
             const args = [0x12345678];"
        };
        let out = libc_run(
            "cc-shim.mjs",
            &format!(
                "const {{ ptr: p, i32 }} = FFIType;
                 const shimCall = {{ args: Array.from({{ length: 15 }}).fill(p) }};
                 const {{ symbols }} = cc({{ source: new URL({url:?}), symbols: {{
                   bind_errors: {{ args: [p, p], returns: FFIType.void }},
                   call_pointer: {{ ...shimCall, returns: p }},
                   call_int: {{ ...shimCall, returns: i32 }},
                 }} }});
                 {setup}
                 const code = new Uint32Array(1);
                 const padded = [...args];
                 while (padded.length < 13) padded.push(0);
                 const value = symbols.call_int(failing, code, ...padded);
                 return JSON.stringify([value, code[0]]);",
                url = format!("file://{}{}", if cfg!(windows) { "/" } else { "" }, path.replace('\\', "/")),
            ),
        );
        assert_eq!(out, "[0,6]");
    }

    /// A Worker that blocks in an FFI call and posts from the callback C makes during it: the
    /// parent receives the messages while the call is still running. The shape of eta's service
    /// dispatcher, which posts each control from inside StartServiceCtrlDispatcherW.
    #[test]
    fn a_worker_blocked_in_ffi_posts_from_its_callbacks() {
        let sleep = if cfg!(windows) {
            "const pause = dlopen('kernel32.dll', { Sleep: { args: ['u32'], returns: 'void' } }).symbols.Sleep;
             const nap = () => pause(150);"
        } else {
            "const pause = dlopen(LIBC, { usleep: { args: ['u32'], returns: 'i32' } }).symbols.usleep;
             const nap = () => pause(150000);"
        };
        let worker = format!(
            "import {{ dlopen, JSCallback }} from 'xmas:ffi';
             const LIBC = {LIBC:?};
             self.onmessage = () => {{
               const {{ qsort }} = dlopen(LIBC, {{ qsort: {{ args: ['ptr', 'usize', 'usize', 'ptr'], returns: 'void' }} }}).symbols;
               {sleep}
               let calls = 0;
               const compare = new JSCallback((a, b) => {{ postMessage({{ control: ++calls }}); nap(); return 0; }},
                 {{ args: ['ptr', 'ptr'], returns: 'i32' }});
               qsort(new Int32Array([3, 1, 2]), 3, 4, compare);
               postMessage({{ returned: Date.now(), calls }});
               close();
             }};"
        );
        let body = format!(
            "const url = URL.createObjectURL(new Blob([{worker:?}], {{ type: 'application/typescript' }}));
             const worker = new Worker(url);
             const got = [];
             const finished = new Promise((resolve) => {{
               worker.onmessage = ({{ data }}) => {{
                 got.push({{ ...data, received: Date.now() }});
                 if (data.returned) resolve(data);
               }};
             }});
             worker.postMessage('start');
             const end = await finished;
             const controls = got.filter((m) => m.control);
             return JSON.stringify([controls.length === end.calls, controls[0].received < end.returned]);"
        );
        let out = libc_run_async("worker-ffi.mjs", &body);
        assert_eq!(out, "[true,true]");
    }

    /// eta's whole Windows path short of being a service: the dispatcher in a Worker, ServiceMain a
    /// threadsafe callback, the error read by the cc() shim. Outside a service,
    /// StartServiceCtrlDispatcherW fails at once with ERROR_FAILED_SERVICE_CONTROLLER_CONNECT.
    #[cfg(windows)]
    #[test]
    fn etas_dispatcher_runs_in_a_worker() {
        let path = c_file("last-error.c", LAST_ERROR_C).replace('\\', "/");
        let worker = format!(
            "import {{ cc, dlopen, FFIType, JSCallback, ptr }} from 'xmas:ffi';
             self.onmessage = ({{ data }}) => {{
               const shimCall = {{ args: Array.from({{ length: 15 }}).fill('ptr') }};
               const shim = cc({{ source: {path:?}, symbols: {{
                 bind_errors: {{ args: ['ptr', 'ptr'], returns: 'void' }},
                 call_int: {{ ...shimCall, returns: 'i32' }},
               }} }}).symbols;
               const k = dlopen('kernel32.dll', {{
                 GetLastError: {{ args: [], returns: 'u32' }},
                 SetLastError: {{ args: ['u32'], returns: 'void' }},
               }}).symbols;
               shim.bind_errors(k.GetLastError.ptr, k.SetLastError.ptr);
               const {{ symbols }} = dlopen('advapi32.dll', {{
                 StartServiceCtrlDispatcherW: {{ args: [FFIType.ptr], returns: FFIType.i32 }},
               }});
               const name = new Uint8Array(Buffer.from(data.name + '\\0', 'utf16le'));
               const table = new BigUint64Array(4);
               table[0] = BigInt(ptr(name));
               table[1] = BigInt(data.serviceMain);
               const code = new Uint32Array(1);
               const args = [ptr(table)];
               while (args.length < 13) args.push(0);
               const ok = shim.call_int(symbols.StartServiceCtrlDispatcherW.ptr, code, ...args);
               postMessage({{ returned: ok, code: code[0] }});
               close();
             }};"
        );
        let body = format!(
            "const worker = new Worker(URL.createObjectURL(new Blob([{worker:?}], {{ type: 'application/typescript' }})));
             const serviceMain = new JSCallback(() => {{}}, {{ args: [FFIType.u32, FFIType.ptr], returns: FFIType.void, threadsafe: true }});
             const answer = new Promise((resolve) => {{ worker.onmessage = ({{ data }}) => resolve(data); }});
             worker.postMessage({{ name: 'xmas-test', serviceMain: serviceMain.ptr }});
             const {{ returned, code }} = await answer;
             return JSON.stringify([returned, code]);"
        );
        let out = libc_run_async("dispatcher.mjs", &body);
        assert_eq!(out, "[0,1063]");
    }
}
