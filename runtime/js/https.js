// node:https: the https side of node:http.
//
// What differs between http and https in Node is TLS, and TLS is not in the JS layer here: the
// runtime's fetch owns it (trillium-client does the handshake, its own pool and its own
// verification), so a request whose URL says https is already a TLS request. request, get and the
// whole response surface are therefore the node:http ones, unchanged.
//
// What is not here: a TLS server. Listening with a certificate needs a TLS acceptor on the socket
// this runtime accepts on, and there is not one; createServer reports that instead of accepting
// connections it could not encrypt.
//
// One option is refused rather than ignored: rejectUnauthorized: false. A caller that passes it is
// asking to skip certificate verification, and the fetch underneath cannot do that per request, so
// answering with a working request would be answering a question nobody asked.

(function (global) {
  'use strict';

  const http = global.__http_module;
  if (!http) throw new Error('node:https: node:http is not installed');

  function refuseInsecure(options) {
    if (!options || options.rejectUnauthorized !== false) return;
    const error = new Error(
      'node:https: rejectUnauthorized: false is not supported: this runtime verifies TLS certificates',
    );
    error.code = 'ENOTSUP';
    throw error;
  }

  /**
   * https.request(url[, options][, callback]), and https.request(options[, callback]) - the same
   * arguments, folded the same way, as node:http's: the url becomes options and the options given
   * beside it override any field of it. Only the default protocol differs.
   */
  function request(input, options, callback) {
    [options, callback] = http.__clientArgs(input, options, callback);
    refuseInsecure(options);
    if (options.protocol === undefined) {
      options = { ...options, protocol: 'https:' };
    }
    return http.request(options, callback);
  }

  function get(input, options, callback) {
    const req = request(input, options, callback);
    req.end();
    return req;
  }

  function createServer() {
    const error = new Error(
      'node:https: this runtime has no TLS server. Terminate TLS in front of a node:http server, ' +
        'or serve plaintext.',
    );
    error.code = 'ENOTSUP';
    throw error;
  }

  /** There is one shared pool, the fetch one, so an Agent only records what it was told. */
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
    Server: undefined,
    STATUS_CODES: http.STATUS_CODES,
    METHODS: http.METHODS,
  };
  api.default = api;
  global.__https_module = api;
})(globalThis);
