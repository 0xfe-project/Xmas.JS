// node:https: the client side of node:http with TLS, which this realm's fetch already does.
// There is no TLS server. Implementation: runtime/js/https.js.

declare module "node:https" {
  import { ClientRequest, IncomingMessage, RequestOptions as HttpRequestOptions } from "node:http";

  /**
   * `node:http`'s request options. Certificates are always verified by the TLS stack under
   * fetch; TLS options (ca, cert, key, servername, agent, ...) are ignored.
   */
  interface RequestOptions extends HttpRequestOptions {
    /**
     * Only `true` (the default) is accepted: `rejectUnauthorized: false` makes `request` / `get`
     * throw an `Error` with code `ENOTSUP`, since verification cannot be turned off.
     */
    rejectUnauthorized?: true;
  }

  /**
   * Issues a request through `node:http`'s `ClientRequest` (fetch underneath); call `end()` to
   * send it. With a URL plus options, the URL wins over `protocol`/`hostname`/`port`/`path` in
   * the options (method, headers, signal and auth still apply).
   *
   * Caveat: an options object alone defaults `protocol` to `"http:"`, as node:http does; set
   * `protocol: "https:"` (or pass a URL) to actually use TLS.
   * @throws Error with code `ENOTSUP` when `rejectUnauthorized` is `false`.
   */
  function request(url: string | URL, callback?: (response: IncomingMessage) => void): ClientRequest;
  function request(url: string | URL, options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;
  function request(options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;

  /** `request()` followed by `end()`. Same arguments and the same `ENOTSUP` refusal. */
  function get(url: string | URL, callback?: (response: IncomingMessage) => void): ClientRequest;
  function get(url: string | URL, options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;
  function get(options: RequestOptions, callback?: (response: IncomingMessage) => void): ClientRequest;

  /**
   * Not supported: always throws an `Error` with code `ENOTSUP` ("this runtime has no TLS
   * server"). Terminate TLS in front of a `node:http` server instead.
   */
  function createServer(...args: unknown[]): never;

  interface AgentOptions {
    keepAlive?: boolean;
    /** Recorded as `agent.maxSockets`. Default `Infinity`. */
    maxSockets?: number;
    [option: string]: unknown;
  }

  /**
   * Records its options and nothing else: every request shares fetch's one connection pool, and
   * `request` ignores `agent`.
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

  /** The module object; it also has `Server: undefined` (there is no HTTPS server class). */
  const https: typeof import("node:https") & { Server: undefined };
  export default https;

  export { RequestOptions, request, get, createServer, AgentOptions, Agent, globalAgent };
}

declare module "https" {
  export * from "node:https";
  export { default } from "node:https";
}
