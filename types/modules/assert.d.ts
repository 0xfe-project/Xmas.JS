// node:assert and node:assert/strict (runtime/js/assert.js).
//
// Both names are the same object: `assert/strict` does NOT switch equal/deepEqual/notEqual/
// notDeepEqual to their strict forms. Call strictEqual / deepStrictEqual explicitly.

declare module "node:assert" {
    /** What `new AssertionError(options)` accepts. */
    export interface AssertionErrorOptions {
        /** The message; defaults to `"Failed"`. */
        message?: string;
        actual?: unknown;
        expected?: unknown;
        operator?: string;
        /** Frames above this function are cut from the stack, when the engine supports it. */
        stackStartFn?: Function;
        /** Recorded as `generatedMessage` (Node sets this itself; here it is taken as given). */
        generatedMessage?: boolean;
    }

    /** The error every failed assertion throws. `code` is `"ERR_ASSERTION"`. */
    export class AssertionError extends Error {
        constructor(options?: AssertionErrorOptions);
        name: "AssertionError";
        code: "ERR_ASSERTION";
        actual: unknown;
        expected: unknown;
        operator: string | undefined;
        /** True when the message was written by assert rather than passed in. */
        generatedMessage: boolean;
    }

    /**
     * What `throws` / `rejects` check the error against: a constructor (`instanceof`), a RegExp
     * (tested against the message), an object (each own key compared with `===`, so nested
     * objects and RegExp values are not matched structurally), or a validation function (passes
     * unless it returns `false`).
     */
    export type AssertPredicate =
        | RegExp
        | (abstract new (...args: any[]) => unknown)
        | ((thrown: unknown) => unknown)
        | object;

    /** Throws an AssertionError unless `value` is truthy. A message that is an Error is still wrapped. */
    export function ok(value: unknown, message?: string | Error): asserts value;
    /** Always throws an AssertionError with `message` (default `"undefined fail undefined"`). Only the one-argument form exists. */
    export function fail(message?: string | Error): never;
    /** `actual == expected`, loosely, in both `assert` and `assert/strict`. */
    export function equal(actual: unknown, expected: unknown, message?: string | Error): void;
    /** `actual != expected`, loosely, in both `assert` and `assert/strict`. */
    export function notEqual(actual: unknown, expected: unknown, message?: string | Error): void;
    /** `Object.is(actual, expected)`. */
    export function strictEqual<T>(actual: unknown, expected: T, message?: string | Error): asserts actual is T;
    /** `!Object.is(actual, expected)`. */
    export function notStrictEqual(actual: unknown, expected: unknown, message?: string | Error): void;
    /**
     * Loose structural equality: own enumerable keys compared with `==`, prototypes ignored.
     * Map/Set contents are not compared (they have no enumerable keys).
     */
    export function deepEqual(actual: unknown, expected: unknown, message?: string | Error): void;
    /** The negation of `deepEqual`. */
    export function notDeepEqual(actual: unknown, expected: unknown, message?: string | Error): void;
    /** `util.isDeepStrictEqual(actual, expected)`. */
    export function deepStrictEqual<T>(actual: unknown, expected: T, message?: string | Error): asserts actual is T;
    /** The negation of `deepStrictEqual`. */
    export function notDeepStrictEqual(actual: unknown, expected: unknown, message?: string | Error): void;
    /**
     * Calls `fn` and requires it to throw (matching `expected` if given).
     * `throws(fn, "message")` with no `expected` throws TypeError when `fn` throws.
     */
    export function throws(fn: () => unknown, expected?: AssertPredicate, message?: string | Error): void;
    /** Calls `fn` and fails if it throws. `expected` is accepted and ignored: any throw fails. */
    export function doesNotThrow(fn: () => unknown, expected?: AssertPredicate | string, message?: string | Error): void;
    /** Awaits `fn()` (or the promise) and requires it to reject (matching `expected` if given). */
    export function rejects(
        fn: (() => PromiseLike<unknown>) | PromiseLike<unknown>,
        expected?: AssertPredicate,
        message?: string | Error,
    ): Promise<void>;
    /** Awaits `fn()` (or the promise) and fails if it rejects. `expected` is ignored. */
    export function doesNotReject(
        fn: (() => PromiseLike<unknown>) | PromiseLike<unknown>,
        expected?: AssertPredicate | string,
        message?: string | Error,
    ): Promise<void>;
    /**
     * `String(value)` must match `pattern`. Xmas.JS also accepts a string pattern (substring test)
     * and a non-string value (stringified), where Node throws.
     */
    export function match(value: unknown, pattern: RegExp | string, message?: string | Error): void;
    /** The negation of `match`. */
    export function doesNotMatch(value: unknown, pattern: RegExp | string, message?: string | Error): void;
    /** Throws `value` if it is an Error, an AssertionError if it is any other truthy value. */
    export function ifError(value: unknown): asserts value is null | undefined;

    /** The assert function: `assert(value, message)` is `assert.ok(value, message)`. */
    export interface Assert {
        (value: unknown, message?: string | Error): asserts value;
        ok: typeof ok;
        fail: typeof fail;
        equal: typeof equal;
        notEqual: typeof notEqual;
        strictEqual: typeof strictEqual;
        notStrictEqual: typeof notStrictEqual;
        deepEqual: typeof deepEqual;
        notDeepEqual: typeof notDeepEqual;
        deepStrictEqual: typeof deepStrictEqual;
        notDeepStrictEqual: typeof notDeepStrictEqual;
        throws: typeof throws;
        doesNotThrow: typeof doesNotThrow;
        rejects: typeof rejects;
        doesNotReject: typeof doesNotReject;
        match: typeof match;
        doesNotMatch: typeof doesNotMatch;
        ifError: typeof ifError;
        AssertionError: typeof AssertionError;
        /** The same function (not a strict-mode variant). */
        strict: Assert;
        /** The same function. */
        assert: Assert;
    }

    /** The same assert function as the default export (not a strict-mode variant). */
    export const strict: Assert;

    /** The callable assert, with every method attached. */
    const assert: Assert;
    export default assert;
}

declare module "assert" {
    export * from "node:assert";
    export { default } from "node:assert";
}

/** Identical to `node:assert`: equal/deepEqual stay loose here. */
declare module "node:assert/strict" {
    export * from "node:assert";
    export { default } from "node:assert";
}

declare module "assert/strict" {
    export * from "node:assert";
    export { default } from "node:assert";
}
