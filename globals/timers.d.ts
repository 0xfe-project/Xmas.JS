// Global timers: setTimeout, setInterval, setImmediate, clearTimeout, clearInterval,
// clearImmediate, queueMicrotask (runtime/js/timers.js, runtime/src/modules/timers.rs).
//
// As in Node, setTimeout and setInterval return a `Timeout` and setImmediate an `Immediate`. A
// pending timer keeps the event loop alive until it fires or is cleared, unless it was unref'd.

/** The handle setTimeout and setInterval return. */
interface XmasTimeout {
    /** Keep the event loop alive while this timer is pending (the default). */
    ref(): this;
    /** Let the process exit even though this timer is pending; it still fires if it is alive. */
    unref(): this;
    /** Whether the timer keeps the event loop alive. */
    hasRef(): boolean;
    /**
     * Start the timer over from now with the same callback and delay. A timeout that already
     * fired is armed again; one that was cleared stays cleared.
     */
    refresh(): this;
    /** The same as `clearTimeout(this)`. */
    close(): this;
    /** The numeric id, which `clearTimeout` also accepts. */
    [Symbol.toPrimitive](): number;
}

/** The handle setImmediate returns. */
interface XmasImmediate {
    ref(): this;
    unref(): this;
    hasRef(): boolean;
    [Symbol.toPrimitive](): number;
}

/**
 * Runs `callback(...args)` once after `delay` milliseconds.
 *
 * As in Node, a `delay` that is not a number in [1, 2^31 - 1] becomes 1. A callback that throws is
 * reported on stderr ("timer callback threw: ...") and does not stop the loop.
 */
declare function setTimeout<TArgs extends unknown[]>(
    callback: (...args: TArgs) => void,
    delay?: number,
    ...args: TArgs
): XmasTimeout;

/**
 * Runs `callback(...args)` every `delay` milliseconds until cleared. The next run is scheduled
 * `delay` ms after the previous callback returned.
 */
declare function setInterval<TArgs extends unknown[]>(
    callback: (...args: TArgs) => void,
    delay?: number,
    ...args: TArgs
): XmasTimeout;

/** Runs `callback(...args)` on the next turn of the event loop, before any `setTimeout(fn, 0)`. */
declare function setImmediate<TArgs extends unknown[]>(
    callback: (...args: TArgs) => void,
    ...args: TArgs
): XmasImmediate;

/**
 * Cancels a timer made by `setTimeout`, `setInterval` or `setImmediate`, given the handle or its
 * number. A cleared timer no longer keeps the event loop alive. Unknown handles, `null` and
 * `undefined` are ignored.
 */
declare function clearTimeout(handle?: XmasTimeout | XmasImmediate | number | null): void;

/** Cancels a timer; the same function as `clearTimeout` under another name. */
declare function clearInterval(handle?: XmasTimeout | XmasImmediate | number | null): void;

/** Cancels a timer; the same function as `clearTimeout` under another name. */
declare function clearImmediate(handle?: XmasTimeout | XmasImmediate | number | null): void;

/** Queues `callback` as a microtask (implemented as `Promise.resolve().then(callback)`). */
declare function queueMicrotask(callback: () => void): void;
