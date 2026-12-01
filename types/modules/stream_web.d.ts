// node:stream/web / stream/web -- the WHATWG streams. The classes that are globals are the same
// objects; the four controller classes are exported here only (they are not on globalThis).

/** The WHATWG streams API (see the globals for what differs from the spec). */
declare module "node:stream/web" {
    /** The global ReadableStream. */
    export var ReadableStream: typeof globalThis.ReadableStream;
    export type ReadableStream<R = unknown> = globalThis.ReadableStream<R>;
    /** The global ReadableStreamDefaultReader. */
    export var ReadableStreamDefaultReader: typeof globalThis.ReadableStreamDefaultReader;
    export type ReadableStreamDefaultReader<R = unknown> = globalThis.ReadableStreamDefaultReader<R>;
    /** The global ReadableStreamBYOBReader. */
    export var ReadableStreamBYOBReader: typeof globalThis.ReadableStreamBYOBReader;
    export type ReadableStreamBYOBReader = globalThis.ReadableStreamBYOBReader;
    /**
     * The controller a default ReadableStream hands its source. Not meant to be constructed:
     * the stream makes one (useful for instanceof).
     */
    export var ReadableStreamDefaultController: {
        prototype: globalThis.ReadableStreamDefaultController;
        new (): globalThis.ReadableStreamDefaultController;
    };
    export type ReadableStreamDefaultController<R = unknown> = globalThis.ReadableStreamDefaultController<R>;
    /**
     * The controller a byte ReadableStream hands its source (byobRequest is always null). Not meant
     * to be constructed: the stream makes one.
     */
    export var ReadableByteStreamController: {
        prototype: globalThis.ReadableByteStreamController;
        new (): globalThis.ReadableByteStreamController;
    };
    export type ReadableByteStreamController = globalThis.ReadableByteStreamController;
    /** The global WritableStream. */
    export var WritableStream: typeof globalThis.WritableStream;
    export type WritableStream<W = unknown> = globalThis.WritableStream<W>;
    /** The global WritableStreamDefaultWriter. */
    export var WritableStreamDefaultWriter: typeof globalThis.WritableStreamDefaultWriter;
    export type WritableStreamDefaultWriter<W = unknown> = globalThis.WritableStreamDefaultWriter<W>;
    /**
     * The controller a WritableStream hands its sink's start(). Not meant to be constructed:
     * the stream makes one.
     */
    export var WritableStreamDefaultController: {
        prototype: globalThis.WritableStreamDefaultController;
        new (): globalThis.WritableStreamDefaultController;
    };
    export type WritableStreamDefaultController = globalThis.WritableStreamDefaultController;
    /** The global TransformStream. */
    export var TransformStream: typeof globalThis.TransformStream;
    export type TransformStream<I = unknown, O = unknown> = globalThis.TransformStream<I, O>;
    /**
     * The controller a TransformStream hands its transformer. Not meant to be constructed:
     * the stream makes one.
     */
    export var TransformStreamDefaultController: {
        prototype: globalThis.TransformStreamDefaultController;
        new (): globalThis.TransformStreamDefaultController;
    };
    export type TransformStreamDefaultController<O = unknown> = globalThis.TransformStreamDefaultController<O>;
    /** The global ByteLengthQueuingStrategy. */
    export var ByteLengthQueuingStrategy: typeof globalThis.ByteLengthQueuingStrategy;
    export type ByteLengthQueuingStrategy = globalThis.ByteLengthQueuingStrategy;
    /** The global CountQueuingStrategy. */
    export var CountQueuingStrategy: typeof globalThis.CountQueuingStrategy;
    export type CountQueuingStrategy = globalThis.CountQueuingStrategy;

    export type UnderlyingSource<R = unknown> = globalThis.UnderlyingSource<R>;
    export type UnderlyingDefaultSource<R = unknown> = globalThis.UnderlyingDefaultSource<R>;
    export type UnderlyingByteSource = globalThis.UnderlyingByteSource;
    export type UnderlyingSink<W = unknown> = globalThis.UnderlyingSink<W>;
    export type Transformer<I = unknown, O = unknown> = globalThis.Transformer<I, O>;
    export type QueuingStrategy<T = unknown> = globalThis.QueuingStrategy<T>;
    export type QueuingStrategyInit = globalThis.QueuingStrategyInit;
    export type QueuingStrategySize<T = unknown> = globalThis.QueuingStrategySize<T>;
    export type ReadableStreamReadResult<T> = globalThis.ReadableStreamReadResult<T>;
    export type ReadableStreamReader<T> = globalThis.ReadableStreamReader<T>;
    export type ReadableStreamController<R> = globalThis.ReadableStreamController<R>;
    export type ReadableStreamGetReaderOptions = globalThis.ReadableStreamGetReaderOptions;
    export type ReadableStreamIteratorOptions = globalThis.ReadableStreamIteratorOptions;
    export type ReadableStreamAsyncIterator<T> = globalThis.ReadableStreamAsyncIterator<T>;
    export type ReadableWritablePair<R = unknown, W = unknown> = globalThis.ReadableWritablePair<R, W>;
    export type StreamPipeOptions = globalThis.StreamPipeOptions;
}

declare module "stream/web" {
    export * from "node:stream/web";
}
