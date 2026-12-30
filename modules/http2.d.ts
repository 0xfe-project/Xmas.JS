// node:http2: client subset over Tokio + rustls + pure-Rust h2.
// Implementation: runtime/js/http2.js, runtime/src/modules/http2.rs.

declare module "node:http2" {
  import { EventEmitter } from "node:events";
  import { Duplex } from "node:stream";
  import { Pem } from "node:https";

  const sensitiveHeaders: unique symbol;

  interface IncomingHttpHeaders {
    [header: string]: string | string[] | undefined;
    [sensitiveHeaders]?: string[];
  }

  interface IncomingHttpStatusHeader {
    ":status"?: number;
  }

  interface OutgoingHttpHeaders {
    [header: string]: number | string | readonly string[] | undefined;
  }

  interface Settings {
    headerTableSize?: number;
    enablePush?: boolean;
    initialWindowSize?: number;
    maxFrameSize?: number;
    maxConcurrentStreams?: number;
    maxHeaderListSize?: number;
    maxHeaderSize?: number;
    enableConnectProtocol?: boolean;
  }

  interface ClientSessionOptions {
    ca?: Pem;
    cert?: Pem;
    key?: Pem;
    rejectUnauthorized?: boolean;
    servername?: string;
    settings?: Settings;
    pfx?: never;
    passphrase?: never;
    [option: string]: unknown;
  }

  interface ClientSessionRequestOptions {
    endStream?: boolean;
    exclusive?: boolean;
    parent?: number;
    weight?: number;
    waitForTrailers?: boolean;
  }

  interface Http2Socket {
    encrypted: boolean;
    destroyed: boolean;
    alpnProtocol: string | undefined;
    destroy(): this;
    setTimeout(msecs: number, callback?: () => void): this;
    setNoDelay(noDelay?: boolean): this;
    ref(): this;
    unref(): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  class Http2Stream extends Duplex {
    readonly id: number;
    readonly session: Http2Session;
    readonly sentHeaders: OutgoingHttpHeaders;
    readonly rstCode: number;
    readonly closed: boolean;
    readonly destroyed: boolean;
    readonly aborted: boolean;
    readonly endAfterHeaders: boolean;

    close(code?: number, callback?: () => void): void;
    close(callback: () => void): void;
    setTimeout(msecs: number, callback?: () => void): this;

    on(event: "aborted" | "close" | "end" | "finish" | "drain" | "timeout", listener: () => void): this;
    on(event: "data", listener: (chunk: Buffer) => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: "trailers", listener: (headers: IncomingHttpHeaders, flags: number) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: "aborted" | "close" | "end" | "finish" | "drain" | "timeout", listener: () => void): this;
    once(event: "data", listener: (chunk: Buffer) => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: "trailers", listener: (headers: IncomingHttpHeaders, flags: number) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  class ClientHttp2Stream extends Http2Stream {
    readonly session: ClientHttp2Session;

    on(
      event: "response",
      listener: (headers: IncomingHttpHeaders & IncomingHttpStatusHeader, flags: number) => void,
    ): this;
    on(event: "aborted" | "close" | "end" | "finish" | "drain" | "timeout", listener: () => void): this;
    on(event: "data", listener: (chunk: Buffer) => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: "trailers", listener: (headers: IncomingHttpHeaders, flags: number) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(
      event: "response",
      listener: (headers: IncomingHttpHeaders & IncomingHttpStatusHeader, flags: number) => void,
    ): this;
    once(event: "aborted" | "close" | "end" | "finish" | "drain" | "timeout", listener: () => void): this;
    once(event: "data", listener: (chunk: Buffer) => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: "trailers", listener: (headers: IncomingHttpHeaders, flags: number) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  class Http2Session extends EventEmitter {
    readonly connecting: boolean;
    readonly closed: boolean;
    readonly destroyed: boolean;
    readonly alpnProtocol: string | undefined;
    readonly encrypted: boolean;
    readonly type: number;
    readonly socket: Http2Socket;

    ping(callback: (err: Error | null, duration: number, payload: Buffer) => void): boolean;
    ping(
      payload: Uint8Array | ArrayBufferView,
      callback: (err: Error | null, duration: number, payload: Buffer) => void,
    ): boolean;
    close(callback?: () => void): void;
    destroy(error?: Error, code?: number): void;
    destroy(code: number): void;
    ref(): this;
    unref(): this;
    setTimeout(msecs: number, callback?: () => void): this;

    on(event: "connect", listener: (session: this, socket: Http2Socket) => void): this;
    on(event: "close" | "timeout", listener: () => void): this;
    on(event: "error", listener: (error: Error) => void): this;
    on(event: "goaway", listener: (errorCode: number, lastStreamID: number, opaqueData: Buffer) => void): this;
    on(event: "frameError", listener: (type: number, code: number, id: number) => void): this;
    on(event: string | symbol, listener: (...args: any[]) => void): this;
    once(event: "connect", listener: (session: this, socket: Http2Socket) => void): this;
    once(event: "close" | "timeout", listener: () => void): this;
    once(event: "error", listener: (error: Error) => void): this;
    once(event: "goaway", listener: (errorCode: number, lastStreamID: number, opaqueData: Buffer) => void): this;
    once(event: "frameError", listener: (type: number, code: number, id: number) => void): this;
    once(event: string | symbol, listener: (...args: any[]) => void): this;
  }

  class ClientHttp2Session extends Http2Session {
    request(headers?: OutgoingHttpHeaders, options?: ClientSessionRequestOptions): ClientHttp2Stream;
  }

  interface Http2Constants {
    readonly NGHTTP2_SESSION_SERVER: 0;
    readonly NGHTTP2_SESSION_CLIENT: 1;
    readonly NGHTTP2_STREAM_STATE_IDLE: 1;
    readonly NGHTTP2_STREAM_STATE_OPEN: 2;
    readonly NGHTTP2_STREAM_STATE_RESERVED_LOCAL: 3;
    readonly NGHTTP2_STREAM_STATE_RESERVED_REMOTE: 4;
    readonly NGHTTP2_STREAM_STATE_HALF_CLOSED_LOCAL: 5;
    readonly NGHTTP2_STREAM_STATE_HALF_CLOSED_REMOTE: 6;
    readonly NGHTTP2_STREAM_STATE_CLOSED: 7;
    readonly NGHTTP2_FLAG_NONE: 0;
    readonly NGHTTP2_FLAG_END_STREAM: 1;
    readonly NGHTTP2_FLAG_END_HEADERS: 4;
    readonly NGHTTP2_FLAG_ACK: 1;
    readonly NGHTTP2_FLAG_PADDED: 8;
    readonly NGHTTP2_FLAG_PRIORITY: 32;
    readonly NGHTTP2_SETTINGS_HEADER_TABLE_SIZE: 1;
    readonly NGHTTP2_SETTINGS_ENABLE_PUSH: 2;
    readonly NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS: 3;
    readonly NGHTTP2_SETTINGS_INITIAL_WINDOW_SIZE: 4;
    readonly NGHTTP2_SETTINGS_MAX_FRAME_SIZE: 5;
    readonly NGHTTP2_SETTINGS_MAX_HEADER_LIST_SIZE: 6;
    readonly NGHTTP2_SETTINGS_ENABLE_CONNECT_PROTOCOL: 8;
    readonly DEFAULT_SETTINGS_HEADER_TABLE_SIZE: 4096;
    readonly DEFAULT_SETTINGS_ENABLE_PUSH: 1;
    readonly DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS: 4294967295;
    readonly DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE: 65535;
    readonly DEFAULT_SETTINGS_MAX_FRAME_SIZE: 16384;
    readonly DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE: 65535;
    readonly DEFAULT_SETTINGS_ENABLE_CONNECT_PROTOCOL: 0;
    readonly NGHTTP2_NO_ERROR: 0;
    readonly NGHTTP2_PROTOCOL_ERROR: 1;
    readonly NGHTTP2_INTERNAL_ERROR: 2;
    readonly NGHTTP2_FLOW_CONTROL_ERROR: 3;
    readonly NGHTTP2_SETTINGS_TIMEOUT: 4;
    readonly NGHTTP2_STREAM_CLOSED: 5;
    readonly NGHTTP2_FRAME_SIZE_ERROR: 6;
    readonly NGHTTP2_REFUSED_STREAM: 7;
    readonly NGHTTP2_CANCEL: 8;
    readonly NGHTTP2_COMPRESSION_ERROR: 9;
    readonly NGHTTP2_CONNECT_ERROR: 10;
    readonly NGHTTP2_ENHANCE_YOUR_CALM: 11;
    readonly NGHTTP2_INADEQUATE_SECURITY: 12;
    readonly NGHTTP2_HTTP_1_1_REQUIRED: 13;
    readonly NGHTTP2_ERR_FRAME_SIZE_ERROR: -522;
    readonly NGHTTP2_DEFAULT_WEIGHT: 16;
    readonly HTTP2_HEADER_STATUS: ":status";
    readonly HTTP2_HEADER_METHOD: ":method";
    readonly HTTP2_HEADER_AUTHORITY: ":authority";
    readonly HTTP2_HEADER_SCHEME: ":scheme";
    readonly HTTP2_HEADER_PATH: ":path";
    readonly HTTP2_HEADER_PROTOCOL: ":protocol";
    readonly [name: string]: string | number;
  }

  const constants: Http2Constants;

  function getDefaultSettings(): Settings;

  function connect(
    authority: string | URL,
    listener?: (session: ClientHttp2Session, socket: Http2Socket) => void,
  ): ClientHttp2Session;
  function connect(
    authority: string | URL,
    options?: ClientSessionOptions,
    listener?: (session: ClientHttp2Session, socket: Http2Socket) => void,
  ): ClientHttp2Session;

  const http2: typeof import("node:http2");
  export default http2;

  export {
    IncomingHttpHeaders,
    IncomingHttpStatusHeader,
    OutgoingHttpHeaders,
    Settings,
    ClientSessionOptions,
    ClientSessionRequestOptions,
    Http2Socket,
    Http2Constants,
    Http2Stream,
    ClientHttp2Stream,
    Http2Session,
    ClientHttp2Session,
    sensitiveHeaders,
    constants,
    getDefaultSettings,
    connect,
  };
}

declare module "http2" {
  export * from "node:http2";
  export { default } from "node:http2";
}
