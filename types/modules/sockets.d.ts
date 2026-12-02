// cloudflare:sockets and sockets: TCP (and Unix-socket) streams in the WinterCG sockets shape,
// plus a UDPSocket (runtime/js/sockets.js, runtime/docs/sockets.md).
//
// No TLS: `secureTransport` other than "off" throws a TypeError synchronously, and
// `startTls()` returns a rejected promise. `allowHalfOpen` and other options are not read.

declare module "cloudflare:sockets" {
    /** A TCP host and port (1-65535 for connect, 0-65535 for listen), or a Unix socket path. */
    export type SocketAddress =
        | { hostname: string; port: number; path?: undefined }
        | { path: string; hostname?: undefined; port?: undefined };

    export interface SocketOptions {
        /** Only "off" (or absent) works; "on" and "starttls" throw a TypeError: there is no TLS. */
        secureTransport?: "off" | "on" | "starttls";
        /** Not read. */
        allowHalfOpen?: boolean;
    }

    export interface SocketInfo {
        remoteAddress: string;
        localAddress: string;
    }

    /** A connected TCP (or Unix) socket. A plain object, not a class. */
    export interface Socket {
        /** Bytes from the peer, one chunk per read (up to 16 KiB). Ends when the peer closes. */
        readonly readable: ReadableStream<Uint8Array>;
        /** Bytes to the peer; `writable.close()` half-closes (sends FIN). */
        readonly writable: WritableStream<ArrayBuffer | ArrayBufferView | string>;
        /** Resolves once connected; rejects if the connection failed. */
        readonly opened: Promise<SocketInfo>;
        /** Resolves when the socket is closed (by `close()`, cancel/abort, or the peer). Never rejects. */
        readonly closed: Promise<void>;
        /** Closes both directions. */
        close(): Promise<void>;
        /** Not supported: always returns a promise rejected with a TypeError. */
        startTls(): Promise<never>;
    }

    /**
     * Opens a TCP connection to `{ hostname, port }`, or a Unix domain socket at `{ path }`
     * (Windows named pipes are not supported). The "host:port" string form is not accepted.
     * Throws a TypeError synchronously for a bad address or `secureTransport` other than "off".
     */
    export function connect(address: SocketAddress, options?: SocketOptions): Socket;

    /** One connection accepted by a listener. */
    export interface AcceptedSocket {
        readonly readable: ReadableStream<Uint8Array>;
        readonly writable: WritableStream<ArrayBuffer | ArrayBufferView | string>;
        readonly remoteAddress: string;
        readonly localAddress: string;
        close(): Promise<void>;
    }

    export interface ListenerInfo {
        localAddress: string;
        /** Absent for a Unix socket listener. */
        localPort?: number;
    }

    /** A listening socket (an Xmas.JS extension, not in the WinterCG proposal). */
    export interface Listener {
        /** Waits for the next connection; resolves null once the listener is closed. */
        accept(): Promise<AcceptedSocket | null>;
        /** Resolves with the bound address (port 0 is replaced by the real one). */
        readonly opened: Promise<ListenerInfo>;
        readonly closed: Promise<void>;
        close(): Promise<void>;
    }

    /**
     * Listens on `{ hostname, port }` (port 0 picks a free one) or a Unix socket `{ path }`.
     * `secureTransport` other than "off" throws a TypeError.
     */
    export function listen(address: SocketAddress, options?: SocketOptions): Listener;

    export interface UDPSocketOptions {
        remoteAddress: string;
        remotePort: number;
        /** Local address to bind; default chosen by the OS. */
        localAddress?: string;
        /** Local port to bind; default 0 (any). */
        localPort?: number;
    }

    export interface UDPSocketInfo {
        localAddress: string;
        localPort: number;
    }

    /**
     * A connected UDP socket with one peer (an Xmas.JS extension). Each read is one datagram and
     * each write sends one datagram (over 65507 bytes is a RangeError). No broadcast, multicast or
     * receiving from other peers; `writable.close()` does nothing; `close()` ends the readable.
     */
    export interface UDPSocket {
        readonly readable: ReadableStream<Uint8Array>;
        readonly writable: WritableStream<ArrayBuffer | ArrayBufferView | string>;
        readonly opened: Promise<UDPSocketInfo>;
        readonly closed: Promise<void>;
        close(): Promise<void>;
    }

    export var UDPSocket: {
        prototype: UDPSocket;
        /** Throws a TypeError for a missing/invalid remote address or out-of-range ports. */
        new (options: UDPSocketOptions): UDPSocket;
    };

    /** `{ connect, listen, UDPSocket }`. */
    const sockets: {
        connect: typeof connect;
        listen: typeof listen;
        UDPSocket: typeof UDPSocket;
    };
    export default sockets;
}

declare module "sockets" {
    export * from "cloudflare:sockets";
    export { default } from "cloudflare:sockets";
}
