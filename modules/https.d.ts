// node:https: node:http with TLS. The client is this realm's fetch, given the request's TLS
// options; the server is node:http's server with a rustls acceptor in front of it.
// Implementation: runtime/js/https.js, runtime/src/host/tls.rs.

declare module "node:https" {
  import {
    ClientRequest,
    IncomingMessage,
    RequestListener,
    RequestOptions as HttpRequestOptions,
    Server as HttpServer,
  } from "node:http";

  /** PEM text: a string, a Buffer / Uint8Array, or an array of them (a chain, a CA list). */
  type Pem = string | Uint8Array | ReadonlyArray<string | Uint8Array>;

  /**
   * `node:http`'s request options plus the TLS ones fetch can honour for one request. Also read
   * from `agent.options` when the request does not set them. Other TLS options (servername,
   * ciphers, checkServerIdentity, ...) are ignored; `pfx` and `passphrase` throw `ENOTSUP`.
   */
  interface RequestOptions extends HttpRequestOptions {
    /** Trust these CAs instead of the compiled-in web roots (as in Node, they replace them). */
    ca?: Pem;
    /** A client certificate (chain), presented when the server asks for one. Needs `key`. */
    cert?: Pem;
    /** The client certificate's private key (unencrypted PEM). Needs `cert`. */
    key?: Pem;
    /**
     * `false` accepts any server certificate (self-signed, expired, other host). The server must
     * still prove it holds the certificate's key. Default `true`.
     */
    rejectUnauthorized?: boolean;
    /** Not supported: throws `ENOTSUP`. */
    pfx?: never;
    /** Not supported (encrypted keys): throws `ENOTSUP`. */
    passphrase?: never;
  }

  /**
   * What `createServer` takes. The key types a server can sign with are RSA (PKCS#1 or PKCS#8),
   * ECDSA P-256 / P-384 (SEC1 or PKCS#8) and Ed25519 (PKCS#8). TLS 1.2 and 1.3, ALPN `http/1.1`.
   *
   * Not supported, and throwing `ENOTSUP` when given: `pfx`, `passphrase` (encrypted keys),
   * `SNICallback`. Ignored: `ciphers`, `ecdhCurve`, `honorCipherOrder`, `secureOptions`,
   * `sessionTimeout`, `ticketKeys`, `minVersion` / `maxVersion`, `ALPNProtocols`, `crl`, `dhparam`.
   */
  interface ServerOptions {
    /** The server's private key, unencrypted PEM. Required. An array uses its first key. */
    key: Pem;
    /** The certificate chain, leaf first, PEM. Required. Must match `key`. */
    cert: Pem;
    /** CAs that client certificates are checked against (with `requestCert`). */
    ca?: Pem;
    /** Ask clients for a certificate. Needs `ca`. Default `false`. */
    requestCert?: boolean;
    /**
     * With `requestCert`: refuse a client without a valid certificate (`true`, default) or let it
     * in without one (`false`).
     */
    rejectUnauthorized?: boolean;
    pfx?: never;
    passphrase?: never;
    SNICallback?: never;
    [option: string]: unknown;
  }

  /**
   * node:http's `Server`, whose connections are TLS. `listen(0)` binds a free port and
   * `address().port` reports it. On the server side `request.socket.encrypted` is `true`.
   * No `'secureConnection'`, `'tlsClientError'`, `setSecureContext` or session events.
   */
  class Server extends HttpServer {
    /**
     * @throws TypeError when `key` or `cert` is missing; Error when either cannot be read, the key
     * is of a type this runtime cannot sign with, or it does not match the certificate; Error with
     * code `ENOTSUP` for `pfx`, `passphrase` or `SNICallback`.
     */
    constructor(options: ServerOptions, requestListener?: RequestListener);
  }

  /** `new Server(options, requestListener)`. */
  function createServer(options: ServerOptions, requestListener?: RequestListener): Server;

  /**
   * Issues a request through `node:http`'s `ClientRequest` (fetch underneath); call `end()` to
   * send it. With a URL plus options, the URL wins over `protocol`/`hostname`/`port`/`path` in
   * the options (method, headers, signal and auth still apply).
   *
   * Caveat: an options object alone defaults `protocol` to `"http:"`, as node:http does; set
   * `protocol: "https:"` (or pass a URL) to actually use TLS.
   * @throws Error with code `ENOTSUP` when `pfx` or `passphrase` is given.
   */
  function request(url: string | URL, callback?: (response: IncomingMessage) => void): ClientRequest;
  function request(url: string | URL, options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;
  function request(options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;

  /** `request()` followed by `end()`. Same arguments. */
  function get(url: string | URL, callback?: (response: IncomingMessage) => void): ClientRequest;
  function get(url: string | URL, options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;
  function get(options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;

  interface AgentOptions {
    keepAlive?: boolean;
    /** Recorded as `agent.maxSockets`. Default `Infinity`. */
    maxSockets?: number;
    [option: string]: unknown;
  }

  /**
   * Records its options: requests share fetch's connection pools, and an agent's TLS options
   * (`ca`, `cert`, `key`, `rejectUnauthorized`) apply to the requests made with it.
   */
  class Agent {
    constructor(options?: AgentOptions);
    options: AgentOptions;
    maxSockets: number;
    destroyed: boolean;
    /** Only sets `destroyed`. */
    destroy(): void;
  }

  /** An `Agent` created with `{ keepAlive: true }`. */
  const globalAgent: Agent;

  export { STATUS_CODES, METHODS } from "node:http";

  /** The module object. */
  const https: typeof import("node:https");
  export default https;

  export {
    Pem,
    RequestOptions,
    ServerOptions,
    Server,
    request,
    get,
    createServer,
    AgentOptions,
    Agent,
    globalAgent,
  };
}

declare module "https" {
  export * from "node:https";
  export { default } from "node:https";
}
