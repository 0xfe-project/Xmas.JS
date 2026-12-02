// node:events — EventEmitter and its static helpers, plus the global Event/EventTarget/CustomEvent
// (runtime/js/events.js).

declare module "node:events" {
    /** Node's EventEmitter (the global `EventEmitter`). Also the default export. */
    export var EventEmitter: typeof globalThis.EventEmitter;
    export type EventEmitter = globalThis.EventEmitter;

    /** The global `Event`. */
    export var Event: typeof globalThis.Event;
    export type Event = globalThis.Event;
    /** The global `EventTarget`. */
    export var EventTarget: typeof globalThis.EventTarget;
    export type EventTarget = globalThis.EventTarget;
    /** The global `CustomEvent`. */
    export var CustomEvent: typeof globalThis.CustomEvent;
    export type CustomEvent<T = any> = globalThis.CustomEvent<T>;

    /** Options for {@link once}. */
    export interface OnceOptions {
        /** Rejects the promise with an `AbortError` (code `ABORT_ERR`) when aborted. */
        signal?: AbortSignal;
    }

    /**
     * Resolves with the arguments of the next `eventName` emit.
     *
     * On an EventEmitter, an `"error"` emitted first rejects the promise. On an EventTarget (an
     * object with `addEventListener` and no `on`), resolves with `[event]`.
     */
    export function once(emitter: EventEmitter, eventName: string | symbol, options?: OnceOptions): Promise<any[]>;
    export function once(emitter: EventTarget, eventName: string, options?: OnceOptions): Promise<[Event]>;

    /**
     * An async iterator over every later `eventName` emit, each yielding the emit's arguments.
     *
     * Emits are queued until read; an `"error"` emit rejects the next read. Stop with `return()`
     * (what `break` in `for await` calls). EventEmitter only; Node's options (`signal`,
     * `close`, `highWaterMark`) are not accepted.
     */
    export function on(emitter: EventEmitter, eventName: string | symbol): AsyncIterableIterator<any[]>;

    /** `emitter.listenerCount(eventName)`. */
    export function listenerCount(emitter: EventEmitter, eventName: string | symbol): number;

    /**
     * `emitter.listeners(eventName)`.
     *
     * An EventTarget has no `listeners` method, so for one this always returns `[]`.
     */
    export function getEventListeners(
        emitter: EventEmitter | EventTarget,
        eventName: string | symbol,
    ): ((...args: any[]) => void)[];

    /**
     * With no targets, sets `EventEmitter.defaultMaxListeners`. Has no effect in Xmas.JS: no
     * listener-leak warning exists, and neither EventEmitter nor EventTarget has a
     * `setMaxListeners` method for the targets to be told.
     */
    export function setMaxListeners(n?: number, ...eventTargets: (EventEmitter | EventTarget)[]): void;

    /**
     * Node's `errorMonitor` symbol. Xmas.JS's `emit("error")` does not call listeners registered
     * under it; they only run if `emit(errorMonitor, ...)` is called directly.
     */
    export const errorMonitor: unique symbol;

    /** What the listener of {@link addAbortListener} receives. */
    export interface AbortListenerEvent {
        readonly type: string;
        readonly target: unknown;
    }

    /**
     * Calls `listener` once when `signal` aborts; if it already has, on a microtask with a plain
     * `{ type: "abort", target: signal }` object. Disposing the result removes the listener.
     */
    export function addAbortListener(
        signal: AbortSignal,
        listener: (event: AbortListenerEvent) => void,
    ): Disposable;

    export default EventEmitter;
}

declare module "events" {
    export * from "node:events";
    export { default } from "node:events";
}
