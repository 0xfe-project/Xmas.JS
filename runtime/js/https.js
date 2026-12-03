// node:https: node:http with TLS on both sides.
//
// The client: TLS is not in the JS layer here. The runtime's fetch owns it (trillium-client does
// the handshake and the pool), so a request whose URL says https is already a TLS request, and
// request, get and the whole response surface are node:http's. The TLS options Node reads off a
// request -- ca, cert, key, rejectUnauthorized, also through an agent's options -- are handed to
// fetch with that one request (http.js tlsWire), which gives it a client of its own for them.
//
// The server: node:http's server, with a TLS acceptor between the listening socket and trillium's
// HTTP/1.1 parser (modules/http.rs). The certificate and key are checked when the server is
// created, so a key this runtime cannot sign with is an error at createServer and not a failed
// handshake later. What is not here: pfx, passphrase-protected keys, SNICallback, ALPN beyond
// http/1.1, session tickets and the per-connection TLS events (secureConnection, tlsClientError).

(function (global) {
  'use strict';

  const http = global.__http_module;
  if (!http) throw new Error('node:https: node:http is not installed');

  /**
   * https.request(url[, options][, callback]), and https.request(options[, callback]) - the same
   * arguments, folded the same way, as node:http's: the url becomes options and the options given
   * beside it override any field of it. Only the defaults differ.
   */
  function request(input, options, callback) {
    [options, callback] = http.__clientArgs(input, options, callback);
    return http.request(secure(options), callback);
  }

  /**
   * Options without a protocol are an https request on 443 (or their defaultPort), as in Node.
   * node:http's own default is http: on 80, so the defaults are filled in here, on a copy, and
   * node:http keeps its own. A url string or URL has already been folded into options carrying
   * its scheme.
   */
  function secure(options) {
    const protocol = options.protocol === undefined || options.protocol === null ? 'https:' : options.protocol;
    const target = { ...options, protocol };
    if (protocol === 'https:' && (options.port === undefined || options.port === null)) {
      target.port = options.defaultPort ?? 443;
    }
    return target;
  }

  function get(input, options, callback) {
    const req = request(input, options, callback);
    req.end();
    return req;
  }

  // The options a TLS server is refused over, rather than started without.
  const UNSUPPORTED = ['pfx', 'passphrase', 'SNICallback'];

  /**
   * https.Server: node:http's Server whose connections are TLS. key and cert are PEM (a string, a
   * Buffer, or an array of them; cert may be a chain). With requestCert the client is asked for a
   * certificate, checked against ca; rejectUnauthorized (default true) decides whether a client
   * without a valid one is turned away.
   */
  class Server extends http.Server {
    constructor(options, listener) {
      if (typeof options === 'function') {
        listener = options;
        options = {};
      }
      options = options || {};
      super(listener);
      // A server that cannot be configured must not stay registered with node:http.
      try {
        for (const name of UNSUPPORTED) {
          if (options[name] !== undefined) {
            const error = new Error('node:https: the ' + name + ' option is not supported');
            error.code = 'ENOTSUP';
            throw error;
          }
        }
        const key = http.__pemText(options.key, 'key');
        const cert = http.__pemText(options.cert, 'cert');
        if (key === undefined || cert === undefined) {
          const error = new TypeError('node:https: createServer needs both key and cert');
          error.code = 'ERR_INVALID_ARG_VALUE';
          throw error;
        }
        const ca = http.__pemText(options.ca, 'ca');
        // Throws when the key or a certificate cannot be used, which is what Node does here too.
        __https_configure(
          this._id,
          key,
          cert,
          ca ?? '',
          options.requestCert === true,
          options.rejectUnauthorized !== false,
        );
      } catch (error) {
        this.close();
        throw error;
      }
      this._secure = true;
    }
  }

  function createServer(options, listener) {
    return new Server(options, listener);
  }

  /** An Agent records its options; its TLS ones (ca, cert, key, rejectUnauthorized) apply to its requests. */
  class Agent {
    constructor(options) {
      this.options = options || {};
      this.maxSockets = this.options.maxSockets === undefined ? Infinity : this.options.maxSockets;
      this.destroyed = false;
    }

    destroy() {
      this.destroyed = true;
    }
  }

  const api = {
    request,
    get,
    createServer,
    Agent,
    globalAgent: new Agent({ keepAlive: true }),
    Server,
    STATUS_CODES: http.STATUS_CODES,
    METHODS: http.METHODS,
  };
  api.default = api;
  global.__https_module = api;
})(globalThis);
