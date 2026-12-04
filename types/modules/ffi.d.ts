// xmas:ffi — runtime/js/ffi.js over libffi and libloading (src/modules/ffi.rs).

/**
 * A foreign function interface in the shape of `bun:ffi`: open a shared library, call its C
 * functions, hand C a JS function as a function pointer, and read raw memory.
 *
 * **Only in the libc build of xmas** (the `xmas-libc-<version>-<target>` release assets, or
 * `cargo build --features libc`). The default build does not have it: importing `xmas:ffi` there
 * throws an error that says so. `xmas --version` prints `(libc)` after the version in the libc build.
 *
 * Pointers are plain numbers. FFI is unsafe by nature: a wrong declaration or a bad pointer can
 * crash the process. What JS can check -- the number of arguments, the kind of each value, a call
 * through a closed library -- throws instead. See runtime/docs/ffi.md for the differences from Bun.
 */
declare module "xmas:ffi" {
    /** Bun's FFIType numbering; every alias Bun accepts is a key. */
    export const FFIType: {
        readonly char: 0;
        readonly int8_t: 1;
        readonly i8: 1;
        readonly uint8_t: 2;
        readonly u8: 2;
        readonly int16_t: 3;
        readonly i16: 3;
        readonly uint16_t: 4;
        readonly u16: 4;
        readonly int32_t: 5;
        readonly i32: 5;
        readonly int: 5;
        readonly uint32_t: 6;
        readonly u32: 6;
        readonly int64_t: 7;
        readonly i64: 7;
        readonly isize: 7;
        readonly uint64_t: 8;
        readonly u64: 8;
        readonly usize: 8;
        readonly double: 9;
        readonly f64: 9;
        readonly float: 10;
        readonly f32: 10;
        readonly bool: 11;
        readonly ptr: 12;
        readonly pointer: 12;
        readonly "void*": 12;
        readonly "char*": 12;
        readonly void: 13;
        readonly cstring: 14;
        readonly i64_fast: 15;
        readonly u64_fast: 16;
        readonly function: 17;
        readonly fn: 17;
        readonly callback: 17;
        /** Bun's N-API types: not supported, rejected with a TypeError. */
        readonly napi_env: 18;
        /** Bun's N-API types: not supported, rejected with a TypeError. */
        readonly napi_value: 19;
        readonly buffer: 20;
    };

    /** A type, by number or by any of its names. */
    export type FFITypeOrString = (typeof FFIType)[keyof typeof FFIType] | keyof typeof FFIType;

    /** An address in memory. `null` is the null pointer. */
    export type Pointer = number;

    /** What a `ptr`/`function`/`cstring` argument accepts. */
    export type PointerLike =
        | Pointer
        | bigint
        | null
        | ArrayBufferLike
        | ArrayBufferView
        | JSCallback
        | { readonly ptr: Pointer | null };

    export interface FFIFunction {
        /** The argument types; an empty list (the default) takes none. */
        readonly args?: readonly FFITypeOrString[];
        /** The result type; `void` by default. */
        readonly returns?: FFITypeOrString;
        /** For `linkSymbols` and `CFunction`: the address of the function. */
        readonly ptr?: Pointer | bigint;
        /**
         * For a `JSCallback`: C may call it from any thread, and at any time. A call that cannot run
         * where it is made (another thread, or no FFI call running) is posted to the JS thread's
         * event loop and C gets zero back at once, so its result is not C's.
         */
        readonly threadsafe?: boolean;
    }

    export type Symbols = Readonly<Record<string, FFIFunction>>;

    // eslint-disable-next-line @typescript-eslint/no-explicit-any
    type Callable = (...args: any[]) => any;

    export interface Library<Fns extends Symbols = Symbols> {
        /**
         * One JS function per declared symbol. Each checks its argument count and the kind of each
         * argument (TypeError), then calls C. `i64`/`u64` results are always `bigint`;
         * `i64_fast`/`u64_fast` are a `number` when exact, a `bigint` otherwise; `ptr` is a number
         * or `null`; `cstring` is a string (copied) or `null`.
         */
        readonly symbols: { readonly [K in keyof Fns]: Callable & { readonly ptr: Pointer } };
        /** Closes the library. Calling any of its symbols afterwards throws. Closing twice is a no-op. */
        close(): void;
    }

    /**
     * Opens a shared library and binds the declared symbols, each looked up by its key. `null`
     * opens the running program (and the libraries it already linked).
     */
    export function dlopen<Fns extends Symbols>(path: string | URL | null, symbols: Fns): Library<Fns>;

    /** What `cc()` compiles. */
    export interface CCOptions<Fns extends Symbols> {
        /** The C file(s): paths or `file:` URLs. */
        readonly source: string | URL | ReadonlyArray<string | URL>;
        /** The functions to bind, looked up by name in what was compiled. */
        readonly symbols: Fns;
        /** Directories searched by `#include "..."` and `#include <...>`. */
        readonly include?: string | ReadonlyArray<string>;
        /** `-D` macros: name to value (`""` for a bare define). */
        readonly define?: Readonly<Record<string, string>>;
        /** Extra TinyCC options, such as `"-O2"`. */
        readonly flags?: string | ReadonlyArray<string>;
        /** Not supported: `dlopen` the library and hand the C code its function pointers. */
        readonly library?: never;
    }

    /**
     * Compiles C source in memory with TinyCC and binds its functions as `dlopen` binds a library's.
     * `close()` frees the compiled code. No C library headers are shipped: declare what you call.
     * On Linux and macOS an undeclared-elsewhere function is resolved from the running process (the C
     * library among it); on Windows the code can call only what it is given as a pointer.
     */
    export function cc<Fns extends Symbols>(options: CCOptions<Fns>): Library<Fns>;

    /** Binds functions you already have addresses for: each declaration needs a `ptr`. */
    export function linkSymbols<Fns extends Symbols>(symbols: Fns): Library<Fns>;

    /** One function at an address, as `linkSymbols` binds it; `close()` releases it. */
    export function CFunction(fn: FFIFunction & { readonly ptr: Pointer | bigint }): Callable & { close(): void };

    /**
     * A JS function as a C function pointer (a libffi closure).
     *
     * Without `threadsafe`, C may call it only on the JS thread and only while an FFI call made
     * from JS is running (for example `qsort`'s comparator). Called from another thread, or when no
     * FFI call is running, the process prints why and aborts. If the function throws, C gets zero,
     * and the exception is rethrown by the FFI call once C returns.
     *
     * With `threadsafe: true`, a call from another thread (or with no FFI call running) is posted to
     * the JS thread and runs there on a later turn of the event loop; C gets zero at once.
     */
    export class JSCallback {
        constructor(callback: Callable, definition: FFIFunction);
        /** The function pointer; `null` once closed. */
        readonly ptr: Pointer | null;
        /** Whether it was made with `threadsafe: true`. */
        readonly threadsafe: boolean;
        /** Frees the closure. Passing a closed JSCallback to C throws a TypeError. */
        close(): void;
        [Symbol.dispose](): void;
    }

    /** A NUL-terminated (or `byteLength`-long) UTF-8 string read from memory, copied into JS. */
    export class CString extends String {
        constructor(ptr: Pointer, byteOffset?: number, byteLength?: number);
        readonly ptr: Pointer;
        readonly byteOffset: number;
        readonly byteLength: number;
    }

    /** The address of a view's (or buffer's) first byte, plus `byteOffset`. */
    export function ptr(view: ArrayBufferLike | ArrayBufferView, byteOffset?: number): Pointer;

    /**
     * An ArrayBuffer over memory C owns: not a copy, so writes go both ways. Without `byteLength`
     * the memory is read as a NUL-terminated string to find its length. `deallocator` -- a C
     * function `void (*)(void *bytes, void *context)` -- is called when the buffer is collected;
     * it must be native code, not a JSCallback.
     */
    export function toArrayBuffer(
        ptr: Pointer,
        byteOffset?: number,
        byteLength?: number,
        deallocatorContext?: Pointer | null,
        deallocator?: Pointer | null,
    ): ArrayBuffer;

    /** `toArrayBuffer` as a Buffer. */
    export function toBuffer(
        ptr: Pointer,
        byteOffset?: number,
        byteLength?: number,
        deallocatorContext?: Pointer | null,
        deallocator?: Pointer | null,
    ): Buffer;

    /** Reads one value at `ptr + byteOffset`. `i64`/`u64` are bigints; `ptr`/`intptr` are numbers. */
    export const read: {
        i8(ptr: Pointer, byteOffset?: number): number;
        u8(ptr: Pointer, byteOffset?: number): number;
        i16(ptr: Pointer, byteOffset?: number): number;
        u16(ptr: Pointer, byteOffset?: number): number;
        i32(ptr: Pointer, byteOffset?: number): number;
        u32(ptr: Pointer, byteOffset?: number): number;
        i64(ptr: Pointer, byteOffset?: number): bigint;
        u64(ptr: Pointer, byteOffset?: number): bigint;
        f32(ptr: Pointer, byteOffset?: number): number;
        f64(ptr: Pointer, byteOffset?: number): number;
        ptr(ptr: Pointer, byteOffset?: number): number;
        intptr(ptr: Pointer, byteOffset?: number): number;
    };

    /** The platform's shared-library extension: `"dylib"`, `"so"` or `"dll"`. */
    export const suffix: "dylib" | "so" | "dll";

    const ffi: {
        dlopen: typeof dlopen;
        cc: typeof cc;
        linkSymbols: typeof linkSymbols;
        CFunction: typeof CFunction;
        FFIType: typeof FFIType;
        JSCallback: typeof JSCallback;
        CString: typeof CString;
        ptr: typeof ptr;
        toArrayBuffer: typeof toArrayBuffer;
        toBuffer: typeof toBuffer;
        read: typeof read;
        suffix: typeof suffix;
    };
    export default ffi;
}
