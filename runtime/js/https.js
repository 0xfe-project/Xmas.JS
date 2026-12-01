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
   * arguments, and the same answer, as node:http's. node:http takes (input, callback) and reads the
   * headers off the options object, so a url and an options object are folded into one here.
   */
  function request(input, options, callback) {
    if (typeof options === 'function') {
      callback = options;
      options = undefined;
    }
    const settings = options !== null && typeof options === 'object' ? options : {};
    const optionsish = input !== null && typeof input === 'object' && !(input instanceof URL);
    refuseInsecure(optionsish ? input : settings);
    const target = optionsish ? secure(input) : { url: String(input), ...settings };
    return http.request(target, callback);
  }

  /**
   * An options object without a protocol is an https request on 443, as in Node. node:http's own
   * default is http: on 80, so the defaults are filled in here, on a copy, and node:http keeps its
   * own. A url string or URL carries its scheme and needs nothing.
   */
  function secure(options) {
    if (typeof options.url === 'string') return options;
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
