// xmas:server: the HTTP server entry (runtime/js/server.js, runtime/docs/server.md).
//
// The listener is created by `xmas serve ./app.ts --port N --host H --workers W` before the entry
// runs; each worker evaluates the entry in its own realm. The entry registers its handler in one
// of three ways, tried in this order:
//   1. calling `serve(handler)` / `serve({ fetch, ... })` at top level,
//   2. `export function fetch(request, server, ctx) { ... }`,
//   3. `export default { fetch(request, server, ctx) { ... } } satisfies ServerEntry`.
// HTTP/1.1 only; no TLS listener, no HTTP/2, no graceful drain. Request bodies are fully buffered
// before the handler runs. A handler that never settles is answered with 504 after 30 seconds.

declare module "xmas:server" {
    /** The peer address `server.requestIP` reports. `port` is always 0 (not tracked). */
    export interface SocketAddress {
        address: string;
        family: "IPv4" | "IPv6";
        port: number;
    }

    /** The third handler argument. */
    export interface ExecutionContext {
        /** Keeps a task going after the response; a rejection is logged, not thrown. */
        waitUntil(promise: unknown): void;
    }

    /** The second handler argument: the running server. */
    export interface Server {
        /**
         * Turns `request` into a websocket connection. Returns false if it is not an upgrade
         * request. On success return `undefined` from the handler: the 101 response is sent for
         * you, and the `websocket` handlers given to `serve()` receive the socket. `options.data`
         * becomes `socket.data`.
         */
        upgrade<T = undefined>(request: Request, options?: { data?: T }): boolean;
        /** The TCP peer of `request`, or null if unknown. */
        requestIP(request: Request): SocketAddress | null;
        /** Stops this worker's server. `closeActiveConnections` is ignored: connections in flight are dropped. */
        stop(closeActiveConnections?: boolean): void;
        /** The port the listener is bound to, or undefined when there is no listener (tests, embedders). */
        readonly port: number | undefined;
    }

    /** The socket the `websocket` handlers receive after `server.upgrade()`. */
    export interface ServerWebSocket<T = undefined> {
        /** The `data` given to `server.upgrade`; writable. */
        data: T;
        /** Sends a text (string) or binary frame. Always returns 0 (no backpressure reporting). */
        send(message: string | ArrayBuffer | ArrayBufferView): number;
        close(code?: number, reason?: string): void;
    }

    /** Handlers for sockets made by `server.upgrade()`. Only `open`, `message` and `close` are called. */
    export interface WebSocketHandler<T = undefined> {
        open?(ws: ServerWebSocket<T>): void;
        message?(ws: ServerWebSocket<T>, message: string | ArrayBuffer): void;
        close?(ws: ServerWebSocket<T>): void;
    }

    /**
     * A fetch handler. Return a Response (a ReadableStream body is streamed chunk by chunk), or
     * undefined after a successful `server.upgrade()`. `request.signal` aborts when the client
     * goes away.
     */
    export type FetchHandler = (
        request: Request,
        server: Server,
        ctx: ExecutionContext,
    ) => Response | undefined | Promise<Response | undefined>;

    /** The object form of `serve()`. */
    export interface ServeOptions<T = undefined> {
        fetch: FetchHandler;
        /**
         * Stored by `serve()`, but in this version NOT passed to the handler (the handler gets
         * `(request, server, ctx)` only).
         */
        env?: unknown;
        /** Handlers for sockets made by `server.upgrade()`. */
        websocket?: WebSocketHandler<T>;
        /**
         * Must equal the port given on the command line (unless that is 0), or `serve()` throws.
         * It does not choose the port.
         */
        port?: number;
        /** Must match the listener's host (any name matches a wildcard listener), or `serve()` throws. */
        hostname?: string;
    }

    /**
     * The shape of an entry module's default export, for
     * `export default { fetch(request) { ... } } satisfies ServerEntry;`.
     *
     * Only `fetch` is read from a default export, and it is called without `this`; to use
     * `websocket` handlers, call `serve()` instead.
     */
    export interface ServerEntry {
        fetch: FetchHandler;
    }

    /**
     * Registers this worker's request handler and returns the server. Throws a TypeError if no
     * function is given, or an Error if `port`/`hostname` disagree with the listener. Calling it
     * again replaces the handler. Does not start a listener by itself: run the entry with
     * `xmas serve`.
     */
    export function serve<T = undefined>(handler: FetchHandler | ServeOptions<T>): Server;
}
