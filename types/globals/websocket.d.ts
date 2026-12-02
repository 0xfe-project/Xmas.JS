// The global WebSocket (runtime/js/websocket.js).
//
// Xmas.JS's WebSocket is the SERVER side of a connection only: sockets come from
// `upgradeWebSocket(request)` in xmas:websocket (or `server.upgrade()` in xmas:server). There is no
// WebSocket client: the constructor takes an internal id, and `new WebSocket("wss://...")` does
// not connect anywhere.
//
// It is not an EventTarget: it has its own addEventListener/removeEventListener for the four event
// types, no dispatchEvent, and the events it hands out are plain objects (not Event instances).

/** Delivered to `onopen` / "open" listeners once the handshake is on the wire. */
interface WebSocketOpenEvent {
    readonly type: "open";
}

/** Delivered to `onmessage` / "message" listeners. */
interface WebSocketMessageEvent {
    readonly type: "message";
    /** A string for a text frame, an ArrayBuffer (a copy) for a binary frame. */
    readonly data: string | ArrayBuffer;
}

/** Delivered to `onclose` / "close" listeners, once. */
interface WebSocketCloseEvent {
    readonly type: "close";
    /** The code the peer sent (1005 if none), 1006 for a dropped connection, or the code passed to `close()`. */
    readonly code: number;
    /** The reason passed to `close()`; the peer's reason is not read and arrives as "". */
    readonly reason: string;
    readonly wasClean: boolean;
}

/** Delivered to `onerror` / "error" listeners when the connection fails; a close event follows. */
interface WebSocketErrorEvent {
    readonly type: "error";
    readonly message: string;
}

interface WebSocketEventMap {
    open: WebSocketOpenEvent;
    message: WebSocketMessageEvent;
    close: WebSocketCloseEvent;
    error: WebSocketErrorEvent;
}

/** A server-side WebSocket connection. */
interface WebSocket {
    /** 0 connecting, 1 open, 2 closing, 3 closed. */
    readyState: 0 | 1 | 2 | 3;
    /** The URL of the upgrade request. */
    url: string;
    /** The `sec-websocket-protocol` request header as sent, or "" (no negotiation is done). */
    protocol: string;
    /** Always "" (no extensions such as permessage-deflate). */
    extensions: string;
    /** Always "arraybuffer" in effect: binary messages arrive as ArrayBuffer whatever this is set to. */
    binaryType: "arraybuffer" | "blob";
    onopen: ((this: WebSocket, event: WebSocketOpenEvent) => void) | null;
    onmessage: ((this: WebSocket, event: WebSocketMessageEvent) => void) | null;
    onerror: ((this: WebSocket, event: WebSocketErrorEvent) => void) | null;
    onclose: ((this: WebSocket, event: WebSocketCloseEvent) => void) | null;
    /**
     * Queues a text frame (string) or a binary frame (bytes). Throws unless the socket is open.
     * Not backpressured: there is no `bufferedAmount`.
     */
    send(data: string | ArrayBuffer | ArrayBufferView): void;
    /** Sends a close frame with `code` (default 1000) and `reason`; does nothing once closing. */
    close(code?: number, reason?: string): void;
    /** Adds a listener function (no options, no `handleEvent` objects); duplicates are ignored. */
    addEventListener<K extends keyof WebSocketEventMap>(
        type: K,
        listener: (this: WebSocket, event: WebSocketEventMap[K]) => void,
    ): void;
    removeEventListener<K extends keyof WebSocketEventMap>(
        type: K,
        listener: (this: WebSocket, event: WebSocketEventMap[K]) => void,
    ): void;
}

/**
 * The WebSocket class, for `instanceof` checks. It has no usable constructor (sockets come from
 * `upgradeWebSocket`) and no CONNECTING/OPEN/CLOSING/CLOSED statics.
 */
declare var WebSocket: {
    readonly prototype: WebSocket;
    [Symbol.hasInstance](value: unknown): value is WebSocket;
};
