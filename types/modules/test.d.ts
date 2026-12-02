// xmas:test — runtime/js/test.js, installed by src/modules/testing.rs for src/testrun.rs.

/**
 * The test framework of `xmas test`, in the shape of bun:test / Jest: describe/test/it, hooks,
 * expect with Jest's and jest-extended's common matchers, mocks and spies.
 *
 * Only importable in a file run by `xmas test`: the module is installed for test runs and nowhere
 * else, so importing it from `xmas run` or a served app fails to resolve. Under `xmas test` every
 * export (plus `xtest`, `xit`, `xdescribe`) is also a global.
 *
 * Tests run one after another, in the order they were declared; there are no snapshots, no fake
 * timers and no module mocking.
 */
declare module "xmas:test" {
    /** Any function; used as the constraint of mock types. */
    type Procedure = (...args: any[]) => any;

    /**
     * A test or hook body. It may return a promise, or take a `done` callback (when it declares a
     * parameter) and call it, with an error to fail.
     */
    export type TestFn = (() => unknown) | ((done: (error?: unknown) => void) => void);

    /** Per-test options. A number is the timeout. */
    export interface TestOptions {
        /** Milliseconds before the test (or hook) fails with "Test timed out after Nms". */
        timeout?: number;
    }

    /**
     * `test(name, fn, options?)`: declare a test. A missing `fn` makes it a todo.
     */
    export interface Test {
        (name: string, fn?: TestFn, options?: number | TestOptions): void;
        /** Declare it skipped. */
        readonly skip: Test;
        /** Declare it to do (reported, not run). */
        readonly todo: Test;
        /** Run only the tests and suites marked `only` (within this file). */
        readonly only: Test;
        /** The test passes when its body fails, and fails when it passes. */
        readonly failing: Test;
        /** Accepted for compatibility: tests still run one at a time. */
        readonly concurrent: Test;
        /** Accepted for compatibility (tests always run one at a time). */
        readonly serial: Test;
        /** This `test` when `condition` is truthy, else a skipping one. */
        if(condition: unknown): Test;
        /** A skipping `test` when `condition` is truthy. */
        skipIf(condition: unknown): Test;
        /** A todo `test` when `condition` is truthy. */
        todoIf(condition: unknown): Test;
        /**
         * One test per row. An array row is spread into the arguments, any other row is the one
         * argument. The name may use `%s %d %i %f %j %o %p %#` and, for object rows, `$key.path`.
         */
        each<T extends readonly unknown[]>(
            table: Iterable<T> | ArrayLike<T>,
        ): (name: string, fn: (...args: T) => unknown, options?: number | TestOptions) => void;
        each<T>(
            table: Iterable<T> | ArrayLike<T>,
        ): (name: string, fn: (arg: T) => unknown, options?: number | TestOptions) => void;
    }

    /**
     * `describe(name, fn)`: group tests. `fn` runs immediately and synchronously while the file loads;
     * tests declared after an `await` inside it do not land in the group.
     */
    export interface Describe {
        (name: string, fn?: () => void): void;
        readonly skip: Describe;
        readonly todo: Describe;
        readonly only: Describe;
        /** Accepted; has no effect on a suite. */
        readonly failing: Describe;
        /** Accepted for compatibility. */
        readonly concurrent: Describe;
        /** Accepted for compatibility. */
        readonly serial: Describe;
        if(condition: unknown): Describe;
        skipIf(condition: unknown): Describe;
        todoIf(condition: unknown): Describe;
        /** One suite per row; see {@link Test.each}. */
        each<T extends readonly unknown[]>(table: Iterable<T> | ArrayLike<T>): (name: string, fn: (...args: T) => void) => void;
        each<T>(table: Iterable<T> | ArrayLike<T>): (name: string, fn: (arg: T) => void) => void;
    }

    export var describe: Describe;
    export var test: Test;
    /** Same as {@link test}. */
    export var it: Test;

    /** Run once before the first test of this suite that runs; a failure fails every test in it. */
    export function beforeAll(fn: TestFn, options?: number | TestOptions): void;
    /** Run before each test of this suite and the suites in it. */
    export function beforeEach(fn: TestFn, options?: number | TestOptions): void;
    /** Run after each test of this suite and the suites in it; a failure fails that test. */
    export function afterEach(fn: TestFn, options?: number | TestOptions): void;
    /** Run once after this suite's tests, if any of them ran; a failure is reported as a failed "afterAll". */
    export function afterAll(fn: TestFn, options?: number | TestOptions): void;

    /**
     * Set the timeout tests and hooks get when they set none.
     *
     * Only effective from inside a hook or test: the runner applies `xmas test`'s own timeout
     * (`--timeout`, default 5000 ms) after the file has loaded, which replaces a value set at the
     * top level of the file.
     */
    export function setDefaultTimeout(ms: number): void;

    // ---------- mocks ----------

    /** One recorded outcome of a mock call. */
    export type MockResult<R> = { type: "return"; value: R } | { type: "throw"; value: unknown };

    /** What a mock has recorded. `mockClear()` empties every array. */
    export interface MockState<F extends Procedure> {
        calls: Parameters<F>[];
        results: MockResult<ReturnType<F>>[];
        /** `this` of each call. */
        contexts: ThisParameterType<F>[];
        /** `this` of each call (same as `contexts`). */
        instances: ThisParameterType<F>[];
        /** A counter shared by every mock, so calls of different mocks can be ordered. */
        invocationCallOrder: number[];
        readonly lastCall: Parameters<F> | undefined;
    }

    /** A mock function: calls through to its implementation (if any) and records each call. */
    export interface Mock<F extends Procedure = Procedure> {
        (...args: Parameters<F>): ReturnType<F>;
        mock: MockState<F>;
        mockImplementation(fn: F): this;
        mockImplementationOnce(fn: F): this;
        mockReturnValue(value: ReturnType<F>): this;
        mockReturnValueOnce(value: ReturnType<F>): this;
        mockResolvedValue(value: Awaited<ReturnType<F>>): this;
        mockResolvedValueOnce(value: Awaited<ReturnType<F>>): this;
        mockRejectedValue(value: unknown): this;
        mockRejectedValueOnce(value: unknown): this;
        mockReturnThis(): this;
        getMockImplementation(): F | undefined;
        mockName(name: string): this;
        getMockName(): string;
        /** Forget recorded calls. */
        mockClear(): this;
        /** Forget calls, the implementation and queued once-implementations (it then returns `undefined`). */
        mockReset(): this;
        /** `mockReset()`, and for a spy put the original method back. */
        mockRestore(): this;
    }

    /** The method names of `T`. */
    export type FunctionKeys<T> = { [K in keyof T]-?: T[K] extends Procedure ? K : never }[keyof T];

    /**
     * Replace `object[method]` with a mock that calls the original, and answer it. Throws when the
     * property is not a function. Getters/setters cannot be spied on.
     */
    export function spyOn<T extends object, K extends FunctionKeys<T>>(
        object: T,
        method: K,
    ): T[K] extends Procedure ? Mock<T[K]> : never;

    /** `mock(impl?)` makes a mock function; the methods act on every mock made so far. */
    export interface MockFactory {
        <F extends Procedure = (...args: unknown[]) => unknown>(implementation?: F): Mock<F>;
        clearAllMocks(): void;
        resetAllMocks(): void;
        /** `mockRestore()` on every mock. */
        restore(): void;
        restoreAllMocks(): void;
    }

    export var mock: MockFactory;

    /** The `jest` / `vi` object: the mock functions only (no fake timers, no module mocks). */
    export interface JestLike {
        fn<F extends Procedure = (...args: unknown[]) => unknown>(implementation?: F): Mock<F>;
        spyOn: typeof spyOn;
        isMockFunction(value: unknown): value is Mock;
        clearAllMocks(): void;
        resetAllMocks(): void;
        restoreAllMocks(): void;
    }

    export var jest: JestLike;
    /** The same object as {@link jest}. */
    export var vi: JestLike;

    // ---------- expect ----------

    /** A value that matches by rule inside equality checks (`expect.any(Number)`, ...). */
    export interface AsymmetricMatcher {
        asymmetricMatch(other: unknown): boolean;
        toString(): string;
    }

    export interface AsymmetricMatchers {
        /** A value of this type: a primitive for String/Number/Boolean/BigInt/Symbol/Function, else `instanceof`. */
        any(constructor: Function): AsymmetricMatcher;
        /** Anything but `null` and `undefined`. */
        anything(): AsymmetricMatcher;
        /** An object with at least these properties (compared with `toEqual`). */
        objectContaining(object: object): AsymmetricMatcher;
        /** An array containing each of these (compared with `toEqual`). */
        arrayContaining(items: readonly unknown[]): AsymmetricMatcher;
        stringContaining(text: string): AsymmetricMatcher;
        /** A string matching the RegExp, or containing the string. */
        stringMatching(pattern: string | RegExp): AsymmetricMatcher;
    }

    /** What a custom matcher answers. `message` is used for the failure text (also when negated). */
    export interface MatcherResult {
        pass: boolean;
        message?: () => string;
    }

    /** `this` inside a custom matcher. */
    export interface MatcherContext {
        /** Deep equality as `toEqual` does it. */
        equals(a: unknown, b: unknown): boolean;
        utils: {
            printReceived(value: unknown): string;
            printExpected(value: unknown): string;
        };
    }

    /**
     * The matchers. `R` is `void` for a plain `expect(x)` and `Promise<void>` after `.resolves` /
     * `.rejects`. Custom matchers added with `expect.extend` exist at run time; declare them by
     * merging into this interface.
     */
    export interface Matchers<R> {
        /** Negate the next matcher. */
        readonly not: Matchers<R>;
        /** Await the value (calling it first if it is a function) and match what it resolves to. */
        readonly resolves: Matchers<Promise<void>>;
        /** Await the value (calling it first if it is a function) and match what it rejects with. */
        readonly rejects: Matchers<Promise<void>>;

        /** `Object.is`. */
        toBe(expected: unknown): R;
        /** Deep equality; `undefined` properties are ignored. */
        toEqual(expected: unknown): R;
        /** Deep equality that also compares prototypes, `undefined` properties and array holes. */
        toStrictEqual(expected: unknown): R;
        toBeTruthy(): R;
        toBeFalsy(): R;
        toBeTrue(): R;
        toBeFalse(): R;
        toBeNull(): R;
        toBeUndefined(): R;
        toBeDefined(): R;
        toBeNaN(): R;
        /** `null` or `undefined`. */
        toBeNil(): R;
        toBeGreaterThan(expected: number | bigint): R;
        toBeGreaterThanOrEqual(expected: number | bigint): R;
        toBeLessThan(expected: number | bigint): R;
        toBeLessThanOrEqual(expected: number | bigint): R;
        /** `|received - expected| < 10^-digits / 2`; `digits` defaults to 2. */
        toBeCloseTo(expected: number, digits?: number): R;
        toBeInteger(): R;
        toBeFinite(): R;
        toBePositive(): R;
        toBeNegative(): R;
        toBeNumber(): R;
        toBeString(): R;
        toBeBoolean(): R;
        toBeFunction(): R;
        /** A non-null `typeof "object"`. */
        toBeObject(): R;
        toBeArray(): R;
        toBeSymbol(): R;
        toBeDate(): R;
        /** `""`, or an object whose `length` or `size` is 0, or with no own keys. */
        toBeEmpty(): R;
        toBeInstanceOf(constructor: Function): R;
        /** `typeof`, except that `null` is `"null"` here. */
        toBeTypeOf(type: "string" | "number" | "bigint" | "boolean" | "symbol" | "undefined" | "object" | "function" | "null"): R;
        /** Equal (`toEqual`) to one of these. */
        toBeOneOf(candidates: Iterable<unknown>): R;
        toSatisfy(predicate: (value: any) => unknown): R;
        /** A string containing it, or an iterable/array-like with an item `===` to it. */
        toContain(item: unknown): R;
        /** An iterable/array-like with an item equal (`toEqual`) to it. */
        toContainEqual(item: unknown): R;
        toHaveLength(length: number): R;
        /** A property at this path (`"a.b[0]"` or `["a", "b", 0]`), optionally equal to `value`. */
        toHaveProperty(path: string | readonly (string | number)[], value?: unknown): R;
        /** A string matching the RegExp, or containing the string. */
        toMatch(expected: string | RegExp): R;
        /** An object containing this subset, recursively. */
        toMatchObject(expected: object): R;
        toStartWith(prefix: string): R;
        toEndWith(suffix: string): R;
        /** A string containing it. */
        toInclude(text: string): R;
        /**
         * The received function throws; with an argument, an error whose message contains the
         * string, matches the RegExp, equals the Error's message, is an instance of the class, or
         * matches the asymmetric matcher. After `.rejects` it checks the rejection.
         */
        toThrow(expected?: string | RegExp | Error | Function | AsymmetricMatcher): R;
        toThrowError(expected?: string | RegExp | Error | Function | AsymmetricMatcher): R;

        /** The received value must be a mock or spy for these; anything else throws. */
        toHaveBeenCalled(): R;
        toHaveBeenCalledTimes(times: number): R;
        toHaveBeenCalledWith(...args: unknown[]): R;
        toHaveBeenLastCalledWith(...args: unknown[]): R;
        /** `n` counts from 1. */
        toHaveBeenNthCalledWith(n: number, ...args: unknown[]): R;
        toHaveReturned(): R;
        toHaveReturnedTimes(times: number): R;
        toHaveReturnedWith(value: unknown): R;
        toBeCalled(): R;
        toBeCalledTimes(times: number): R;
        toBeCalledWith(...args: unknown[]): R;
        lastCalledWith(...args: unknown[]): R;
        nthCalledWith(n: number, ...args: unknown[]): R;
        toReturn(): R;
        toReturnWith(value: unknown): R;
    }

    /** `expect(value)` and its static helpers. */
    export interface Expect extends AsymmetricMatchers {
        (actual: unknown): Matchers<void>;
        /** The asymmetric matchers, negated. */
        not: AsymmetricMatchers;
        /** Add matchers. Each receives the received value and the matcher's arguments. */
        extend(matchers: Record<string, (this: MatcherContext, received: any, ...args: any[]) => MatcherResult>): void;
        /** Fail the current test unless exactly `count` assertions ran in it. */
        assertions(count: number): void;
        /** Fail the current test if no assertion ran in it. */
        hasAssertions(): void;
        /** Fail now. */
        fail(message?: string): never;
    }

    export var expect: Expect;
}
