// xmas:websocket: server-side WebSockets (runtime/js/websocket.js, runtime/docs/server.md).

declare module "xmas:websocket" {
    /** The global WebSocket class (server side only). */
    export var WebSocket: typeof globalThis.WebSocket;
    export type WebSocket = globalThis.WebSocket;

    export type WebSocketEventMap = globalThis.WebSocketEventMap;
    export type WebSocketOpenEvent = globalThis.WebSocketOpenEvent;
    export type WebSocketMessageEvent = globalThis.WebSocketMessageEvent;
    export type WebSocketCloseEvent = globalThis.WebSocketCloseEvent;
    export type WebSocketErrorEvent = globalThis.WebSocketErrorEvent;

    /** What `upgradeWebSocket` returns. */
    export interface WebSocketUpgrade {
        /** The socket; it becomes open once `response` has been sent. */
        socket: globalThis.WebSocket;
        /** A 101 response with the upgrade headers; return it from the fetch handler. */
        response: Response;
    }

    /**
     * Accepts a websocket upgrade request inside an xmas:server handler. Throws a TypeError if
     * `request` has no `upgrade: websocket` or `sec-websocket-key` header. No options (no
     * subprotocol selection, no idle timeout); only works for requests the server is handling.
     */
    export function upgradeWebSocket(request: Request): WebSocketUpgrade;
}
