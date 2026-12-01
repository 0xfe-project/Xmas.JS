// node:diagnostics_channel and diagnostics_channel.
//
// Pure JS: named channels with subscribers that `publish` calls synchronously. Store binding
// (`bindStore`/`runStores`) has no effect, since there is no async context to bind to.

declare module "node:diagnostics_channel" {
    /** A subscriber: called with the published message and the channel's name. */
    export type ChannelListener = (message: unknown, name: string | symbol) => void;

    /** A named channel. `channel(name)` returns the same object for the same name. */
    export interface Channel {
        readonly name: string | symbol;
        /** Whether anything is subscribed. */
        readonly hasSubscribers: boolean;
        /** Adds a subscriber (the same function may be added twice). */
        subscribe(onMessage: ChannelListener): void;
        /** Removes one subscription of `onMessage`; `false` if it was not subscribed. */
        unsubscribe(onMessage: ChannelListener): boolean;
        /** Calls every subscriber synchronously, in subscription order. */
        publish(message: unknown): void;
        /** Does nothing: stores are not supported. */
        bindStore(store: unknown, transform?: (message: unknown) => unknown): void;
        /** Does nothing and returns `false`. */
        unbindStore(store: unknown): boolean;
        /** Calls `fn` with `thisArg` and `args`; no store is entered. */
        runStores<ThisArg, Args extends unknown[], Result>(
            data: unknown,
            fn: (this: ThisArg, ...args: Args) => Result,
            thisArg?: ThisArg,
            ...args: Args
        ): Result;
    }

    export var Channel: {
        prototype: Channel;
        /** Makes a channel that is not registered: prefer `channel(name)`. */
        new (name: string | symbol): Channel;
    };

    /** The five channels a tracing channel publishes on. */
    export interface TracingChannelCollection {
        start: Channel;
        end: Channel;
        asyncStart: Channel;
        asyncEnd: Channel;
        error: Channel;
    }

    /** Handlers for `TracingChannel.subscribe`; any may be omitted. */
    export interface TracingChannelSubscribers {
        start?: ChannelListener;
        end?: ChannelListener;
        asyncStart?: ChannelListener;
        asyncEnd?: ChannelListener;
        error?: ChannelListener;
    }

    /**
     * Five channels, `tracing:<name>:start|end|asyncStart|asyncEnd|error`, published around a
     * traced call. The context object gets `result` or `error` set on it.
     */
    export interface TracingChannel extends TracingChannelCollection {
        /** Whether any of the five channels has a subscriber. */
        readonly hasSubscribers: boolean;
        /** Subscribes each given handler to its channel. */
        subscribe(handlers: TracingChannelSubscribers): void;
        /** Unsubscribes each given handler; `false` if any was not subscribed. */
        unsubscribe(handlers: TracingChannelSubscribers): boolean;
        /** Publishes `start`, calls `fn`, publishes `error` on a throw, then `end`. */
        traceSync<ThisArg, Args extends unknown[], Result>(
            fn: (this: ThisArg, ...args: Args) => Result,
            context?: object,
            thisArg?: ThisArg,
            ...args: Args
        ): Result;
        /**
         * Publishes `start` and `end` around the call, then on settlement `asyncStart` and
         * `asyncEnd` (after `error` on a rejection).
         */
        tracePromise<ThisArg, Args extends unknown[], Result>(
            fn: (this: ThisArg, ...args: Args) => Result | PromiseLike<Result>,
            context?: object,
            thisArg?: ThisArg,
            ...args: Args
        ): Promise<Result>;
        /**
         * Partial: behaves exactly like `traceSync`. `position` is ignored and the callback is not
         * wrapped, so `asyncStart`/`asyncEnd` are never published and a callback error is not seen.
         */
        traceCallback<ThisArg, Args extends unknown[], Result>(
            fn: (this: ThisArg, ...args: Args) => Result,
            position?: number,
            context?: object,
            thisArg?: ThisArg,
            ...args: Args
        ): Result;
    }

    export var TracingChannel: {
        prototype: TracingChannel;
        /** From a name (`tracing:<name>:*` channels) or from five existing channels. */
        new (nameOrChannels: string | TracingChannelCollection): TracingChannel;
    };

    /** The channel named `name`, created on first use. @throws TypeError unless `name` is a string or symbol. */
    export function channel(name: string | symbol): Channel;
    /** Whether the channel `name` exists and has subscribers (does not create it). */
    export function hasSubscribers(name: string | symbol): boolean;
    /** `channel(name).subscribe(onMessage)`. */
    export function subscribe(name: string | symbol, onMessage: ChannelListener): void;
    /** `channel(name).unsubscribe(onMessage)`. */
    export function unsubscribe(name: string | symbol, onMessage: ChannelListener): boolean;
    /** A new `TracingChannel` (a new object each call; the underlying channels are shared). */
    export function tracingChannel(nameOrChannels: string | TracingChannelCollection): TracingChannel;

    /** A plain object holding the seven exports. */
    const diagnostics_channel: Omit<typeof import("node:diagnostics_channel"), "default">;
    export default diagnostics_channel;
}

declare module "diagnostics_channel" {
    export * from "node:diagnostics_channel";
    export { default } from "node:diagnostics_channel";
}
