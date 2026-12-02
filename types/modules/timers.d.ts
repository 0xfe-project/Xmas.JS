// node:timers and node:timers/promises (runtime/js/timers.js).
//
// Handles are numbers (see globals/timers.d.ts). There is no clearImmediate, no Timeout/Immediate
// class and no promisified `scheduler.wait` beyond what is declared here.

declare module "node:timers" {
    /** The global `setTimeout`. */
    export var setTimeout: typeof globalThis.setTimeout;
    /** The global `setInterval`. */
    export var setInterval: typeof globalThis.setInterval;
    /** The global `setImmediate`; cancel with `clearTimeout` (there is no `clearImmediate`). */
    export var setImmediate: typeof globalThis.setImmediate;
    /** The global `clearTimeout`. */
    export var clearTimeout: typeof globalThis.clearTimeout;
    /** The global `clearInterval`. */
    export var clearInterval: typeof globalThis.clearInterval;
    /** The global `queueMicrotask`. */
    export var queueMicrotask: typeof globalThis.queueMicrotask;
}

declare module "timers" {
    export * from "node:timers";
}

declare module "node:timers/promises" {
    /** Options for the promise timers. Only `signal` is read; `ref` is ignored. */
    export interface TimerOptions {
        /** Aborting rejects the pending promise with an `AbortError` (code `ABORT_ERR`). */
        signal?: AbortSignal;
    }

    /** Resolves with `value` after `delay` milliseconds (default 0). */
    export function setTimeout<T = void>(delay?: number, value?: T, options?: TimerOptions): Promise<T>;

    /** Resolves with `value` on the next turn of the event loop. */
    export function setImmediate<T = void>(value?: T, options?: TimerOptions): Promise<T>;

    /**
     * An endless async iterator yielding `value` every `delay` milliseconds; it throws an
     * `AbortError` when `options.signal` aborts. The interval is measured from each resume, so a
     * slow consumer is not caught up.
     */
    export function setInterval<T = void>(delay?: number, value?: T, options?: TimerOptions): AsyncGenerator<T, never, undefined>;

    /** The scheduler API subset. */
    export var scheduler: {
        /** Resolves after `delay` milliseconds. */
        wait(delay?: number, options?: TimerOptions): Promise<void>;
        /** Resolves on the next turn of the event loop. */
        yield(): Promise<void>;
    };
}

declare module "timers/promises" {
    export * from "node:timers/promises";
}
