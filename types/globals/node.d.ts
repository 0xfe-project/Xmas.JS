// Node-flavoured globals of Xmas.JS: Buffer, EventEmitter, process, global, assert, util, and the
// CommonJS names a wrapped CommonJS file sees (require, module, exports, __filename, __dirname).
//
// Buffer and EventEmitter are declared here as interface + var, so modules re-export them
// (node:buffer, node:events) and other files can use `Buffer` / `EventEmitter` as types.

// ---------------------------------------------------------------------------------------------
// Buffer
// ---------------------------------------------------------------------------------------------

/**
 * The encodings Buffer accepts (matched case-insensitively at runtime; anything else throws
 * `TypeError: Unknown encoding`).
 *
 * Caveats in Xmas.JS:
 * - `"base64url"` is treated as `"base64"` in both directions: `toString("base64url")` produces
 *   standard, padded base64 (`+`, `/`, `=`), and decoding skips `-` and `_` instead of mapping them.
 * - Base64 decoding is lenient: characters outside the base64 alphabet are skipped, not rejected.
 * - `"ascii"` behaves exactly like `"latin1"` (no 7-bit masking).
 * - `"hex"` decoding ignores whitespace and throws on an odd length or a non-hex digit.
 */
type BufferEncoding =
    | "utf8"
    | "utf-8"
    | "utf16le"
    | "utf-16le"
    | "ucs2"
    | "ucs-2"
    | "latin1"
    | "binary"
    | "base64"
    | "base64url"
    | "hex"
    | "ascii";

/**
 * Node's Buffer, implemented in Xmas.JS as a plain JS subclass of `Uint8Array`.
 *
 * Only the members below exist on top of `Uint8Array`: there are no `readUInt*` / `writeInt*` /
 * `readFloat*` / `readBigInt*` helpers, no `write`, `copy`, `swap16`, `readUIntLE`, etc. Use a
 * `DataView` over `buf.buffer` for numeric reads and writes.
 */
interface Buffer extends Uint8Array<ArrayBuffer> {
    /** A view over the same memory (as in Node), still a Buffer. */
    subarray(start?: number, end?: number): Buffer;
    /**
     * A **copy** of the range, still a Buffer.
     *
     * Differs from Node, where `buf.slice` returns a view sharing memory; use `subarray` for a view.
     */
    slice(start?: number, end?: number): Buffer;
    /**
     * Fills the whole buffer with the bytes of `value` in `encoding`, repeated.
     *
     * There is no `offset` / `end`: the entire buffer is always filled.
     */
    fill(value: string, encoding?: BufferEncoding): this;
    /** Fills the whole buffer with one byte value. Any `start` / `end` argument is ignored. */
    fill(value: number): this;
    /** Decodes `[start, end)` as text in `encoding` (default `"utf8"`; invalid UTF-8 becomes U+FFFD). */
    toString(encoding?: BufferEncoding, start?: number, end?: number): string;
    /**
     * Xmas.JS extension: decodes `length` bytes from `offset` in `encoding`, given as an option bag.
     */
    toString(options: { encoding?: BufferEncoding; offset?: number; length?: number }): string;
    /** `{ type: "Buffer", data: [...bytes] }`, what `JSON.stringify` writes for a Buffer. */
    toJSON(): { type: "Buffer"; data: number[] };
    /** True when `other` has the same length and bytes. */
    equals(other: ArrayLike<number>): boolean;
    /**
     * Byte-by-byte comparison with `other`: -1, 0 or 1.
     *
     * Only the one-argument form exists; Node's target/source range arguments are not supported.
     */
    compare(other: ArrayLike<number>): -1 | 0 | 1;
    indexOf(value: string | number | Uint8Array, byteOffset?: number, encoding?: BufferEncoding): number;
    indexOf(value: string, encoding: BufferEncoding): number;
    lastIndexOf(value: string | number | Uint8Array, byteOffset?: number, encoding?: BufferEncoding): number;
    lastIndexOf(value: string, encoding: BufferEncoding): number;
    includes(value: string | number | Uint8Array, byteOffset?: number, encoding?: BufferEncoding): boolean;
    includes(value: string, encoding: BufferEncoding): boolean;
}

interface BufferConstructor {
    readonly prototype: Buffer;
    /** A zero-filled Buffer of `size` bytes (the inherited `Uint8Array` constructor; prefer `Buffer.alloc`). */
    new (size: number): Buffer;
    /** A Buffer holding a copy of the given byte values (the inherited `Uint8Array` constructor). */
    new (array: ArrayLike<number> | Iterable<number>): Buffer;
    /** A Buffer **viewing** `buffer` (the inherited `Uint8Array` constructor; memory is shared). */
    new (buffer: ArrayBuffer, byteOffset?: number, length?: number): Buffer;

    /** Encodes `text` in `encoding` (default `"utf8"`). */
    from(text: string, encoding?: BufferEncoding): Buffer;
    /**
     * A Buffer holding a **copy** of `length` bytes of `buffer` from `byteOffset`.
     *
     * Differs from Node, where `Buffer.from(arrayBuffer)` shares memory. `SharedArrayBuffer` is not
     * accepted (throws).
     */
    from(buffer: ArrayBuffer, byteOffset?: number, length?: number): Buffer;
    /** A copy of a typed array's elements (each truncated to a byte) or of an array-like of numbers. */
    from(data: ArrayBufferView | ArrayLike<number>): Buffer;
    /** Xmas.JS extension: `Buffer.from(text, encoding)` without the argument sniffing. */
    fromString(text: string, encoding?: BufferEncoding): Buffer;
    /** A zero-filled Buffer of `size` bytes, then filled with `fill` if given. */
    alloc(size: number, fill?: string | number, encoding?: BufferEncoding): Buffer;
    /** A Buffer of `size` bytes. In Xmas.JS it is zero-filled, same as `alloc`. */
    allocUnsafe(size: number): Buffer;
    /** `value instanceof Buffer`. */
    isBuffer(value: unknown): value is Buffer;
    /** Byte-by-byte comparison of `a` and `b` (each passed through `Buffer.from`): -1, 0 or 1. */
    compare(a: ArrayBufferView | ArrayLike<number>, b: ArrayBufferView | ArrayLike<number>): -1 | 0 | 1;
    /**
     * Bytes in `value`: a string's length once encoded in `encoding`, or a view's / ArrayBuffer's
     * byteLength. Any other value gives 0.
     */
    byteLength(value: string | ArrayBufferView | ArrayBuffer, encoding?: BufferEncoding): number;
    /** Joins `list` into a new Buffer, truncated to `totalLength` when given. */
    concat(list: readonly Uint8Array[], totalLength?: number): Buffer;
}

/** Node's Buffer: a Uint8Array subclass with encoding helpers. Also exported by `node:buffer`. */
declare var Buffer: BufferConstructor;

// ---------------------------------------------------------------------------------------------
// EventEmitter
// ---------------------------------------------------------------------------------------------

/**
 * Node's EventEmitter as Xmas.JS implements it (runtime/js/events.js).
 *
 * Present: `addListener`/`on`, `prependListener`, `once`, `prependOnceListener`,
 * `removeListener`/`off`, `removeAllListeners`, `setMaxListeners`, `getMaxListeners`,
 * `emit`, `listeners`, `rawListeners`, `listenerCount`, `eventNames`.
 * Absent: the `newListener` / `removeListener` meta-events.
 */
interface EventEmitter {
    /** Appends `listener` for `eventName`. */
    addListener(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Appends `listener` for `eventName` (alias of `addListener`). */
    on(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Puts `listener` first in the list for `eventName`. */
    prependListener(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Adds a listener that removes itself before its first call. */
    once(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Prepends a one-time listener for `eventName`. */
    prependOnceListener(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Removes one registration of `listener` (or of a `once` wrapper around it). */
    removeListener(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Alias of `removeListener`. */
    off(eventName: string | symbol, listener: (...args: any[]) => void): this;
    /** Removes every listener of `eventName`, or of every event when omitted. */
    removeAllListeners(eventName?: string | symbol): this;
    /** Sets the per-instance max-listeners value (throws `RangeError` for negative or NaN). */
    setMaxListeners(n: number): this;
    /** Returns the per-instance max-listeners value or `EventEmitter.defaultMaxListeners`. */
    getMaxListeners(): number;
    /**
     * Calls each listener of `eventName` synchronously with `args`; true when there was one.
     *
     * An `"error"` with no listener throws its first argument (or `Error("Unhandled error")` when
     * that is not an Error). `events.errorMonitor` listeners are not called on `"error"`.
     */
    emit(eventName: string | symbol, ...args: any[]): boolean;
    /** Copies of the listeners of `eventName` (a `once` listener is given unwrapped). */
    listeners(eventName: string | symbol): ((...args: any[]) => void)[];
    /** Copies of the raw listener wrappers registered for `eventName`. */
    rawListeners(eventName: string | symbol): ((...args: any[]) => void)[];
    /** How many listeners `eventName` has. */
    listenerCount(eventName: string | symbol): number;
    /** The event names that have (or had) a listener list. */
    eventNames(): (string | symbol)[];
}

interface EventEmitterConstructor {
    readonly prototype: EventEmitter;
    new (): EventEmitter;
    /** Set by `events.setMaxListeners(n)`; nothing in Xmas.JS reads it. Starts at 10. */
    defaultMaxListeners: number;
    /** Same as `events.once`. */
    once: typeof import("node:events").once;
    /** Same as `events.on`. */
    on: typeof import("node:events").on;
    /** Same as `events.listenerCount`. */
    listenerCount: typeof import("node:events").listenerCount;
    /** Same as `events.getEventListeners`. */
    getEventListeners: typeof import("node:events").getEventListeners;
    /** Same as `events.setMaxListeners`. */
    setMaxListeners: typeof import("node:events").setMaxListeners;
    /** Same as `events.errorMonitor`. */
    readonly errorMonitor: typeof import("node:events").errorMonitor;
    /** Same as `events.addAbortListener`. */
    addAbortListener: typeof import("node:events").addAbortListener;
    /** The class itself, for `const { EventEmitter } = require("events")`. */
    readonly EventEmitter: EventEmitterConstructor;
}

/** Node's EventEmitter class. Also the default export of `node:events`. */
declare var EventEmitter: EventEmitterConstructor;

// ---------------------------------------------------------------------------------------------
// process, global, assert, util
// ---------------------------------------------------------------------------------------------

/** The process object: argv, env, cwd, exit, stdio and the rest. Same object as `node:process`'s default. */
declare var process: import("node:process").Process;

/** The global object itself (`global === globalThis`), for packages written before `globalThis`. */
declare var global: typeof globalThis;

/** The `node:assert` function, with its methods attached. */
declare var assert: typeof import("node:assert").default;

/** The `node:util` module object. */
declare var util: typeof import("node:util").default;

// ---------------------------------------------------------------------------------------------
// CommonJS module scope
// ---------------------------------------------------------------------------------------------

/**
 * The `require` of a CommonJS file (and of an ES module that calls a free `require`).
 *
 * Xmas.JS resolves `require` by a static scan of the file before it runs: only
 * `require("string literal")` works, and every such target is loaded before the file's body,
 * even one written inside an `if` or a function. A computed specifier throws `MODULE_NOT_FOUND`.
 * A CommonJS target gives its `module.exports`; an ES module or a built-in gives its namespace (a
 * built-in with a default export gives that default).
 *
 * A require looks in `require.cache` first; a file deleted from it runs again when it is next
 * required.
 */
interface NodeRequire {
    /** The module's exports; its shape is unknown to the type system. */
    (id: string): any;
    /** The path `id` resolves to from this file; a built-in's bare name for a built-in. */
    resolve(id: string): string;
    /**
     * The CommonJS module table, shared by every require: absolute path to module. Builtins are
     * never in it. Delete an entry and the file runs again when it is next required; put
     * `{ exports }` under a path and that is what a require of the file gives.
     */
    cache: Record<string, NodeModule | { exports: any }>;
    /** The entry module when the program started at a CommonJS file; undefined otherwise. */
    readonly main: NodeModule | undefined;
}

/** The `module` object of a CommonJS file. */
interface NodeModule {
    /** What the file exports; replace it or add to it. */
    exports: any;
    /** The resolved path of the file, or `.` for the entry. */
    id: string;
    /** The resolved path of the file. */
    filename: string | null;
    /** The directory the file is in. */
    path: string;
    /** True once the file's body has finished running. */
    loaded: boolean;
    /** The modules this one required, in order. */
    children: NodeModule[];
    /** The node_modules directories a package is looked for in, deepest first. */
    paths: string[];
    /** The module that first required this one; null for the entry. */
    parent: NodeModule | null | undefined;
    /** This module's require. */
    require(id: string): any;
}

/**
 * Only defined in a CommonJS file (a `.cjs` file, or a `.js` file with no import/export that
 * uses one of the CommonJS names); see {@link NodeRequire}.
 */
declare var require: NodeRequire;
/** Only defined in a CommonJS file: its module object. */
declare var module: NodeModule;
/** Only defined in a CommonJS file: the initial `module.exports` object. */
declare var exports: any;
/** Only defined in a CommonJS file: its absolute path. */
declare var __filename: string;
/** Only defined in a CommonJS file: the directory of its absolute path. */
declare var __dirname: string;
