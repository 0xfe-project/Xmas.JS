// node:tls: present so that imports resolve; every socket, server and context it would hand out
// is refused where it is asked for. TLS in Xmas.JS runs inside fetch (trillium-client does the
// handshake, pooling and verification), so outgoing TLS is `https.request` / `fetch`, and a TLS
// server is `https.createServer`.
// Implementation: runtime/js/tls.js.

declare module "node:tls" {
  /**
   * Not supported: always throws an `Error` with code `ENOTSUP` and the message
   * `"node:tls: a TLS socket is not available: use https.request, which does TLS inside fetch"`.
   */
  function connect(...args: unknown[]): never;

  /** Same function as `connect`: always throws `ENOTSUP`. */
  const createConnection: typeof connect;

  /**
   * Not supported: always throws an `Error` with code `ENOTSUP` and the message
   * `"node:tls: a TLS server is not available: use https.createServer, which serves HTTP over TLS"`.
   */
  function createServer(...args: unknown[]): never;

  /**
   * Exists for `instanceof` and imports only. The constructor always throws an `Error` with code
   * `ENOTSUP` (`"node:tls: a TLS socket is not available: ..."`), so no instance ever exists.
   */
  class TLSSocket {
    /** @throws Error with code `ENOTSUP`, always. */
    constructor(...args: unknown[]);
  }

  /**
   * Exists for `instanceof` and imports only. The constructor always throws an `Error` with code
   * `ENOTSUP` (`"node:tls: a TLS context is not available: ..."`).
   */
  class SecureContext {
    /** @throws Error with code `ENOTSUP`, always. */
    constructor(...args: unknown[]);
  }

  /** `"TLSv1.2"`: informational; the TLS stack under fetch decides. */
  const DEFAULT_MIN_VERSION: "TLSv1.2";
  /** `"TLSv1.3"`: informational; the TLS stack under fetch decides. */
  const DEFAULT_MAX_VERSION: "TLSv1.3";
  /**
   * Always an empty frozen array: the trust store belongs to the TLS stack under fetch and is
   * not exposed.
   */
  const rootCertificates: readonly string[];

  const tls: typeof import("node:tls");
  export default tls;

  export {
    connect,
    createConnection,
    createServer,
    TLSSocket,
    SecureContext,
    DEFAULT_MIN_VERSION,
    DEFAULT_MAX_VERSION,
    rootCertificates,
  };
}

declare module "tls" {
  export * from "node:tls";
  export { default } from "node:tls";
}
