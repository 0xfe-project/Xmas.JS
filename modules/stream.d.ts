// node:stream and node:stream/promises, as runtime/js/stream.js builds them.
//
// The classes are a compact re-implementation of Node's, with the buffer held natively. What is
// implemented is the option-callback form (`new Readable({ read() {} })`, `new Writable({ write })`,
// `new Transform({ transform, flush })`): overriding `_read`/`_write`/`_transform`/`_flush` in a
// subclass is NOT picked up. Missing next to Node: Writable#destroy,
// readableHighWaterMark & co, the iterator helpers (map, filter, ...), Readable.toWeb/fromWeb,
// compose, addAbortSignal, and Duplex.from. `duplex instanceof Writable` is false.

declare module "node:stream" {
    import { EventEmitter } from "node:events";

    /** A chunk: a Buffer (or string) for a byte stream, any value in object mode. */
    export type Chunk = any;

    /** What `pipe` writes into: anything with `write`, `end` and `removeListener`. */
    export interface PipeDestination {
        write(chunk: Chunk): unknown;
        end(): unknown;
        removeListener(event: "drain", listener: () => void): unknown;
    }

    export interface ReadableOptions {
        /** Values instead of bytes; `size` counts one per value. */
        objectMode?: boolean;
        /** Same as `objectMode` for the readable side. */
        readableObjectMode?: boolean;
        /** Buffered size at which `push` returns false. Default 16384 (also in object mode). */
        highWaterMark?: number;
        /** Called (with `this` the stream) when more data is wanted; call `this.push(...)`. */
        read?(this: Readable, size: number): void;
        /** Called by `destroy(error)` to release resources; invoke `callback(error)`. */
        destroy?(this: Readable, error: Error | null, callback: (error?: Error | null) => void): void;
    }

    export interface WritableOptions {
        objectMode?: boolean;
        /** Same as `objectMode` for the writable side. */
        writableObjectMode?: boolean;
        /** Pending size at which `write` returns false. Default 16384. */
        highWaterMark?: number;
        /**
         * Consumes one chunk (with `this` the stream). `encoding` is always `'buffer'`; strings
         * reach it as Buffers. Call `callback` (with an error to fail) when done.
         */
        write?(this: Writable, chunk: Chunk, encoding: string, callback: (error?: Error | null) => void): void;
        /** Called once after `end()` and every pending write; `'finish'` follows its callback. */
        final?(this: Writable, callback: (error?: Error | null) => void): void;
    }

    export interface DuplexOptions extends ReadableOptions {
        writableObjectMode?: boolean;
        write?(this: Duplex, chunk: Chunk, encoding: string, callback: (error?: Error | null) => void): void;
        final?(this: Duplex, callback: (error?: Error | null) => void): void;
    }

    export interface TransformOptions extends ReadableOptions {
        writableObjectMode?: boolean;
        /** Turns one written chunk into output: `callback(null, out)` pushes `out`. Default: identity. */
        transform?(this: Transform, chunk: Chunk, encoding: string, callback: (error?: Error | null, data?: Chunk) => void): void;
        /** Called after the last chunk; a value given to the callback is pushed before the end. */
        flush?(this: Transform, callback: (error?: Error | null, data?: Chunk) => void): void;
        /**
         * Replaces the built-in end-of-input handling: when given, `flush` is NOT called and the
         * readable side is not ended for you (call `this.push(null)` yourself).
         */
        final?(this: Transform, callback: (error?: Error | null) => void): void;
    }

    /** The base class: an EventEmitter whose `pipe` does nothing but return the destination. */
    export class Stream extends EventEmitter {
        constructor();
        pipe<T extends PipeDestination>(destination: T, options?: { end?: boolean }): T;
    }

    /**
     * A readable stream. Events: `'data'` (chunk), `'readable'`, `'end'`, `'close'`, `'error'`.
     * Adding a `'data'` listener starts the flow. Async-iterable; `return()` on the iterator
     * destroys the stream.
     */
    export class Readable extends Stream implements AsyncIterable<Chunk> {
        constructor(options?: ReadableOptions);
        /**
         * A Readable over an iterable or async iterable; object mode unless the options say otherwise.
         */
        static from(iterable: Iterable<Chunk> | AsyncIterable<Chunk>, options?: ReadableOptions): Readable;
        objectMode: boolean;
        highWaterMark: number;
        /** True until the stream ends or is destroyed. */
        readable: boolean;
        /** True once `destroy()` has been called. */
        destroyed: boolean;
        /** True once `'end'` was emitted. */
        readableEnded: boolean;
        /** `null` until a mode is chosen, then whether data is flowing. */
        readableFlowing: boolean | null;
        /** Encoding configured via `setEncoding()`, or `null` for raw bytes. */
        readonly readableEncoding: string | null;
        /** True once any data has been read or emitted. */
        readonly readableDidRead: boolean;
        /** Decodes incoming byte chunks as strings using `encoding`. */
        setEncoding(encoding: BufferEncoding): this;
        /** Queues a chunk; `null` ends the stream. Returns false once over the high-water mark. */
        push(chunk: Chunk | null): boolean;
        /** Puts a chunk back at the front of the queue. */
        unshift(chunk: Chunk): void;
        /** Buffered size. A method here, not Node's property. */
        readableLength(): number;
        /** Takes `size` bytes (or the next chunk / value) from the queue, or `null` if empty. */
        read(size?: number): Chunk | null;
        resume(): this;
        pause(): this;
        isPaused(): boolean;
        /** Writes every chunk into `destination`, pausing on backpressure; `end: false` keeps it open. */
        pipe<T extends PipeDestination>(destination: T, options?: { end?: boolean }): T;
        /** Stops the stream; an error is emitted as `'error'`, then `'close'`. */
        destroy(error?: Error): this;
        /** Collects every remaining chunk. */
        toArray(): Promise<Chunk[]>;
        [Symbol.asyncIterator](): AsyncIterator<Chunk, undefined> & AsyncIterable<Chunk>;
    }

    /**
     * A writable stream. Events: `'drain'`, `'finish'`, `'close'`, `'error'`. There is no
     * `destroy` or `setDefaultEncoding`.
     */
    export class Writable extends Stream {
        constructor(options?: WritableOptions);
        objectMode: boolean;
        highWaterMark: number;
        writable: boolean;
        writableEnded: boolean;
        writableFinished: boolean;
        readonly writableCorked: number;
        cork(): void;
        uncork(): void;
        /** Queues a chunk; returns false once the pending size reaches the high-water mark. */
        write(chunk: Chunk, callback?: (error?: Error | null) => void): boolean;
        write(chunk: Chunk, encoding?: string, callback?: (error?: Error | null) => void): boolean;
        /** Writes an optional last chunk and seals the stream; `callback` runs on `'finish'`. */
        end(callback?: () => void): this;
        end(chunk: Chunk, callback?: () => void): this;
        end(chunk: Chunk, encoding?: string, callback?: () => void): this;
    }

    /** Readable and writable at once (it extends Readable and carries Writable's methods). */
    export class Duplex extends Readable {
        constructor(options?: DuplexOptions);
        writable: boolean;
        writableEnded: boolean;
        writableFinished: boolean;
        readonly writableCorked: number;
        cork(): void;
        uncork(): void;
        write(chunk: Chunk, callback?: (error?: Error | null) => void): boolean;
        write(chunk: Chunk, encoding?: string, callback?: (error?: Error | null) => void): boolean;
        end(callback?: () => void): this;
        end(chunk: Chunk, callback?: () => void): this;
        end(chunk: Chunk, encoding?: string, callback?: () => void): this;
    }

    /** A Duplex whose output is computed from its input by `transform` (and `flush`). */
    export class Transform extends Duplex {
        constructor(options?: TransformOptions);
    }

    /** A Transform that passes every chunk through unchanged. */
    export class PassThrough extends Transform {
        constructor(options?: TransformOptions);
    }

    /** Callback form shared by `pipeline` and `finished`. */
    export type StreamCallback = (error: Error | null) => void;

    /**
     * Settles when `stream` emits `'end'` or `'finish'` (or already has), or fails on `'error'`.
     * No options are taken. With a callback, returns undefined.
     */
    export function finished(stream: Stream): Promise<void>;
    export function finished(stream: Stream, callback: StreamCallback): void;

    /**
     * Pipes each stream into the next (`a.pipe(b)`), and settles when the last one finishes (or
     * ends, if it is only readable). An error in any of them destroys all of them. Takes streams
     * only -- not generators or iterables -- spread out or as one array.
     */
    export function pipeline(streams: ReadonlyArray<Stream>): Promise<void>;
    export function pipeline(streams: ReadonlyArray<Stream>, callback: StreamCallback): void;
    export function pipeline(...streams: Stream[]): Promise<void>;
    export function pipeline(...args: [...streams: Stream[], callback: StreamCallback]): void;

    /** 16 in object mode, 65536 otherwise. (The constructors default to 16384 regardless.) */
    export function getDefaultHighWaterMark(objectMode: boolean): number;

    /** `pipeline` and `finished` (the promise forms). */
    export const promises: typeof import("node:stream/promises");

    export function isDisturbed(stream: unknown): boolean;
    export function isErrored(stream: unknown): boolean;
    export function isReadable(stream: unknown): boolean;

    const stream: typeof import("node:stream");
    export default stream;
}

declare module "stream" {
    export * from "node:stream";
    export { default } from "node:stream";
}

declare module "node:stream/promises" {
    import type { Stream } from "node:stream";
    /** Same as `stream.finished`: resolves on `'end'`/`'finish'`, rejects on `'error'`. */
    export function finished(stream: Stream): Promise<void>;
    /** Same as `stream.pipeline`: streams spread out or as one array. */
    export function pipeline(streams: ReadonlyArray<Stream>): Promise<void>;
    export function pipeline(...streams: Stream[]): Promise<void>;
}

declare module "stream/promises" {
    export * from "node:stream/promises";
}

/** The `node:stream` module object, also installed as a global by the runtime. */
declare var stream: typeof import("node:stream");
