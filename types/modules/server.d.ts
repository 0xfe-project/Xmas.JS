// xmas:server: the HTTP server entry (runtime/js/server.js, runtime/docs/server.md).
//
// Under `xmas serve ./app.ts --port N --host H --workers W` the listener is created before the
// entry runs and each worker evaluates the entry in its own realm. Anywhere else (`xmas test`,
// `xmas app.ts`) every `serve()` call binds a listener of its own from `hostname` and `port`.
// Under `xmas serve`, the entry registers its handler in one of three ways, tried in this order:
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
        /**
         * Stops the server. `closeActiveConnections` is ignored. Under `xmas serve` it stops this
         * worker's listener and returns undefined; outside it returns a promise that resolves once
         * the listener is closed and its port can be bound again (open connections finish).
         */
        stop(closeActiveConnections?: boolean): void | Promise<void>;
        /**
         * The port the listener is bound to: the one the system picked when `serve()` was given
         * port 0 or none. Undefined under a hosted realm that has no address (tests, embedders).
         */
        readonly port: number | undefined;
        /** The hostname the listener was bound to; only when `serve()` bound it (not under `xmas serve`). */
        readonly hostname?: string;
        /** `http://hostname:port/`; only when `serve()` bound the listener (not under `xmas serve`). */
        readonly url?: URL;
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
        close?(ws: ServerWebSocket<T>, code: number, reason: string): void;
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
         * Outside `xmas serve`: the port to bind; 0 or absent lets the system pick one, and
         * `server.port` says which. Under `xmas serve`: must equal the port given on the command
         * line (unless that is 0), or `serve()` throws; it does not choose the port.
         */
        port?: number;
        /**
         * Outside `xmas serve`: the address to bind, default `"0.0.0.0"`. Under `xmas serve`: must
         * match the listener's host (any name matches a wildcard listener), or `serve()` throws.
         */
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
     * Under `xmas serve`: registers this worker's request handler and returns the server; throws
     * an Error if `port`/`hostname` disagree with the listener, and calling it again replaces the
     * handler. Anywhere else: binds a new listener on `hostname`:`port` (default `0.0.0.0`:0) and
     * returns a server for it; several can run at once, and a port that is taken throws. Throws a
     * TypeError if no function is given.
     */
    export function serve<T = undefined>(handler: FetchHandler | ServeOptions<T>): Server;
}
