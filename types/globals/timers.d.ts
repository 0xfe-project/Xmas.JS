// Global timers: setTimeout, setInterval, setImmediate, clearTimeout, clearInterval,
// queueMicrotask (runtime/js/timers.js, runtime/src/modules/timers.rs).
//
// In Xmas.JS a timer handle is a plain number, as in browsers: there is no Node `Timeout` object,
// so no ref()/unref()/hasRef()/refresh(). Every pending timer keeps the event loop alive.

/**
 * Runs `callback(...args)` once after `delay` milliseconds.
 *
 * `delay` is coerced with `Number(delay) || 0`; a negative delay behaves like `setImmediate`.
 * A callback that throws is reported on stderr ("timer callback threw: ...") and does not stop
 * the loop.
 * @returns a numeric handle for `clearTimeout`.
 */
declare function setTimeout<TArgs extends unknown[]>(
    callback: (...args: TArgs) => void,
    delay?: number,
    ...args: TArgs
): number;

/**
 * Runs `callback(...args)` every `delay` milliseconds until cleared. The next run is scheduled
 * `delay` ms after the previous callback returned.
 * @returns a numeric handle for `clearInterval`.
 */
declare function setInterval<TArgs extends unknown[]>(
    callback: (...args: TArgs) => void,
    delay?: number,
    ...args: TArgs
): number;

/**
 * Runs `callback(...args)` on the next turn of the event loop, before any `setTimeout(fn, 0)`.
 *
 * Xmas.JS has no `clearImmediate`; the returned number can be cancelled with `clearTimeout`.
 * @returns a numeric handle.
 */
declare function setImmediate<TArgs extends unknown[]>(
    callback: (...args: TArgs) => void,
    ...args: TArgs
): number;

/**
 * Cancels a timer made by `setTimeout`, `setInterval` or `setImmediate`. Unknown handles,
 * `null` and `undefined` are ignored.
 */
declare function clearTimeout(handle?: number | null): void;

/** Cancels a timer; the same function as `clearTimeout` under another name. */
declare function clearInterval(handle?: number | null): void;

/** Queues `callback` as a microtask (implemented as `Promise.resolve().then(callback)`). */
declare function queueMicrotask(callback: () => void): void;
