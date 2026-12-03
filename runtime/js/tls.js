// node:tls: the module exists so an import resolves, and every socket it would hand out is refused.
//
// TLS in this runtime runs inside fetch (trillium-client owns the handshake, the pool and the
// verification) and inside node:https's server (a rustls acceptor in front of node:http). There
// is no raw TLS socket a caller can read and write, so connect/createServer/SecureContext report
// that where they are called. A stub socket
// would be worse than the refusal: it would look like a connection and drop bytes.

(function (global) {
  'use strict';

  function refuse(what, hint) {
    const error = new Error('node:tls: ' + what + ' is not available: ' + hint);
    error.code = 'ENOTSUP';
    return error;
  }

  const HINT = 'use https.request, which does TLS inside fetch';

  function connect() {
    throw refuse('a TLS socket', HINT);
  }

  function createServer() {
    throw refuse('a TLS server', 'use https.createServer, which serves HTTP over TLS');
  }

  class TLSSocket {
    constructor() {
      throw refuse('a TLS socket', HINT);
    }
  }

  class SecureContext {
    constructor() {
      throw refuse('a TLS context', HINT);
    }
  }

  const api = {
    connect,
    createConnection: connect,
    createServer,
    TLSSocket,
    SecureContext,
    DEFAULT_MIN_VERSION: 'TLSv1.2',
    DEFAULT_MAX_VERSION: 'TLSv1.3',
    // Empty on purpose: the trust store belongs to the TLS stack under fetch, not to this module.
    rootCertificates: Object.freeze([]),
  };
  api.default = api;
  global.__tls_module = api;
})(globalThis);
