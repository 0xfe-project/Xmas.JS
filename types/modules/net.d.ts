// node:net: TCP and local-domain (unix socket / named pipe) sockets, over the runtime's native
// socket layer. Implementation: runtime/js/net.js, runtime/src/modules/net.rs.

/**
 * Reports whether `input` is an IP address: `4` for an IPv4 address, `6` for an IPv6 address,
 * `0` otherwise. Installed on the global object by Xmas.JS (Node only has it on `node:net`).
 * The address is parsed strictly (Rust's `Ipv4Addr` / `Ipv6Addr`): no zone ids, no leading zeros.
 */
declare function isIP(input: string): 0 | 4 | 6;
/** Whether `input` is an IPv4 address in dotted-quad form. Global in Xmas.JS. */
declare function isIPv4(input: string): boolean;
/** Whether `input` is an IPv6 address. Zone ids (`fe80::1%eth0`) are not accepted. Global in Xmas.JS. */
declare function isIPv6(input: string): boolean;

declare module "node:net" {
  import { EventEmitter } from "node:events";
  import { Duplex } from "node:stream";

  /** A bound or connected TCP endpoint, as `address()` reports it. */
  interface AddressInfo {
    address: string;
    family: "IPv4" | "IPv6";
    port: number;
  }

  interface SocketConstructorOptions {
    /**
     * Keep the writable side open after the peer ends its side. Default `false`: when the peer
     * ends, this socket ends too.
     */
    allowHalfOpen?: boolean;
    /**
     * Not supported: passing a numeric `fd` makes the constructor throw an `Error` with code
     * `ENOTSUP`. Xmas.JS only drives sockets it created itself.
     */
    fd?: number;
  }

  /** Where `connect()` goes: a TCP host and port, or a local-domain socket path. */
  interface TcpConnectOptions {
    /** Port to connect to. Must be numeric, or `connect` throws `ERR_INVALID_ARG_VALUE`. */
    port: number;
    /** Host name or address. Default `"localhost"`. */
    host?: string;
    /** Not honoured; any other Node option (localAddress, family, timeout, ...) is ignored too. */
    path?: undefined;
  }

  interface IpcConnectOptions {
    /** Path of the local-domain socket to connect to. */
    path: string;
  }

  type SocketConnectOpts = TcpConnectOptions | IpcConnectOptions;

  /**
   * Options accepted by `net.connect` / `net.createConnection`: the connect target plus the
   * socket constructor options (`allowHalfOpen`).
   */
  type NetConnectOpts = SocketConnectOpts & SocketConstructorOptions;

  /**
   * A TCP or local-domain socket. It is a `Duplex` from `node:stream`, so `pipe()`, the
   * async iterator and `readline` work over it; chunks read are `Buffer`s.
   *
   * Events beyond the stream ones: `'connect'` and `'ready'` once connected, `'timeout'` after
   * `setTimeout` idle time, and a single `'close'` (with `hadError`) once both halves are done or
   * the socket is destroyed. Errors carry a Node `code` (`ECONNREFUSED`, `EADDRINUSE`,
   * `ENOTFOUND`, ...) and `syscall`.
   */
  class Socket extends Duplex {
    /** @throws Error with code `ENOTSUP` when `options.fd` is a number. */
    constructor(options?: SocketConstructorOptions);

    /** `true` while a `connect()` is in flight. */
    connecting: boolean;
    /** `true` until the connection is established. */
    pending: boolean;
    /** Whether the writable side stays open after the peer ends. */
    allowHalfOpen: boolean;
    /** The `net.Server` that accepted this socket, or `null` for a client socket. */
    server: Server | null;
    /** Peer address (the socket path for a local-domain socket); `undefined` until connected. */
    remoteAddress: string | undefined;
    /** `"IPv4"`, `"IPv6"`, or `"unix"` for a local-domain socket; `undefined` until connected. */
    remoteFamily: "IPv4" | "IPv6" | "unix" | undefined;
    /** Peer port; `undefined` until connected and for local-domain sockets. */
    remotePort: number | undefined;
    localAddress: string | undefined;
    localFamily: "IPv4" | "IPv6" | "unix" | undefined;
    localPort: number | undefined;

    /**
     * Opens the connection. `'connect'` (and the optional listener) fires when it is up; a
     * failure destroys the socket with the error. Writes and reads issued before then wait.
     * @throws `ERR_SOCKET_ALREADY_CONNECTED` if connected or connecting already;
     *   `ERR_INVALID_ARG_VALUE` if the port is not numeric.
     */
    connect(options: SocketConnectOpts, connectionListener?: () => void): this;
    connect(port: number, host?: string, connectionListener?: () => void): this;
    connect(path: string, connectionListener?: () => void): this;

    /**
     * The local address: `AddressInfo` for TCP, the path string for a local-domain socket,
     * `null` when not connected (Node returns `{}` there).
     */
    address(): AddressInfo | string | null;
    /** Sets TCP_NODELAY on the real socket (once connected). Default `true`. */
    setNoDelay(noDelay?: boolean): this;
    /** Sets SO_KEEPALIVE (and the initial delay in ms) on the real socket, once connected. */
    setKeepAlive(enable?: boolean, initialDelay?: number): this;
    /**
     * Emits `'timeout'` after `ms` of no reads or writes; `0` disarms it. The socket is not
     * closed: that is the listener's job, as in Node.
     */
    setTimeout(ms: number, callback?: () => void): this;
    /**
     * Bookkeeping only: the runtime keeps the process alive for any parked socket operation
     * regardless. The flag does reach the idle-timeout timer.
     */
    ref(): this;
    /** See `ref()`: does not let the process exit while the socket is open. */
    unref(): this;
    /** Closes the connection now; `'close'` follows with `hadError === !!error`. */
    destroy(error?: Error): this;

    on(event: "connect" | "ready" | "timeout" | "end", listener: () => void): this;
    on(event: "close", listener: (hadError: boolean) => void): this;
    on(event: "data", listener: (chunk: Buffer) => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: "connect" | "ready" | "timeout" | "end", listener: () => void): this;
    once(event: "close", listener: (hadError: boolean) => void): this;
    once(event: "data", listener: (chunk: Buffer) => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  /** `net.Stream` is the same class as `net.Socket`. */
  export { Socket as Stream };

  interface ServerOptions {
    /** Passed to every accepted socket. Default `false`. Other Node options are ignored. */
    allowHalfOpen?: boolean;
  }

  interface ListenOptions {
    /** Port to bind; `0` (default) picks a free one. */
    port?: number;
    /** Address to bind. Default `"0.0.0.0"` (IPv4 only). */
    host?: string;
    /** A local-domain socket path; when set, `port` and `host` are ignored. */
    path?: string;
  }

  /**
   * A TCP or local-domain listener. Emits `'listening'`, `'connection'` with a `Socket`,
   * `'error'` (bind failures carry `code`, e.g. `EADDRINUSE`, and `syscall: "bind"`), and
   * `'close'` once closed and every accepted socket has closed.
   */
  class Server extends EventEmitter {
    constructor(connectionListener?: (socket: Socket) => void);
    constructor(options?: ServerOptions, connectionListener?: (socket: Socket) => void);

    allowHalfOpen: boolean;
    /** When set, connections beyond this many are accepted and destroyed at once. */
    maxConnections: number | undefined;
    listening: boolean;

    /**
     * Binds and starts accepting. A numeric-looking string is a port, any other string is a
     * local-domain socket path. `backlog` is ignored.
     * @throws `ERR_SERVER_ALREADY_LISTEN` if already listening.
     */
    listen(port?: number, host?: string, backlog?: number, listeningListener?: () => void): this;
    listen(port: number, host: string, listeningListener?: () => void): this;
    listen(port: number, listeningListener?: () => void): this;
    listen(path: string, listeningListener?: () => void): this;
    listen(options: ListenOptions, listeningListener?: () => void): this;
    listen(listeningListener?: () => void): this;

    /**
     * Stops accepting; `'close'` (and `callback`) follows once every accepted socket has
     * closed. Calling it on a server that never listened emits `'error'` with
     * `ERR_SERVER_NOT_RUNNING` instead, and `callback` is not called.
     */
    close(callback?: () => void): this;
    /** The bound address, the socket path for a local-domain server, or `null` when not listening. */
    address(): AddressInfo | string | null;
    /** Calls back (on a later turn) with the number of open accepted sockets. */
    getConnections(callback: (error: Error | null, count: number) => void): this;
    /** Bookkeeping only: a listening server keeps the process alive regardless. */
    ref(): this;
    /** Bookkeeping only: does not let the process exit while the server listens. */
    unref(): this;

    on(event: "listening" | "close", listener: () => void): this;
    on(event: "connection", listener: (socket: Socket) => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: "listening" | "close", listener: () => void): this;
    once(event: "connection", listener: (socket: Socket) => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  /** Creates a `Server`; `connectionListener` is added for `'connection'`. */
  function createServer(connectionListener?: (socket: Socket) => void): Server;
  function createServer(options?: ServerOptions, connectionListener?: (socket: Socket) => void): Server;

  /** Creates a `Socket` and connects it (see `Socket.connect`). */
  function connect(options: NetConnectOpts, connectionListener?: () => void): Socket;
  function connect(port: number, host?: string, connectionListener?: () => void): Socket;
  function connect(path: string, connectionListener?: () => void): Socket;

  /** Same function as `connect`. */
  const createConnection: typeof connect;

  /** The global `isIP`. */
  var isIP: typeof globalThis.isIP;
  /** The global `isIPv4`. */
  var isIPv4: typeof globalThis.isIPv4;
  /** The global `isIPv6`. */
  var isIPv6: typeof globalThis.isIPv6;

  const net: typeof import("node:net");
  export default net;

  export {
    AddressInfo,
    SocketConstructorOptions,
    TcpConnectOptions,
    IpcConnectOptions,
    SocketConnectOpts,
    NetConnectOpts,
    Socket,
    ServerOptions,
    ListenOptions,
    Server,
    createServer,
    connect,
    createConnection,
    isIP,
    isIPv4,
    isIPv6,
  };
}

declare module "net" {
  export * from "node:net";
  export { default } from "node:net";
}
