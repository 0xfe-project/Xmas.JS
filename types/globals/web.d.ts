// Shapes and names follow TypeScript's lib.dom.d.ts (Apache-2.0, Microsoft), trimmed to what Xmas.JS implements.
//
// The WHATWG / Web globals of Xmas.JS: fetch and its classes, Blob/File/FormData, URL,
// TextEncoder/TextDecoder, AbortController/AbortSignal, Event/EventTarget/CustomEvent,
// DOMException, structuredClone, atob/btoa and the WHATWG streams.
//
// Only names that really sit on globalThis get a `declare var` / `declare function` here. Types the
// runtime only hands out (stream controllers, iterators, option bags) are interfaces and aliases;
// node:stream/web exports the controller classes as values.

// ---------------------------------------------------------------------------------------------
// Buffers
// ---------------------------------------------------------------------------------------------

/** Bytes a web API reads: an ArrayBuffer or a view onto one. */
type BufferSource = ArrayBufferView<ArrayBuffer> | ArrayBuffer;
/** Like {@link BufferSource}, but a SharedArrayBuffer (or a view onto one) is accepted too. */
type AllowSharedBufferSource = ArrayBufferLike | ArrayBufferView<ArrayBufferLike>;

// ---------------------------------------------------------------------------------------------
// DOMException
// ---------------------------------------------------------------------------------------------

/**
 * The web's error class. `name` is whatever the constructor was given; `code` is the legacy
 * webidl number for that name (0 for names without one).
 */
interface DOMException extends Error {
    /** The legacy numeric code for `name` (e.g. 20 for "AbortError"), or 0. */
    readonly code: number;
    readonly message: string;
    readonly name: string;
    readonly INDEX_SIZE_ERR: 1;
    readonly DOMSTRING_SIZE_ERR: 2;
    readonly HIERARCHY_REQUEST_ERR: 3;
    readonly WRONG_DOCUMENT_ERR: 4;
    readonly INVALID_CHARACTER_ERR: 5;
    readonly NO_DATA_ALLOWED_ERR: 6;
    readonly NO_MODIFICATION_ALLOWED_ERR: 7;
    readonly NOT_FOUND_ERR: 8;
    readonly NOT_SUPPORTED_ERR: 9;
    readonly INUSE_ATTRIBUTE_ERR: 10;
    readonly INVALID_STATE_ERR: 11;
    readonly SYNTAX_ERR: 12;
    readonly INVALID_MODIFICATION_ERR: 13;
    readonly NAMESPACE_ERR: 14;
    readonly INVALID_ACCESS_ERR: 15;
    readonly VALIDATION_ERR: 16;
    readonly TYPE_MISMATCH_ERR: 17;
    readonly SECURITY_ERR: 18;
    readonly NETWORK_ERR: 19;
    readonly ABORT_ERR: 20;
    readonly URL_MISMATCH_ERR: 21;
    readonly QUOTA_EXCEEDED_ERR: 22;
    readonly TIMEOUT_ERR: 23;
    readonly INVALID_NODE_TYPE_ERR: 24;
    readonly DATA_CLONE_ERR: 25;
}

/** The web's error class, a subclass of Error. */
declare var DOMException: {
    prototype: DOMException;
    /**
     * @param message Defaults to "".
     * @param name Defaults to "Error". Only a string: Node's `{ name, cause }` options object is
     * not understood (it would be stringified).
     */
    new (message?: string, name?: string): DOMException;
    readonly INDEX_SIZE_ERR: 1;
    readonly DOMSTRING_SIZE_ERR: 2;
    readonly HIERARCHY_REQUEST_ERR: 3;
    readonly WRONG_DOCUMENT_ERR: 4;
    readonly INVALID_CHARACTER_ERR: 5;
    readonly NO_DATA_ALLOWED_ERR: 6;
    readonly NO_MODIFICATION_ALLOWED_ERR: 7;
    readonly NOT_FOUND_ERR: 8;
    readonly NOT_SUPPORTED_ERR: 9;
    readonly INUSE_ATTRIBUTE_ERR: 10;
    readonly INVALID_STATE_ERR: 11;
    readonly SYNTAX_ERR: 12;
    readonly INVALID_MODIFICATION_ERR: 13;
    readonly NAMESPACE_ERR: 14;
    readonly INVALID_ACCESS_ERR: 15;
    readonly VALIDATION_ERR: 16;
    readonly TYPE_MISMATCH_ERR: 17;
    readonly SECURITY_ERR: 18;
    readonly NETWORK_ERR: 19;
    readonly ABORT_ERR: 20;
    readonly URL_MISMATCH_ERR: 21;
    readonly QUOTA_EXCEEDED_ERR: 22;
    readonly TIMEOUT_ERR: 23;
    readonly INVALID_NODE_TYPE_ERR: 24;
    readonly DATA_CLONE_ERR: 25;
};

/** The DOMException subclass named "QuotaExceededError". Nothing in Xmas.JS throws one yet. */
interface QuotaExceededError extends DOMException {
    /** Always null: the spec's `requested` option is not implemented. */
    readonly requested: null;
    /** Always null: the spec's `quota` option is not implemented. */
    readonly quota: null;
}

/** A DOMException whose name is "QuotaExceededError" (code 22). */
declare var QuotaExceededError: {
    prototype: QuotaExceededError;
    /** Only a message; the spec's `{ quota, requested }` options are not taken. */
    new (message?: string): QuotaExceededError;
};

// ---------------------------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------------------------

interface EventInit {
    bubbles?: boolean;
    cancelable?: boolean;
    composed?: boolean;
}

/**
 * An event, as dispatched by {@link EventTarget}. There is no tree: dispatch only ever reaches the
 * target itself, so `bubbles`/`composed` are recorded but have no effect.
 */
interface Event {
    readonly type: string;
    readonly bubbles: boolean;
    readonly cancelable: boolean;
    readonly composed: boolean;
    /** The target during and after dispatch, null before. */
    readonly target: EventTarget | null;
    /** The target during dispatch, null otherwise. */
    readonly currentTarget: EventTarget | null;
    readonly defaultPrevented: boolean;
    /** 2 (at target) during dispatch, 0 otherwise. */
    readonly eventPhase: number;
    /** Always false. */
    readonly isTrusted: boolean;
    /** Milliseconds, from the runtime's monotonic clock. */
    readonly timeStamp: number;
    /** Sets `defaultPrevented` if the event is cancelable. */
    preventDefault(): void;
    /** Recorded; with no propagation path it changes nothing. */
    stopPropagation(): void;
    /** Skips the remaining listeners on the current target. */
    stopImmediatePropagation(): void;
    /** `[currentTarget]` during dispatch, `[]` otherwise. */
    composedPath(): EventTarget[];
}

/** A plain event. */
declare var Event: {
    prototype: Event;
    new (type: string, eventInitDict?: EventInit): Event;
};

interface CustomEventInit<T = unknown> extends EventInit {
    detail?: T;
}

/** An event that carries a `detail` payload. */
interface CustomEvent<T = unknown> extends Event {
    /** The `detail` given at construction, or null. */
    readonly detail: T;
}

/** An event that carries a `detail` payload (null when none was given). */
declare var CustomEvent: {
    prototype: CustomEvent;
    new <T = unknown>(type: string, eventInitDict?: CustomEventInit<T>): CustomEvent<T>;
};

interface MessageEventInit<T = any> extends EventInit {
    data?: T;
    origin?: string;
}

/** A message, as a Worker and a worker's global scope receive it. */
interface MessageEvent<T = any> extends Event {
    /** The message: a structured clone of what was posted. */
    readonly data: T;
    readonly origin: string;
    readonly lastEventId: string;
    readonly source: null;
    readonly ports: readonly never[];
}

declare var MessageEvent: {
    prototype: MessageEvent;
    new <T = any>(type: string, eventInitDict?: MessageEventInit<T>): MessageEvent<T>;
};

interface ErrorEventInit extends EventInit {
    message?: string;
    filename?: string;
    lineno?: number;
    colno?: number;
    error?: any;
}

/** An error a worker did not catch, as its parent's Worker sees it. */
interface ErrorEvent extends Event {
    readonly message: string;
    readonly filename: string;
    readonly lineno: number;
    readonly colno: number;
    readonly error: any;
}

declare var ErrorEvent: {
    prototype: ErrorEvent;
    new (type: string, eventInitDict?: ErrorEventInit): ErrorEvent;
};

interface WorkerOptions {
    /** The worker's `self.name`. */
    name?: string;
    /** Accepted for compatibility; a worker is always a module. */
    type?: "module" | "classic";
}

/**
 * A module run in a realm of its own, on a thread of its own. Messages are structured clones
 * (cycles, Map, Set, Date, RegExp, Error, BigInt, ArrayBuffer, typed arrays); functions and symbols
 * throw a DataCloneError. A running worker keeps the process alive until it ends, is terminated, or
 * is `unref()`d. Inside it: `self`, `postMessage`, `onmessage`, `addEventListener`, `close()`.
 */
interface Worker extends EventTarget {
    onmessage: ((this: Worker, event: MessageEvent) => any) | null;
    onmessageerror: ((this: Worker, event: MessageEvent) => any) | null;
    onerror: ((this: Worker, event: ErrorEvent) => any) | null;
    /** Sends a structured clone of `message`; dropped once the worker has ended. */
    postMessage(message: any, transfer?: readonly unknown[]): void;
    /** Ends the worker: JS it is running is interrupted, and nothing more is delivered either way. */
    terminate(): void;
    /** Keeps the process alive while the worker runs (the default). */
    ref(): this;
    /** Lets the process exit while the worker runs. */
    unref(): this;
}

declare var Worker: {
    prototype: Worker;
    /** `url` is a `blob:` URL from `URL.createObjectURL`, a `file:` URL, or a path. */
    new (url: string | URL, options?: WorkerOptions): Worker;
};

/** A listener function. */
interface EventListener {
    (evt: Event): void;
}

/**
 * An object with a `handleEvent` method. Declared for lib.dom compatibility only: Xmas.JS's
 * EventTarget silently ignores listeners that are not functions, so it does not accept these.
 */
interface EventListenerObject {
    handleEvent(object: Event): void;
}

/**
 * lib.dom's listener union. Note that {@link EventTarget.addEventListener} only takes functions here;
 * an {@link EventListenerObject} would be ignored by the runtime.
 */
type EventListenerOrEventListenerObject = EventListener | EventListenerObject;

interface EventListenerOptions {
    capture?: boolean;
}

/** Only `capture` and `once` are honoured; `passive` and `signal` are not implemented. */
interface AddEventListenerOptions extends EventListenerOptions {
    once?: boolean;
}

/** Something events can be dispatched to. Listeners run synchronously, in registration order. */
interface EventTarget {
    /**
     * Adds a listener unless the same function is already registered with the same `capture`.
     * A non-function listener is ignored without an error.
     */
    addEventListener(type: string, callback: EventListener | null, options?: AddEventListenerOptions | boolean): void;
    removeEventListener(type: string, callback: EventListener | null, options?: EventListenerOptions | boolean): void;
    /**
     * Calls the listeners for `event.type`. A listener that throws is reported with console.error
     * and does not stop the others. Returns false if a listener called preventDefault().
     * @throws TypeError if `event` is not an Event.
     */
    dispatchEvent(event: Event): boolean;
}

/** A plain event target. */
declare var EventTarget: {
    prototype: EventTarget;
    new (): EventTarget;
};

// ---------------------------------------------------------------------------------------------
// Abort
// ---------------------------------------------------------------------------------------------

/**
 * A signal that something should stop. `abort()` without a reason and `AbortSignal.abort()`
 * carry an Error named "AbortError"; `AbortSignal.timeout()` carries a "TimeoutError" DOMException.
 */
interface AbortSignal extends EventTarget {
    readonly aborted: boolean;
    /** What the signal was aborted with; undefined until then. */
    readonly reason: unknown;
    /** Called after the "abort" listeners. */
    onabort: ((this: AbortSignal, ev: Event) => unknown) | null;
    /** Throws `reason` if the signal has been aborted. */
    throwIfAborted(): void;
}

/** A signal that something should stop. */
declare var AbortSignal: {
    prototype: AbortSignal;
    /**
     * Constructible here (browsers throw), but a signal made this way has no public way to abort:
     * use an AbortController.
     */
    new (): AbortSignal;
    /** An already-aborted signal; without a reason, an Error named "AbortError". */
    abort(reason?: unknown): AbortSignal;
    /**
     * A signal that aborts after `milliseconds` (at once if not positive) with a `"TimeoutError"`
     * DOMException.
     */
    timeout(milliseconds: number): AbortSignal;
    /** A signal that aborts with the reason of the first of `signals` to abort. */
    any(signals: Iterable<AbortSignal>): AbortSignal;
};

/** Owns an AbortSignal and aborts it. */
interface AbortController {
    readonly signal: AbortSignal;
    /** Aborts `signal`; without a reason, with an Error named "AbortError". A second call does nothing. */
    abort(reason?: unknown): void;
}

/** Owns an AbortSignal and aborts it. */
declare var AbortController: {
    prototype: AbortController;
    new (): AbortController;
};

// ---------------------------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------------------------

interface TextEncoderEncodeIntoResult {
    read: number;
    written: number;
}

/** UTF-8 encoder. */
interface TextEncoder {
    readonly encoding: "utf-8";
    /** The UTF-8 bytes of `input` (an empty array for undefined). */
    encode(input?: string): Uint8Array<ArrayBuffer>;
    /**
     * Writes as many bytes of `source` as fit into `destination`. When it does not all fit the
     * cut is byte-exact (it may split a character) and `read` reports the byte count, not the
     * number of UTF-16 units consumed.
     */
    encodeInto(source: string, destination: Uint8Array<ArrayBufferLike>): TextEncoderEncodeIntoResult;
}

/** UTF-8 encoder. */
declare var TextEncoder: {
    prototype: TextEncoder;
    new (): TextEncoder;
};

interface TextDecoderOptions {
    /** Throw a TypeError on invalid input (for utf-8 and utf-16le). */
    fatal?: boolean;
    /** When false (default), strip a leading BOM on utf-8 / utf-16le input. */
    ignoreBOM?: boolean;
}

/** Bytes-to-string decoder for a few encodings. */
interface TextDecoder {
    /** "utf-8", "utf-16le" or "windows-1252" (for latin1 and ascii labels). */
    readonly encoding: string;
    readonly fatal: boolean;
    readonly ignoreBOM: boolean;
    /**
     * Decodes all of `input` at once. There is no streaming mode: the `{ stream }` option of the
     * spec is not taken, so a character split across two calls is not stitched together.
     */
    decode(input?: AllowSharedBufferSource): string;
}

/** Bytes-to-string decoder. */
declare var TextDecoder: {
    prototype: TextDecoder;
    /**
     * @param label Case-insensitive; one of "utf-8", "utf8", "unicode-1-1-utf-8", "utf-16le",
     * "utf-16", "ucs2", "ucs-2", "latin1", "binary", "ascii", "iso-8859-1". Defaults to "utf-8".
     * @throws RangeError for any other label.
     */
    new (label?: string, options?: TextDecoderOptions): TextDecoder;
};

// ---------------------------------------------------------------------------------------------
// structuredClone, atob, btoa
// ---------------------------------------------------------------------------------------------

interface StructuredSerializeOptions {
    /** Accepted and ignored: nothing is transferred, buffers are copied. */
    transfer?: unknown[];
}

/**
 * A deep copy, keeping cycles and shared references. Map, Set, Date, RegExp, Error (the standard
 * subclasses), ArrayBuffer, typed arrays, DataView and boxed primitives are copied as themselves;
 * any other object (class instances included) becomes a plain object of its own enumerable string
 * keys. Functions, symbols, Promise and the weak collections throw a "DataCloneError" DOMException.
 */
declare function structuredClone<T = unknown>(value: T, options?: StructuredSerializeOptions): T;

/** Decodes base64 to a latin1 ("binary") string. */
declare function atob(data: string): string;
/**
 * Encodes a latin1 string as base64.
 * @throws Error (not a DOMException) if a character is above U+00FF.
 */
declare function btoa(data: string): string;

// ---------------------------------------------------------------------------------------------
// URL
// ---------------------------------------------------------------------------------------------

/** A parsed URL (WHATWG parsing, done natively). Setters re-parse through the URL standard's rules. */
interface URL {
    hash: string;
    host: string;
    hostname: string;
    href: string;
    readonly origin: string;
    password: string;
    pathname: string;
    port: string;
    protocol: string;
    search: string;
    /** A live view of `search`: changing it rewrites this URL's search. */
    readonly searchParams: URLSearchParams;
    username: string;
    toString(): string;
    toJSON(): string;
}

/** A WHATWG URL. */
declare var URL: {
    prototype: URL;
    /** @throws TypeError if `url` (resolved against `base`) is not a valid URL. */
    new (url: string | URL, base?: string | URL): URL;
    /** Whether `new URL(url, base)` would succeed. */
    canParse(url: string | URL, base?: string | URL): boolean;
    /** `new URL(url, base)`, or null where that would throw. */
    parse(url: string | URL, base?: string | URL): URL | null;
    /**
     * A `blob:` URL for the blob's bytes, kept for the whole process until revoked. What it is for
     * here is `new Worker(url)`; `fetch` does not read it.
     */
    createObjectURL(blob: Blob): string;
    /** Lets go of what `createObjectURL` kept. */
    revokeObjectURL(url: string): void;
};

/** An ordered list of name/value pairs in application/x-www-form-urlencoded form. */
interface URLSearchParams {
    /** The number of pairs. */
    readonly size: number;
    append(name: string, value: string): void;
    /** Removes every pair with this name (the spec's optional `value` filter is not implemented). */
    delete(name: string): void;
    get(name: string): string | null;
    getAll(name: string): string[];
    /** Whether a pair has this name (the spec's optional `value` filter is not implemented). */
    has(name: string): boolean;
    set(name: string, value: string): void;
    /** Stable sort by name. */
    sort(): void;
    toString(): string;
    forEach(callbackfn: (value: string, key: string, parent: URLSearchParams) => void, thisArg?: unknown): void;
    keys(): Generator<string, void, unknown>;
    values(): Generator<string, void, unknown>;
    entries(): Generator<[string, string], void, unknown>;
    [Symbol.iterator](): Generator<[string, string], void, unknown>;
}

/** An ordered list of name/value pairs in application/x-www-form-urlencoded form. */
declare var URLSearchParams: {
    prototype: URLSearchParams;
    /** From a query string (a leading "?" is dropped), pairs, an iterable of pairs, or a record. */
    new (init?: string | [string, string][] | Record<string, string> | Iterable<readonly [string, string]> | URLSearchParams): URLSearchParams;
};

// ---------------------------------------------------------------------------------------------
// Blob, File, FormData
// ---------------------------------------------------------------------------------------------

/**
 * One piece of a Blob. A string is UTF-8 encoded. A typed array other than a Uint8Array is copied
 * element by element (each element truncated to a byte), not byte for byte as the spec says.
 */
type BlobPart = BufferSource | Blob | string;

interface BlobPropertyBag {
    /** The MIME type; lower-cased. */
    type?: string;
}

/** Immutable bytes in memory, with a MIME type. */
interface Blob {
    readonly size: number;
    readonly type: string;
    arrayBuffer(): Promise<ArrayBuffer>;
    /** The bytes (a Buffer, which is a Uint8Array). */
    bytes(): Promise<Uint8Array<ArrayBuffer>>;
    /** A new Blob of bytes `start` to `end` (negative counts from the end). */
    slice(start?: number, end?: number, contentType?: string): Blob;
    /** The bytes decoded as UTF-8. */
    text(): Promise<string>;
    // stream() is not implemented.
}

/** Immutable bytes in memory, with a MIME type. Blob#stream() is not implemented. */
declare var Blob: {
    prototype: Blob;
    new (blobParts?: BlobPart[], options?: BlobPropertyBag): Blob;
};

interface FilePropertyBag extends BlobPropertyBag {
    /** Milliseconds since the epoch; defaults to now. */
    lastModified?: number;
}

/** A Blob with a file name and modification time. */
interface File extends Blob {
    readonly lastModified: number;
    readonly name: string;
}

/** A Blob with a file name and modification time. */
declare var File: {
    prototype: File;
    new (fileBits: BlobPart[], fileName: string, options?: FilePropertyBag): File;
};

/**
 * A FormData value. A Blob appended to FormData is kept as that Blob (it is not wrapped in a File),
 * so this is `string | Blob` rather than lib.dom's `string | File`.
 */
type FormDataEntryValue = string | Blob;

/** Form fields, sent as multipart/form-data when used as a request body. */
interface FormData {
    /**
     * Adds a field. A value that is not a Blob is stringified. For a Blob, `fileName` defaults to
     * its `name` (a File's) or "blob".
     */
    append(name: string, value: string | Blob, fileName?: string): void;
    delete(name: string): void;
    get(name: string): FormDataEntryValue | null;
    getAll(name: string): FormDataEntryValue[];
    has(name: string): boolean;
    /** Replaces the first field with this name and drops every field after it (any name). */
    set(name: string, value: string | Blob, fileName?: string): void;
    forEach(callbackfn: (value: FormDataEntryValue, key: string, parent: FormData) => void, thisArg?: unknown): void;
    keys(): ArrayIterator<string>;
    values(): ArrayIterator<FormDataEntryValue>;
    entries(): ArrayIterator<[string, FormDataEntryValue]>;
    [Symbol.iterator](): ArrayIterator<[string, FormDataEntryValue]>;
}

/** Form fields. There is no HTML form to construct one from. */
declare var FormData: {
    prototype: FormData;
    new (): FormData;
};

// ---------------------------------------------------------------------------------------------
// fetch
// ---------------------------------------------------------------------------------------------

/** What Headers can be built from. Each array entry must be exactly a name and a value. */
type HeadersInit = [string, string][] | Record<string, string> | Headers;

/**
 * HTTP headers. Names are case-insensitive and iterate lower-cased and sorted; each set-cookie
 * value iterates separately. Names must be HTTP tokens and values may not contain NUL, CR or LF
 * (TypeError otherwise); forbidden header names are not enforced.
 */
interface Headers {
    append(name: string, value: string): void;
    delete(name: string): void;
    /** All values for `name` joined with ", ", or null. */
    get(name: string): string | null;
    /** Each set-cookie value, unjoined. */
    getSetCookie(): string[];
    has(name: string): boolean;
    set(name: string, value: string): void;
    forEach(callbackfn: (value: string, key: string, parent: Headers) => void, thisArg?: unknown): void;
    keys(): ArrayIterator<string>;
    values(): ArrayIterator<string>;
    entries(): ArrayIterator<[string, string]>;
    [Symbol.iterator](): ArrayIterator<[string, string]>;
}

/** HTTP headers. */
declare var Headers: {
    prototype: Headers;
    new (init?: HeadersInit): Headers;
};

/** A request or response body. A ReadableStream is only accepted by Response. */
type BodyInit = ReadableStream<Uint8Array<ArrayBuffer>> | Blob | BufferSource | FormData | URLSearchParams | string;

/** `"error"` is accepted but behaves like `"follow"`. */
type RequestRedirect = "error" | "follow" | "manual";

/** The request options Xmas.JS reads. Anything else (cache, credentials, mode, ...) is ignored. */
interface RequestInit {
    /**
     * Read into memory before sending. A string or URLSearchParams sets content-type
     * text/plain;charset=UTF-8 unless one is given; FormData sets multipart/form-data with its
     * boundary; a Blob sets its type. A ReadableStream body is not supported (TypeError).
     * GET and HEAD may not have one.
     */
    body?: Exclude<BodyInit, ReadableStream<Uint8Array<ArrayBuffer>>> | null;
    headers?: HeadersInit;
    /** Upper-cased; must be letters only. Defaults to GET. */
    method?: string;
    /** "follow" (default, up to twenty hops) or "manual" (the 3xx is returned as it is). */
    redirect?: RequestRedirect;
    signal?: AbortSignal | null;
}

/** A request: what fetch() sends. */
interface Request extends Body {
    readonly headers: Headers;
    readonly method: string;
    readonly redirect: RequestRedirect;
    /** The signal from the init (or the input Request), or null -- not a never-aborting signal. */
    readonly signal: AbortSignal | null;
    readonly url: string;
    /** A copy with its own headers and a copy of the body bytes. */
    clone(): Request;
}

/** What fetch() and new Request() accept as the target. */
type RequestInfo = Request | string;

/** A request: what fetch() sends. */
declare var Request: {
    prototype: Request;
    /** `input` is stringified when it is not a Request, so a URL works. */
    new (input: RequestInfo | URL, init?: RequestInit): Request;
};

interface ResponseInit {
    headers?: HeadersInit;
    /** 200-599, or 101. Defaults to 200. */
    status?: number;
    statusText?: string;
}

/** A response: what fetch() resolves to, and what a server handler returns. */
interface Response extends Body {
    readonly headers: Headers;
    /** status is 200-299. */
    readonly ok: boolean;
    /** Whether fetch followed a redirect to get here. */
    readonly redirected: boolean;
    readonly status: number;
    readonly statusText: string;
    /** Always "default" (even for Response.error()). */
    readonly type: "default";
    /** The requested address (the original one even after a redirect); "" for a constructed response. */
    readonly url: string;
    /**
     * A copy. A body coming off the network is teed so both read it.
     * @throws TypeError if the body has been consumed.
     */
    clone(): Response;
}

/** A response. */
declare var Response: {
    prototype: Response;
    /**
     * A ReadableStream body is kept as that stream (a server streams it out); anything else is
     * turned into bytes now.
     * @throws RangeError for a status outside 200-599 (101 is allowed); TypeError for a body on 204/205/304.
     */
    new (body?: BodyInit | null, init?: ResponseInit): Response;
    /** A network error response: status 0. */
    error(): Response;
    /** JSON.stringify(data), with content-type application/json unless `init` sets one. */
    json(data: unknown, init?: ResponseInit): Response;
    /**
     * A redirect to `url` with a location header.
     * @param status 301, 302 (default), 303, 307 or 308; RangeError otherwise.
     */
    redirect(url: string | URL, status?: number): Response;
};

/** The body half of Request and Response. A body can be consumed once. */
interface Body {
    /** The body as a byte stream, or null when there is none. */
    readonly body: ReadableStream<Uint8Array<ArrayBuffer>> | null;
    readonly bodyUsed: boolean;
    arrayBuffer(): Promise<ArrayBuffer>;
    /** A Blob typed with the content-type header. */
    blob(): Promise<Blob>;
    bytes(): Promise<Uint8Array<ArrayBuffer>>;
    /**
     * Only application/x-www-form-urlencoded bodies are parsed; multipart parsing is not
     * implemented (the promise rejects with a TypeError).
     */
    formData(): Promise<FormData>;
    /** JSON.parse of the text. The type parameter is an unchecked assertion. */
    json<T = unknown>(): Promise<T>;
    /** The body decoded as UTF-8. */
    text(): Promise<string>;
}

/**
 * Makes an HTTP(S) request natively (HTTP/1.1, or HTTP/2 over TLS via ALPN; rustls with compiled-in
 * webpki roots). gzip, deflate and brotli responses are decoded; zstd is passed through untouched.
 * Proxy environment variables are not read. Aborting via `init.signal` rejects with an "AbortError"
 * DOMException.
 */
declare function fetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response>;

// ---------------------------------------------------------------------------------------------
// Streams: queuing strategies
// ---------------------------------------------------------------------------------------------

type QueuingStrategySize<T = unknown> = (chunk: T) => number;

interface QueuingStrategy<T = unknown> {
    /** Defaults to 1 (0 for a byte stream). */
    highWaterMark?: number;
    size?: QueuingStrategySize<T>;
}

interface QueuingStrategyInit {
    /** Defaults to 1 for CountQueuingStrategy, 0 for ByteLengthQueuingStrategy. */
    highWaterMark?: number;
}

/** Counts each chunk's byteLength. */
interface ByteLengthQueuingStrategy extends QueuingStrategy<ArrayBufferView> {
    readonly highWaterMark: number;
    readonly size: QueuingStrategySize<ArrayBufferView>;
}

/** Counts each chunk's byteLength. */
declare var ByteLengthQueuingStrategy: {
    prototype: ByteLengthQueuingStrategy;
    new (init?: QueuingStrategyInit): ByteLengthQueuingStrategy;
};

/** Counts each chunk as 1. */
interface CountQueuingStrategy extends QueuingStrategy {
    readonly highWaterMark: number;
    readonly size: QueuingStrategySize;
}

/** Counts each chunk as 1. */
declare var CountQueuingStrategy: {
    prototype: CountQueuingStrategy;
    new (init?: QueuingStrategyInit): CountQueuingStrategy;
};

// ---------------------------------------------------------------------------------------------
// Streams: readable
// ---------------------------------------------------------------------------------------------

/** Both the WHATWG spec spelling `"bytes"` and legacy `"byte"` create a readable byte stream. */
type ReadableStreamType = "bytes" | "byte";

/** Handed to a default source's start/pull. Exported by node:stream/web; not a global. */
interface ReadableStreamDefaultController<R = unknown> {
    /** highWaterMark minus what is queued; null once errored, 0 once closed. */
    readonly desiredSize: number | null;
    close(): void;
    enqueue(chunk: R): void;
    error(e?: unknown): void;
}

/**
 * Handed to a byte source's start/pull. Exported by node:stream/web; not a global.
 * `byobRequest` is always null: a byte source enqueues its own chunks.
 */
interface ReadableByteStreamController {
    readonly byobRequest: null;
    readonly desiredSize: number | null;
    close(): void;
    /** @throws TypeError for anything but a non-empty ArrayBufferView. */
    enqueue(chunk: ArrayBufferView): void;
    error(e?: unknown): void;
}

type ReadableStreamController<R> = ReadableStreamDefaultController<R> | ReadableByteStreamController;

interface UnderlyingDefaultSource<R = unknown> {
    /** Called once at construction; a returned promise delays the first pull. */
    start?(controller: ReadableStreamDefaultController<R>): unknown;
    /** Called when the queue wants more; not again until a returned promise settles. */
    pull?(controller: ReadableStreamDefaultController<R>): void | PromiseLike<void>;
    cancel?(reason: unknown): void | PromiseLike<void>;
    type?: undefined;
}

interface UnderlyingByteSource {
    type: "bytes" | "byte";
    /** Recorded; BYOB reads are served from the queue (byobRequest is always null). */
    autoAllocateChunkSize?: number;
    start?(controller: ReadableByteStreamController): unknown;
    pull?(controller: ReadableByteStreamController): void | PromiseLike<void>;
    cancel?(reason: unknown): void | PromiseLike<void>;
}

interface UnderlyingSource<R = unknown> {
    autoAllocateChunkSize?: number;
    start?(controller: ReadableStreamController<R>): unknown;
    pull?(controller: ReadableStreamController<R>): void | PromiseLike<void>;
    cancel?(reason: unknown): void | PromiseLike<void>;
    type?: ReadableStreamType;
}

interface ReadableStreamReadValueResult<T> {
    done: false;
    value: T;
}

interface ReadableStreamReadDoneResult<T> {
    done: true;
    /** undefined from a default reader; an empty view over the caller's buffer from a BYOB reader. */
    value: T | undefined;
}

type ReadableStreamReadResult<T> = ReadableStreamReadValueResult<T> | ReadableStreamReadDoneResult<T>;

interface ReadableStreamGenericReader {
    /** Settles when the stream closes or errors; rejects once the reader is released. */
    readonly closed: Promise<void>;
    cancel(reason?: unknown): Promise<void>;
}

/** Reads chunks from a ReadableStream it has locked. */
interface ReadableStreamDefaultReader<R = unknown> extends ReadableStreamGenericReader {
    read(): Promise<ReadableStreamReadResult<R>>;
    /** Unlocks the stream; pending reads reject with a TypeError. */
    releaseLock(): void;
}

/** Reads chunks from a ReadableStream it locks. */
declare var ReadableStreamDefaultReader: {
    prototype: ReadableStreamDefaultReader;
    new <R = unknown>(stream: ReadableStream<R>): ReadableStreamDefaultReader<R>;
};

/**
 * Reads a byte stream into the caller's views. The returned view is over the caller's own buffer:
 * the buffer is not detached (simpler than the spec, invisible to ordinary code).
 */
interface ReadableStreamBYOBReader extends ReadableStreamGenericReader {
    /**
     * Fills `view` from the queue. The spec's `{ min }` option is not taken.
     * Rejects with a TypeError for an empty view or a stream that is not a byte stream.
     */
    read<T extends ArrayBufferView>(view: T): Promise<ReadableStreamReadResult<T>>;
    releaseLock(): void;
}

/** Reads a byte stream into the caller's views. */
declare var ReadableStreamBYOBReader: {
    prototype: ReadableStreamBYOBReader;
    new (stream: ReadableStream<Uint8Array<ArrayBuffer>>): ReadableStreamBYOBReader;
};

type ReadableStreamReader<T> = ReadableStreamDefaultReader<T> | ReadableStreamBYOBReader;

type ReadableStreamReaderMode = "byob";

interface ReadableStreamGetReaderOptions {
    mode?: ReadableStreamReaderMode;
}

interface ReadableStreamIteratorOptions {
    /** Leave the stream uncancelled when iteration stops early. */
    preventCancel?: boolean;
}

/** What `for await` over a ReadableStream uses. It locks the stream while iterating. */
interface ReadableStreamAsyncIterator<T> extends AsyncIterator<T, undefined, unknown> {
    [Symbol.asyncIterator](): ReadableStreamAsyncIterator<T>;
}

interface StreamPipeOptions {
    preventAbort?: boolean;
    preventCancel?: boolean;
    preventClose?: boolean;
    signal?: AbortSignal;
}

interface ReadableWritablePair<R = unknown, W = unknown> {
    readable: ReadableStream<R>;
    writable: WritableStream<W>;
}

/** A WHATWG readable stream (the queue lives natively). */
interface ReadableStream<R = unknown> {
    readonly locked: boolean;
    /** @throws (rejects) TypeError if the stream is locked. */
    cancel(reason?: unknown): Promise<void>;
    /** @throws TypeError if already locked; RangeError for a mode other than "byob". */
    getReader(options: { mode: "byob" }): ReadableStreamBYOBReader;
    getReader(): ReadableStreamDefaultReader<R>;
    getReader(options?: ReadableStreamGetReaderOptions): ReadableStreamReader<R>;
    /**
     * Pipes into `transform.writable` and returns `transform.readable`. Errors of the pipe itself
     * are swallowed; they surface through the streams.
     */
    pipeThrough<T>(transform: ReadableWritablePair<T, R>, options?: StreamPipeOptions): ReadableStream<T>;
    pipeTo(destination: WritableStream<R>, options?: StreamPipeOptions): Promise<void>;
    /** Two branches that each see every chunk (the same object, not a copy). */
    tee(): [ReadableStream<R>, ReadableStream<R>];
    values(options?: ReadableStreamIteratorOptions): ReadableStreamAsyncIterator<R>;
    [Symbol.asyncIterator](options?: ReadableStreamIteratorOptions): ReadableStreamAsyncIterator<R>;
}

/** A WHATWG readable stream. ReadableStream.from() is not implemented. */
declare var ReadableStream: {
    prototype: ReadableStream;
    new (underlyingSource: UnderlyingByteSource, strategy?: { highWaterMark?: number }): ReadableStream<Uint8Array<ArrayBuffer>>;
    new <R = unknown>(underlyingSource: UnderlyingDefaultSource<R>, strategy?: QueuingStrategy<R>): ReadableStream<R>;
    new <R = unknown>(underlyingSource?: UnderlyingSource<R>, strategy?: QueuingStrategy<R>): ReadableStream<R>;
};

// ---------------------------------------------------------------------------------------------
// Streams: writable
// ---------------------------------------------------------------------------------------------

/** Handed to a sink's start. Exported by node:stream/web; not a global. */
interface WritableStreamDefaultController {
    /** Aborted when the stream is aborted. */
    readonly signal: AbortSignal;
    error(e?: unknown): void;
}

interface UnderlyingSink<W = unknown> {
    /** Called once at construction; writes wait for a returned promise. */
    start?(controller: WritableStreamDefaultController): unknown;
    /** One write at a time. Unlike the spec, no controller is passed. */
    write?(chunk: W): void | PromiseLike<void>;
    close?(): void | PromiseLike<void>;
    abort?(reason: unknown): void | PromiseLike<void>;
    type?: undefined;
}

/** A WHATWG writable stream. */
interface WritableStream<W = unknown> {
    readonly locked: boolean;
    /** Rejects with a TypeError if locked. */
    abort(reason?: unknown): Promise<void>;
    /** Rejects with a TypeError if locked. */
    close(): Promise<void>;
    /** @throws TypeError if already locked. */
    getWriter(): WritableStreamDefaultWriter<W>;
}

/** A WHATWG writable stream. */
declare var WritableStream: {
    prototype: WritableStream;
    new <W = unknown>(underlyingSink?: UnderlyingSink<W>, strategy?: QueuingStrategy<W>): WritableStream<W>;
};

/** Writes to a WritableStream it has locked. */
interface WritableStreamDefaultWriter<W = unknown> {
    readonly closed: Promise<void>;
    /** @throws TypeError once released. */
    readonly desiredSize: number | null;
    /** Resolves when the queue has room. */
    readonly ready: Promise<void>;
    abort(reason?: unknown): Promise<void>;
    close(): Promise<void>;
    releaseLock(): void;
    write(chunk: W): Promise<void>;
}

/** Writes to a WritableStream it locks. */
declare var WritableStreamDefaultWriter: {
    prototype: WritableStreamDefaultWriter;
    new <W = unknown>(stream: WritableStream<W>): WritableStreamDefaultWriter<W>;
};

// ---------------------------------------------------------------------------------------------
// Streams: transform
// ---------------------------------------------------------------------------------------------

/** Handed to a transformer's transform/flush. Exported by node:stream/web; not a global. */
interface TransformStreamDefaultController<O = unknown> {
    readonly desiredSize: number | null;
    enqueue(chunk: O): void;
    error(reason?: unknown): void;
    /** Closes the readable side. */
    terminate(): void;
}

/**
 * A transform. There is no `start` hook (it would not be called), and readableType/writableType
 * are not read.
 */
interface Transformer<I = unknown, O = unknown> {
    /** Without one, chunks pass through unchanged. */
    transform?(chunk: I, controller: TransformStreamDefaultController<O>): void | PromiseLike<void>;
    flush?(controller: TransformStreamDefaultController<O>): void | PromiseLike<void>;
    /** Called when the readable side is cancelled or the writable side aborted. */
    cancel?(reason: unknown): void | PromiseLike<void>;
}

/** A writable side feeding a readable side through a transformer. */
interface TransformStream<I = unknown, O = unknown> {
    readonly readable: ReadableStream<O>;
    readonly writable: WritableStream<I>;
}

/** A writable side feeding a readable side through a transformer. */
declare var TransformStream: {
    prototype: TransformStream;
    new <I = unknown, O = I>(transformer?: Transformer<I, O>, writableStrategy?: QueuingStrategy<I>, readableStrategy?: QueuingStrategy<O>): TransformStream<I, O>;
};

// ---------------------------------------------------------------------------------------------
// Node / V8 globals exposed alongside web APIs
// ---------------------------------------------------------------------------------------------

interface ErrorConstructor {
    captureStackTrace(targetObject: object, constructorOpt?: (...args: any[]) => unknown): void;
}

type MessageChannel = import("node:worker_threads").MessageChannel;
declare var MessageChannel: typeof import("node:worker_threads").MessageChannel;

type MessagePort = import("node:worker_threads").MessagePort;
declare var MessagePort: typeof import("node:worker_threads").MessagePort;
