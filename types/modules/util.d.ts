// node:util (runtime/js/util.js, runtime/src/modules/util.rs) and node:util/types
// (runtime/js/util_types.js).

declare module "node:util" {
    /**
     * Options `inspect` accepts. Only `colors` has an effect: the walker always expands four levels,
     * shows only enumerable own properties and wraps at its own width.
     */
    export interface InspectOptions {
        /** Wrap values in ANSI colour codes. */
        colors?: boolean;
        /** Accepted and ignored (the depth is fixed at 4). */
        depth?: number | null;
        /** Accepted and ignored. */
        showHidden?: boolean;
        /** Accepted and ignored. */
        breakLength?: number;
        /** Accepted and ignored. */
        compact?: boolean | number;
        /** Accepted and ignored. */
        sorted?: boolean;
    }

    export interface Inspect {
        /**
         * A Node-style rendering of `value` (strings unquoted at the top level). `Map` and `Set` print
         * their class name without members. Only `options.colors` is honoured.
         */
        (value: unknown, options?: InspectOptions): string;
        /** `Symbol.for("nodejs.util.inspect.custom")`. */
        readonly custom: unique symbol;
        /** `{ depth: 4, colors: false, showHidden: false }`. Changing it has no effect. */
        defaultOptions: InspectOptions;
    }

    /** Renders any value as text, the way `console.log` does. */
    export const inspect: Inspect;

    /**
     * printf-style formatting: `%s %d %i %f %j %o %O %c %%`; unused arguments are appended,
     * inspected. `%c` consumes its argument and prints nothing.
     */
    export function format(format?: unknown, ...args: unknown[]): string;
    /** `format`, inspecting with `options` (only `colors` matters). */
    export function formatWithOptions(options: InspectOptions, format?: unknown, ...args: unknown[]): string;

    /**
     * Sets `constructor.prototype`'s prototype to `superConstructor.prototype` and
     * `constructor.super_` to `superConstructor`.
     */
    export function inherits(constructor: Function, superConstructor: Function): void;

    /** A callback-last function turned into a promise-returning one. */
    export interface CustomPromisify<T extends Function> extends Function {
        [promisify.custom]: T;
    }

    /**
     * Wraps a Node-style callback-last function `(…args, (error, value) => void)` into one that
     * returns a promise of `value`. A function carrying `[promisify.custom]` gives that instead.
     * Only the first value after the error is kept.
     */
    export function promisify<T extends Function>(original: CustomPromisify<T>): T;
    export function promisify<R>(original: (callback: (error: any, result: R) => void) => void): () => Promise<R>;
    export function promisify(original: (callback: (error?: any) => void) => void): () => Promise<void>;
    export function promisify<A1, R>(
        original: (a1: A1, callback: (error: any, result: R) => void) => void,
    ): (a1: A1) => Promise<R>;
    export function promisify<A1>(original: (a1: A1, callback: (error?: any) => void) => void): (a1: A1) => Promise<void>;
    export function promisify<A1, A2, R>(
        original: (a1: A1, a2: A2, callback: (error: any, result: R) => void) => void,
    ): (a1: A1, a2: A2) => Promise<R>;
    export function promisify<A1, A2>(
        original: (a1: A1, a2: A2, callback: (error?: any) => void) => void,
    ): (a1: A1, a2: A2) => Promise<void>;
    export function promisify<A1, A2, A3, R>(
        original: (a1: A1, a2: A2, a3: A3, callback: (error: any, result: R) => void) => void,
    ): (a1: A1, a2: A2, a3: A3) => Promise<R>;
    export function promisify(original: Function): (...args: unknown[]) => Promise<unknown>;
    export namespace promisify {
        /** `Symbol.for("nodejs.util.promisify.custom")`. */
        const custom: unique symbol;
    }

    /**
     * The reverse of promisify: a function taking a trailing `(error, value)` callback, called on a
     * microtask after the promise settles. A rejection with a falsy reason is passed through as is.
     */
    export function callbackify<R>(original: () => Promise<R>): (callback: (error: unknown, result: R) => void) => void;
    export function callbackify<A1, R>(
        original: (a1: A1) => Promise<R>,
    ): (a1: A1, callback: (error: unknown, result: R) => void) => void;
    export function callbackify<A1, A2, R>(
        original: (a1: A1, a2: A2) => Promise<R>,
    ): (a1: A1, a2: A2, callback: (error: unknown, result: R) => void) => void;
    export function callbackify(
        original: (...args: any[]) => Promise<unknown>,
    ): (...args: any[]) => void;

    /** Wraps `fn` so the first call prints `DeprecationWarning: <message> [<code>]` to stderr. */
    export function deprecate<T extends Function>(fn: T, message: string, code?: string): T;

    export interface DebugLogger {
        (format?: unknown, ...args: unknown[]): void;
        /** Always false. */
        enabled: boolean;
    }
    /** Returns a logger that never prints (`NODE_DEBUG` is not read); `enabled` is false. */
    export function debuglog(section: string, callback?: (logger: DebugLogger) => void): DebugLogger;
    /** Alias of `debuglog`. */
    export const debug: typeof debuglog;

    /** The style names `styleText` knows (runtime/src/modules/util.rs). */
    export type Style =
        | "reset" | "bold" | "dim" | "italic" | "underline" | "blink" | "inverse" | "hidden"
        | "strikethrough" | "doubleunderline" | "framed" | "overlined"
        | "black" | "red" | "green" | "yellow" | "blue" | "magenta" | "cyan" | "white" | "gray"
        | "redBright" | "greenBright" | "yellowBright" | "blueBright" | "magentaBright" | "cyanBright"
        | "whiteBright"
        | "bgBlack" | "bgRed" | "bgGreen" | "bgYellow" | "bgBlue" | "bgMagenta" | "bgCyan" | "bgWhite"
        | "bgGray"
        | "bgRedBright" | "bgGreenBright" | "bgYellowBright" | "bgBlueBright" | "bgMagentaBright"
        | "bgCyanBright" | "bgWhiteBright";

    /**
     * Wraps `text` in the ANSI codes of `format` (one style or several). Always emits the codes:
     * the options (`stream`, `validateStream`) are ignored and NO_COLOR is not consulted. An unknown
     * style throws TypeError.
     */
    export function styleText(format: Style | readonly Style[], text: string, options?: object): string;

    /** Removes ANSI CSI escape sequences from `text`. */
    export function stripVTControlCharacters(text: string): string;

    /**
     * Structural equality the way `assert.deepStrictEqual` reads it: same prototype, same own
     * enumerable keys, `NaN` equals `NaN`, `-0` differs from `+0`. Set members are compared by
     * identity; errors by name and message only.
     */
    export function isDeepStrictEqual(a: unknown, b: unknown): boolean;

    /** `Array.isArray`. */
    export const isArray: (value: unknown) => value is unknown[];

    /** Returns `String(value)`: lone surrogates are NOT replaced with U+FFFD. */
    export function toUSVString(value: string): string;

    /** Always returns `[]`: call sites are not available. */
    export function getCallSites(frameCount?: number, options?: object): never[];

    /**
     * The errno table Xmas.JS can produce (Linux numbering, negative): code → `[name, message]`.
     * Only the codes the runtime's own fs/net/spawn calls raise are present.
     */
    export function getSystemErrorMap(): Map<number, [string, string]>;
    /** The name (`"ENOENT"`) for a negative errno, or `"Unknown system error <n>"`. */
    export function getSystemErrorName(errno: number): string;
    /** The message for a negative errno; throws RangeError for one not in the table. */
    export function getSystemErrorMessage(errno: number): string;

    /** The global `TextDecoder` class (same constructor as `globalThis.TextDecoder`). */
    export var TextDecoder: typeof globalThis.TextDecoder;
    export type TextDecoder = globalThis.TextDecoder;
    /** The global `TextEncoder` class (same constructor as `globalThis.TextEncoder`). */
    export var TextEncoder: typeof globalThis.TextEncoder;
    export type TextEncoder = globalThis.TextEncoder;

    /** Resolves when `signal` aborts (immediately if it already has). `resource` is ignored. */
    export function aborted(signal: AbortSignal, resource: unknown): Promise<void>;

    /**
     * Parses dotenv text: `KEY=value` lines (an optional `export ` prefix), `#` comments, values in
     * matching quotes taken literally. No escapes, no multi-line values, no variable expansion.
     */
    export function parseEnv(content: string): Record<string, string>;

    export interface ParseArgsOptionConfig {
        /** Defaults to `"boolean"`, or `"string"` when `multiple` is set. */
        type?: "string" | "boolean";
        /** Collect every occurrence into an array. */
        multiple?: boolean;
        /** One character: `-x` sets this option. */
        short?: string;
        /** The value of an option that was not given (an array is copied); without one it is absent. */
        default?: string | boolean | string[] | boolean[];
    }

    export interface ParseArgsConfig {
        /** The arguments to parse; defaults to `process.argv.slice(2)`. */
        args?: readonly string[];
        /** Option definitions, by long name. */
        options?: Record<string, ParseArgsOptionConfig>;
        /** Default true: an unknown option or a repeated non-`multiple` option throws TypeError. */
        strict?: boolean;
        /** Default false in strict mode, true otherwise. */
        allowPositionals?: boolean;
        /** Not supported (ignored). */
        tokens?: boolean;
        /** Not supported (ignored). */
        allowNegative?: boolean;
    }

    /**
     * A small Node-compatible argument parser: `--name`, `--name=value`, `--name value`, `-x`, `-x value`
     * (`x` an option's `short`, or its name), `--` ending options, and each option's `default` for one
     * that was not given. Short-option grouping (`-abc`) and tokens are not implemented; values are not
     * narrowed per option in the result type.
     */
    export function parseArgs(config?: ParseArgsConfig): {
        values: Record<string, string | boolean | (string | boolean)[] | undefined>;
        positionals: string[];
    };

    /**
     * A small set of type predicates. This is NOT `node:util/types`: it has only these members,
     * and `isProxy` always returns false.
     */
    export const types: {
        isPromise(value: unknown): value is Promise<unknown>;
        isDate(value: unknown): value is Date;
        isRegExp(value: unknown): value is RegExp;
        isMap(value: unknown): value is Map<unknown, unknown>;
        isSet(value: unknown): value is Set<unknown>;
        isWeakMap(value: unknown): value is WeakMap<WeakKey, unknown>;
        isWeakSet(value: unknown): value is WeakSet<WeakKey>;
        isArrayBuffer(value: unknown): value is ArrayBuffer;
        isSharedArrayBuffer(value: unknown): value is SharedArrayBuffer;
        isTypedArray(value: unknown): boolean;
        isUint8Array(value: unknown): value is Uint8Array;
        isUint8ClampedArray(value: unknown): value is Uint8ClampedArray;
        isAsyncFunction(value: unknown): boolean;
        isGeneratorFunction(value: unknown): boolean;
        /** `value instanceof Error`. */
        isNativeError(value: unknown): value is Error;
        /** Always false. */
        isProxy(value: unknown): false;
        /** Also true for any bigint or symbol primitive (a bug kept from the implementation). */
        isBoxedPrimitive(value: unknown): boolean;
        isAnyArrayBuffer(value: unknown): value is ArrayBuffer | SharedArrayBuffer;
    };

    /** The module as an object (also the global `util`). */
    const util: {
        format: typeof format;
        formatWithOptions: typeof formatWithOptions;
        inspect: typeof inspect;
        inherits: typeof inherits;
        promisify: typeof promisify;
        aborted: typeof aborted;
        parseEnv: typeof parseEnv;
        callbackify: typeof callbackify;
        deprecate: typeof deprecate;
        debuglog: typeof debuglog;
        debug: typeof debug;
        types: typeof types;
        styleText: typeof styleText;
        stripVTControlCharacters: typeof stripVTControlCharacters;
        isDeepStrictEqual: typeof isDeepStrictEqual;
        isArray: typeof isArray;
        toUSVString: typeof toUSVString;
        parseArgs: typeof parseArgs;
        getCallSites: typeof getCallSites;
        getSystemErrorMap: typeof getSystemErrorMap;
        getSystemErrorName: typeof getSystemErrorName;
        getSystemErrorMessage: typeof getSystemErrorMessage;
        TextDecoder: typeof TextDecoder;
        TextEncoder: typeof TextEncoder;
    };
    export default util;
}

declare module "util" {
    export * from "node:util";
    export { default } from "node:util";
}

declare module "node:util/types" {
    /** `Object.prototype.toString` says `[object Date]`. */
    export function isDate(value: unknown): value is Date;
    export function isRegExp(value: unknown): value is RegExp;
    export function isMap(value: unknown): value is Map<unknown, unknown>;
    export function isSet(value: unknown): value is Set<unknown>;
    export function isWeakMap(value: unknown): value is WeakMap<WeakKey, unknown>;
    export function isWeakSet(value: unknown): value is WeakSet<WeakKey>;
    export function isPromise(value: unknown): value is Promise<unknown>;
    export function isArgumentsObject(value: unknown): value is IArguments;
    export function isArrayBuffer(value: unknown): value is ArrayBuffer;
    export function isSharedArrayBuffer(value: unknown): value is SharedArrayBuffer;
    export function isAnyArrayBuffer(value: unknown): value is ArrayBuffer | SharedArrayBuffer;
    export function isDataView(value: unknown): value is DataView;
    export function isArrayBufferView(value: unknown): value is ArrayBufferView;
    export function isTypedArray(
        value: unknown,
    ): value is
        | Int8Array | Uint8Array | Uint8ClampedArray | Int16Array | Uint16Array | Int32Array | Uint32Array
        | Float16Array | Float32Array | Float64Array | BigInt64Array | BigUint64Array;
    export function isInt8Array(value: unknown): value is Int8Array;
    export function isUint8Array(value: unknown): value is Uint8Array;
    export function isUint8ClampedArray(value: unknown): value is Uint8ClampedArray;
    export function isInt16Array(value: unknown): value is Int16Array;
    export function isUint16Array(value: unknown): value is Uint16Array;
    export function isInt32Array(value: unknown): value is Int32Array;
    export function isUint32Array(value: unknown): value is Uint32Array;
    export function isFloat32Array(value: unknown): value is Float32Array;
    export function isFloat64Array(value: unknown): value is Float64Array;
    export function isBigInt64Array(value: unknown): value is BigInt64Array;
    export function isBigUint64Array(value: unknown): value is BigUint64Array;
    /** `value instanceof Error` (so a non-native Error subclass counts too). */
    export function isNativeError(value: unknown): value is Error;
    export function isBoxedPrimitive(value: unknown): value is Number | String | Boolean | Symbol | BigInt;
    export function isNumberObject(value: unknown): value is Number;
    export function isStringObject(value: unknown): value is String;
    export function isBooleanObject(value: unknown): value is Boolean;
    export function isSymbolObject(value: unknown): value is Symbol;
    export function isBigIntObject(value: unknown): value is BigInt;
    export function isGeneratorObject(value: unknown): value is Generator;
    export function isAsyncFunction(value: unknown): boolean;
    export function isGeneratorFunction(value: unknown): boolean;
    export function isMapIterator(value: unknown): boolean;
    export function isSetIterator(value: unknown): boolean;
    /** Always false: there are no external values in this engine. */
    export function isExternal(value: unknown): false;
    /** Always false: a proxy cannot be told apart from its target here. Do not rely on it. */
    export function isProxy(value: unknown): false;
    /** Always false: a namespace object has no brand a script can read. Do not rely on it. */
    export function isModuleNamespaceObject(value: unknown): false;
    /** True for an object whose constructor is named `KeyObject` (a name check, not a brand check). */
    export function isKeyObject(value: unknown): boolean;
    /** `value instanceof CryptoKey`, false when there is no global CryptoKey. */
    export function isCryptoKey(value: unknown): boolean;

    /** The module as an object. */
    const types: Omit<typeof import("node:util/types"), "default">;
    export default types;
}

declare module "util/types" {
    export * from "node:util/types";
    export { default } from "node:util/types";
}
