// node:http: Node's server and client shapes over Xmas.JS's own HTTP stack. The server side is a
// Rust listener (trillium) that reads each request whole and hands it to JS; the client side is
// this realm's fetch. Implementation: runtime/js/http.js, runtime/src/modules/http.rs.

declare module "node:http" {
  import { EventEmitter } from "node:events";

  /**
   * Request headers as received: lower-cased names; a header sent several times reads as one
   * `", "`-joined string (`set-cookie` included: there are no array values here).
   */
  interface IncomingHttpHeaders {
    [name: string]: string | undefined;
  }

  /** A header value to send. Numbers are stringified; an array sends the header once per item. */
  type OutgoingHttpHeader = string | number | readonly string[];

  /** Headers to send: a plain object or a `Map`. `undefined` values are skipped. */
  type OutgoingHttpHeaders =
    | { [name: string]: OutgoingHttpHeader | undefined }
    | Map<string, OutgoingHttpHeader | undefined>;

  /** A body chunk: strings are sent as UTF-8. */
  type Chunk = string | Uint8Array | ArrayBuffer | ArrayBufferView;

  /**
   * `req.socket`: a description of the connection, not a handle on it (the connection belongs
   * to the Rust listener, or to fetch on the client side). Its methods are no-ops and its `on`
   * / `once` never call the listener.
   */
  interface IncomingSocket {
    /** Peer address; `undefined` on a client-side response. */
    remoteAddress: string | undefined;
    /** Peer port; `0` when unknown. */
    remotePort: number;
    remoteFamily: "IPv4" | "IPv6" | undefined;
    localAddress: undefined;
    localPort: undefined;
    /** Always `false`. */
    encrypted: false;
    destroyed: boolean;
    readable: true;
    writable: true;
    address(): { address: string | undefined; family: "IPv4" | "IPv6" | undefined; port: number };
    /** No-op. */
    setNoDelay(noDelay?: boolean): this;
    /** No-op. */
    setKeepAlive(enable?: boolean, initialDelay?: number): this;
    /** No-op. */
    setTimeout(ms?: number, callback?: () => void): this;
    /** Only sets `destroyed`; does not close the connection. */
    destroy(): void;
    /** No-op. */
    end(): void;
    /** No-op: the listener is never called. */
    on(event: string, listener: (...args: any[]) => void): this;
    /** No-op: the listener is never called. */
    once(event: string, listener: (...args: any[]) => void): this;
  }

  /**
   * A server request, or a client response. Not a `stream.Readable`: the body is already in
   * memory (requests are capped at 32 MiB) and is replayed as `Buffer` chunks of at most 64 KiB,
   * through `for await`, the `'data'` / `'end'` events (delivered on a microtask after the first
   * such listener is added), `read()` or `pipe()`.
   */
  class IncomingMessage extends EventEmitter {
    /** Built by the runtime only. */
    private constructor();

    /** Request method; `undefined` on a client response. */
    method: string | undefined;
    /** Request target (path and query); `undefined` on a client response. */
    url: string | undefined;
    /** Always `"1.1"`. */
    httpVersion: string;
    httpVersionMajor: number;
    httpVersionMinor: number;
    headers: IncomingHttpHeaders;
    /** Names and values alternating, as received. */
    rawHeaders: string[];
    /** Always empty: trailers are not surfaced. */
    trailers: { [name: string]: string | undefined };
    /** Always empty. */
    rawTrailers: string[];
    /** Always `true`: the whole message is read before it is handed over. */
    complete: boolean;
    aborted: boolean;
    readableEnded: boolean;
    readonly readable: boolean;
    socket: IncomingSocket;
    /** Same object as `socket`. */
    connection: IncomingSocket;
    /** Client responses only: the status code. */
    statusCode?: number;
    /** Client responses only: the status text. */
    statusMessage?: string;
    /** Client responses only (Xmas.JS addition): `true` for a 2xx status, as fetch's `Response.ok`. */
    ok?: boolean;

    /** The rest of the body as one `Buffer`, or `null` when it has all been read. */
    read(): Buffer | null;
    /** No-op. */
    pause(): this;
    /** Starts delivering `'data'` / `'end'` if not started. */
    resume(): this;
    /** Ignored: chunks stay `Buffer`s. */
    setEncoding(encoding?: string): this;
    /** No-op. */
    unpipe(): this;
    /** Writes every remaining chunk to `destination`, then calls its `end()`, synchronously. */
    pipe<T extends { write?(chunk: Buffer): unknown; end?(): unknown }>(destination: T): T;
    /** Marks the message aborted and emits `'error'` (if given) and `'close'` on a microtask. */
    destroy(error?: Error): this;
    [Symbol.asyncIterator](): AsyncGenerator<Buffer, void, unknown>;

    on(event: "data", listener: (chunk: Buffer) => void): this;
    on(event: "end" | "close" | "readable", listener: () => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  /**
   * The answer to a server request. Calling `end()` with no prior `write()` sends the response in
   * one piece; `write()` or `flushHeaders()` first streams it (chunked). A handler that never
   * answers is answered with 504 after 60 s.
   */
  class ServerResponse extends EventEmitter {
    /** Built by the runtime only. */
    private constructor();

    req: IncomingMessage;
    /** Default 200. */
    statusCode: number;
    /** Reason phrase; when unset the standard one is sent. */
    statusMessage: string | undefined;
    headersSent: boolean;
    writableEnded: boolean;
    finished: boolean;
    destroyed: boolean;
    /** Recorded only. */
    sendDate: boolean;
    socket: IncomingSocket | null;
    connection: IncomingSocket | null;
    readonly writable: boolean;
    readonly writableFinished: boolean;

    setHeader(name: string, value: OutgoingHttpHeader): this;
    getHeader(name: string): string | string[] | undefined;
    getHeaders(): { [name: string]: string | string[] };
    /** Lower-cased names. */
    getHeaderNames(): string[];
    hasHeader(name: string): boolean;
    removeHeader(name: string): this;
    /**
     * Sets the status (and reason) and merges `headers`; nothing is sent until the first
     * `write`, `flushHeaders` or `end`. Returns the response, so `writeHead(...).end(...)` works.
     */
    writeHead(statusCode: number, statusMessage?: string, headers?: OutgoingHttpHeaders): this;
    writeHead(statusCode: number, headers?: OutgoingHttpHeaders): this;
    /** Sends the status line and headers now, before any body (an event stream needs this). */
    flushHeaders(): this;
    /**
     * Sends a chunk, sending the head first if needed. `encoding` is ignored (strings are UTF-8).
     * Returns `false` once the connection is gone, or after `end()` (the callback then gets the error).
     */
    write(chunk: Chunk, callback?: (error?: Error) => void): boolean;
    write(chunk: Chunk, encoding: string, callback?: (error?: Error) => void): boolean;
    /** Finishes the response; `'finish'` then `'close'` follow on a microtask. `encoding` is ignored. */
    end(callback?: () => void): this;
    end(chunk: Chunk | null | undefined, callback?: () => void): this;
    end(chunk: Chunk | null | undefined, encoding: string, callback?: () => void): this;
    /** Abandons the response; before the head is sent the request slot is dropped. */
    destroy(error?: Error): this;
    /** No-op. */
    setTimeout(ms?: number, callback?: () => void): this;
    /** No-op: trailers are not sent. */
    addTrailers(headers?: OutgoingHttpHeaders): void;

    on(event: "finish" | "close", listener: () => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  /**
   * A request listener. Passed to `createServer` / `new Server`, a thrown error or a rejected
   * promise becomes a 500 response carrying the error message (or destroys a response already
   * under way). Listeners added later with `on('request')` are not wrapped that way.
   */
  type RequestListener = (request: IncomingMessage, response: ServerResponse) => void | Promise<void>;

  /** Accepted for Node compatibility and ignored entirely. */
  type ServerOptions = object;

  interface ListenOptions {
    /** Port to bind; `0` (default) picks a free one. */
    port?: number;
    /** Address to bind. Default `"0.0.0.0"`. */
    host?: string;
  }

  /** The address an HTTP server is bound to. */
  interface AddressInfo {
    address: string;
    family: "IPv4" | "IPv6";
    port: number;
  }

  /**
   * An HTTP/1.1 server. Emits `'request'`, `'listening'`, `'close'` and `'error'` (bind
   * failures). No `'connection'`, `'upgrade'` or `'checkContinue'` events: connections belong to
   * the Rust listener.
   */
  class Server extends EventEmitter {
    constructor(requestListener?: RequestListener);
    constructor(options: ServerOptions, requestListener?: RequestListener);

    listening: boolean;
    /** Recorded only. */
    maxConnections: number | undefined;
    /** Recorded only. Default 5000. */
    keepAliveTimeout: number;
    /** Recorded only. Default 60000. */
    headersTimeout: number;
    /** Recorded only. Default 300000. */
    requestTimeout: number;

    /**
     * Binds synchronously (so `address().port` is known in the callback) and emits
     * `'listening'` on a microtask. A bind failure is emitted as `'error'`. Arguments are read by
     * type: a number is the port (a later number overwrites it, so there is no backlog
     * argument), a string after the port is the host, an object is `ListenOptions`.
     * A string before any port (a unix socket path) is not supported: `'error'` is emitted.
     */
    listen(port?: number, host?: string, listeningListener?: () => void): this;
    listen(port: number, listeningListener?: () => void): this;
    listen(options: ListenOptions, listeningListener?: () => void): this;
    listen(listeningListener?: () => void): this;
    /** The bound address, or `null` when not listening. */
    address(): AddressInfo | null;
    /**
     * Stops accepting new connections; open ones finish on their own. `callback` is always
     * called (with no error); `'close'` is emitted if the server was listening.
     */
    close(callback?: () => void): this;
    /** Same as `close()`: open connections are not cut. */
    closeAllConnections(): void;
    /** No-op. */
    closeIdleConnections(): void;
    /** No-op. */
    setTimeout(ms?: number, callback?: () => void): this;
    /** No-op. */
    ref(): this;
    /** No-op. */
    unref(): this;

    on(event: "request", listener: RequestListener): this;
    on(event: "listening" | "close", listener: () => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: "request", listener: RequestListener): this;
    once(event: "listening" | "close", listener: () => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  /**
   * The options `http.request` honours; anything else (agent, timeout, family, ...) is ignored.
   * The URL is `protocol//auth@hostname:port/path` unless `url` is given.
   */
  interface RequestOptions {
    /** Xmas.JS: the full URL, used as-is instead of the parts below. */
    url?: string;
    /** Default `"GET"`; upper-cased. */
    method?: string;
    /** Default `"http:"`. */
    protocol?: string;
    /** Preferred over `host`. Default `"localhost"`. */
    hostname?: string;
    host?: string;
    port?: number | string;
    /** Path and query. Default `"/"`. */
    path?: string;
    /** `"user:password"`, put into the URL. */
    auth?: string;
    /** Repeated values are sent `", "`-joined. */
    headers?: OutgoingHttpHeaders;
    /** Aborting it calls `abort()` on the request. */
    signal?: AbortSignal;
  }

  /**
   * An outgoing request, sent with this realm's `fetch` (same pool, TLS and proxies) when
   * `end()` is called. Body chunks are buffered until then; the response body is read whole
   * before `'response'` is emitted. There is no socket: `socket` is `undefined`, and there is no
   * `'socket'`, `'upgrade'` or `'connect'` event.
   */
  class ClientRequest extends EventEmitter {
    constructor(input: string | URL | RequestOptions, callback?: (response: IncomingMessage) => void);

    method: string;
    path: string | undefined;
    /** Set by `destroy()`. */
    destroyed?: boolean;
    readonly socket: undefined;

    setHeader(name: string, value: OutgoingHttpHeader): this;
    getHeader(name: string): string | string[] | undefined;
    getHeaders(): { [name: string]: string | string[] };
    removeHeader(name: string): this;
    /** Buffers a chunk; always returns `true`. `encoding` is ignored. */
    write(chunk: Chunk, callback?: () => void): boolean;
    write(chunk: Chunk, encoding: string, callback?: () => void): boolean;
    /** Sends the request. `'finish'` follows on a microtask, `'response'` or `'error'` later. */
    end(callback?: () => void): this;
    end(chunk: Chunk | null | undefined, callback?: () => void): this;
    end(chunk: Chunk | null | undefined, encoding: string, callback?: () => void): this;
    /** Emits `'abort'`, then destroys with an `"aborted"` error. The fetch itself is not cancelled; its answer is dropped. */
    abort(): void;
    /** Emits `'error'` (if given) and `'close'` synchronously. Does not stop an in-flight fetch. */
    destroy(error?: Error): this;
    /** Only registers `callback` for `'timeout'`: no timer is armed, so it never fires. */
    setTimeout(ms: number, callback?: () => void): this;
    /** No-op. */
    flushHeaders(): void;

    on(event: "response", listener: (response: IncomingMessage) => void): this;
    on(event: "finish" | "close" | "abort" | "timeout", listener: () => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: "response", listener: (response: IncomingMessage) => void): this;
    once(event: "finish" | "close" | "abort" | "timeout", listener: () => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  /** Creates a `Server`. `options` is ignored. */
  function createServer(requestListener?: RequestListener): Server;
  function createServer(options: ServerOptions, requestListener?: RequestListener): Server;

  /**
   * Creates a `ClientRequest`; call `end()` to send it. Only `(input, callback)` is accepted:
   * unlike Node there is no `(url, options, callback)` form (use `{ url, ...options }`).
   */
  function request(input: string | URL | RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;

  /** `request()` followed by `end()`. Same argument forms as `request`. */
  function get(input: string | URL | RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;

  /** Reason phrases by status code. */
  const STATUS_CODES: { [code: number]: string | undefined };

  /** The method names Node's parser knows, upper-case and sorted. */
  const METHODS: string[];

  /**
   * The module object. Besides the named exports it carries `maxHeaderSize` (16384) and
   * `globalAgent` (`undefined`: there are no agents).
   */
  const http: typeof import("node:http") & { maxHeaderSize: number; globalAgent: undefined };
  export default http;

  export {
    IncomingHttpHeaders,
    OutgoingHttpHeader,
    OutgoingHttpHeaders,
    Chunk,
    IncomingSocket,
    IncomingMessage,
    ServerResponse,
    RequestListener,
    ServerOptions,
    ListenOptions,
    AddressInfo,
    Server,
    RequestOptions,
    ClientRequest,
    createServer,
    request,
    get,
    STATUS_CODES,
    METHODS,
  };
}

declare module "http" {
  export * from "node:http";
  export { default } from "node:http";
}
