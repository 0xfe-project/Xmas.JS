// node:async_hooks and async_hooks.
//
// The engine under Xmas.JS has no promise hook, so nothing can observe async resources: hooks never
// fire, every async id is 0, and AsyncLocalStorage only carries a store through synchronous code
// and functions wrapped with `bind()`. A store does NOT survive an `await`, a timer or any other
// callback that was not bound.

declare module "node:async_hooks" {
    /** The callbacks `createHook` takes. None of them is ever called in Xmas.JS. */
    export interface HookCallbacks {
        init?(asyncId: number, type: string, triggerAsyncId: number, resource: object): void;
        before?(asyncId: number): void;
        after?(asyncId: number): void;
        destroy?(asyncId: number): void;
        promiseResolve?(asyncId: number): void;
    }

    /** What `createHook` returns. Enabling it only flips `enabled`; no callback ever fires. */
    export interface AsyncHook {
        enable(): void;
        disable(): void;
        readonly enabled: boolean;
        readonly init: HookCallbacks["init"];
        readonly before: HookCallbacks["before"];
        readonly after: HookCallbacks["after"];
        readonly destroy: HookCallbacks["destroy"];
        readonly promiseResolve: HookCallbacks["promiseResolve"];
    }

    /**
     * Accepted for compatibility only: the hooks are kept but never called, because the engine
     * exposes no promise hook. Unlike Node, `enable()`/`disable()` return `undefined`, not the hook.
     */
    export function createHook(callbacks?: HookCallbacks): AsyncHook;
    /** Always 0. */
    export function executionAsyncId(): number;
    /** Always 0. */
    export function triggerAsyncId(): number;
    /** Always 0 (Node's deprecated alias of `executionAsyncId`). */
    export function currentId(): number;

    /**
     * One store slot per instance, moved by `run`/`enterWith`/`exit`.
     *
     * The store is visible to synchronous code inside `run` and to functions wrapped with
     * `bind()`. It does not follow an `await`, a promise callback or a timer: code that runs after
     * the `run` callback has returned sees whatever is current then (usually `undefined`).
     */
    export interface AsyncLocalStorage<T> {
        /** The current store, or `undefined` outside `run`/`enterWith`, or after `disable()`. */
        getStore(): T | undefined;
        /** Calls `callback` with `store` current, restoring the previous store when it returns or throws. */
        run<R, TArgs extends unknown[]>(store: T, callback: (...args: TArgs) => R, ...args: TArgs): R;
        /** Makes `store` current until a surrounding `run` returns (or forever at top level). */
        enterWith(store: T): void;
        /** Calls `callback` with no store current, restoring the stores afterwards. */
        exit<R, TArgs extends unknown[]>(callback: (...args: TArgs) => R, ...args: TArgs): R;
        /**
         * Clears the stores and makes `getStore()` return `undefined`. Unlike Node, it is
         * permanent: a later `run` or `enterWith` does not re-enable the instance.
         */
        disable(): this;
        /** Wraps `fn` so that it runs with the store that is current now. `this` is not forwarded. */
        bind<Func extends (...args: any[]) => any>(fn: Func): (...args: Parameters<Func>) => ReturnType<Func>;
        /**
         * Broken compared to Node: the returned function ignores its arguments and returns
         * `undefined` (it runs an empty callback under the captured store), so it cannot be used
         * to run code in the captured context. Use `bind()` instead.
         */
        snapshot(): (...args: unknown[]) => undefined;
    }

    export var AsyncLocalStorage: {
        prototype: AsyncLocalStorage<unknown>;
        new <T>(): AsyncLocalStorage<T>;
    };

    /**
     * A shell with Node's method names. No context is captured: `runInAsyncScope` just calls the
     * function, and ids are 0. `options` is stored and otherwise ignored.
     */
    export interface AsyncResource {
        /** `String(type)` as passed to the constructor. */
        readonly type: string;
        /** Calls `fn` with `thisArg` and `args`; no context is restored. */
        runInAsyncScope<This, Result, TArgs extends unknown[]>(
            fn: (this: This, ...args: TArgs) => Result,
            thisArg?: This,
            ...args: TArgs
        ): Result;
        /** Does nothing; returns this resource. */
        emitDestroy(): this;
        /** Always 0. */
        asyncId(): number;
        /** Always 0. */
        triggerAsyncId(): number;
        /** Returns a function that calls `fn` with `thisArg`; no context is captured. */
        bind<Func extends (...args: any[]) => any>(fn: Func, thisArg?: ThisParameterType<Func>): (...args: Parameters<Func>) => ReturnType<Func>;
    }

    export interface AsyncResourceOptions {
        triggerAsyncId?: number | undefined;
        requireManualDestroy?: boolean | undefined;
    }

    export var AsyncResource: {
        prototype: AsyncResource;
        new (type: string, triggerAsyncIdOrOptions?: number | AsyncResourceOptions): AsyncResource;
        /** `fn.bind(thisArg)`; `type` is ignored and no context is captured. */
        bind<Func extends (...args: any[]) => any>(
            fn: Func,
            type?: string,
            thisArg?: ThisParameterType<Func>,
        ): (...args: Parameters<Func>) => ReturnType<Func>;
    };

    /** A plain object holding the six exports. */
    const async_hooks: Omit<typeof import("node:async_hooks"), "default">;
    export default async_hooks;
}

declare module "async_hooks" {
    export * from "node:async_hooks";
    export { default } from "node:async_hooks";
}
