// node:http: the JS half of Node's server, over the Rust dispatcher.
//
// Rust parses the request with trillium and calls __http_dispatch with the parts already read.
// This file builds an IncomingMessage and a ServerResponse out of them and calls the app's
// listener. The answer goes back through the same slot xmas:server uses: __http_respond for a body
// already in hand, __http_stream plus __http_chunk for one written as it is produced (an MCP
// server's event stream is the reason the second path exists).
//
// What is Node-shaped here and nowhere else: the request body is an async iterable of Buffers, and
// res.writeHead returns the response so writeHead(...).end() reads the way Node code writes it.
// Nothing here parses HTTP, and nothing here touches a socket.

(function (global) {
  'use strict';

  const { EventEmitter } = global.__events_module;
  const Buffer = global.__buffer_module.Buffer;

  const SEP = '\u0000';
  const EMPTY = new Uint8Array(0);

  // The servers this realm has listening, by the id the native side knows them by.
  const servers = new Map();
  let nextId = 1;

  // ---------------------------------------------------------------- request head

  // Rust carries header pairs NUL-joined, the shape every other boundary here uses.
  function splitHeaders(text) {
    const headers = Object.create(null);
    const rawHeaders = [];
    if (typeof text !== 'string' || text === '') return { headers, rawHeaders };
    const parts = text.split(SEP);
    for (let index = 0; index + 1 < parts.length; index += 2) {
      const name = parts[index];
      const value = parts[index + 1];
      if (name === '') continue;
      rawHeaders.push(name, value);
      const key = name.toLowerCase();
      const seen = headers[key];
      // A header the client repeated reads as one comma-joined line, the way Node reports it.
      headers[key] = seen === undefined ? value : seen + ', ' + value;
    }
    return { headers, rawHeaders };
  }

  function renderHeaders(pairs) {
    let text = '';
    for (const [name, values] of pairs) {
      for (const value of values) text += name + SEP + value + SEP;
    }
    return text;
  }

  function headerPairs(source) {
    const pairs = new Map();
    const entries =
      source instanceof Map
        ? source.entries()
        : Object.entries(source === undefined || source === null ? {} : source);
    for (const [name, value] of entries) {
      if (value === undefined) continue;
      const key = String(name).toLowerCase();
      // An array is how Node spells a repeated header (set-cookie), so it stays several pairs.
      const list = Array.isArray(value) ? value.map(String) : [String(value)];
      const seen = pairs.get(key);
      pairs.set(key, seen === undefined ? list : seen.concat(list));
    }
    return pairs;
  }

  function bytesOf(chunk) {
    if (chunk === undefined || chunk === null) return EMPTY;
    if (chunk instanceof ArrayBuffer) return new Uint8Array(chunk);
    if (ArrayBuffer.isView(chunk)) return chunk;
    if (typeof chunk === 'string') return Buffer.from(chunk);
    return String(chunk);
  }

  // ------------------------------------------------------------------ socket stub

  // Node code reads request.socket.remoteAddress and calls address() on it. The connection itself
  // belongs to Rust, so this is a description of it, not a handle on it.
  function remoteSocket(peer) {
    const [address, port] = splitPeer(peer);
    // A client-side response has no peer of its own: the connection belongs to fetch. The family is
    // then unknown rather than guessed, and .address() reports the same nothing.
    const family = address === undefined ? undefined : address.indexOf(':') === -1 ? 'IPv4' : 'IPv6';
    return {
      remoteAddress: address,
      remotePort: port,
      remoteFamily: family,
      localAddress: undefined,
      localPort: undefined,
      encrypted: false,
      destroyed: false,
      readable: true,
      writable: true,
      address() {
        return { address, family, port };
      },
      setNoDelay() { return this; },
      setKeepAlive() { return this; },
      setTimeout() { return this; },
      destroy() { this.destroyed = true; },
      end() {},
      on() { return this; },
      once() { return this; },
    };
  }

  function splitPeer(peer) {
    if (typeof peer !== 'string' || peer === '') return [undefined, 0];
    const cut = peer.lastIndexOf(':');
    if (cut === -1) return [peer, 0];
    const port = Number(peer.slice(cut + 1));
    const address = peer.slice(0, cut).replace(/^\[/, '').replace(/\]$/, '');
    return [address, Number.isNaN(port) ? 0 : port];
  }

  // ------------------------------------------------------------- IncomingMessage

  // The body is already in memory when the handler is called, so "streaming" here is walking
  // bytes that are in hand: for await, and the data/end events, both read the same buffer.
  class IncomingMessage extends EventEmitter {
    constructor(fields) {
      super();
      this.method = fields.method;
      this.url = fields.url;
      this.httpVersion = '1.1';
      this.httpVersionMajor = 1;
      this.httpVersionMinor = 1;
      this.headers = fields.headers;
      this.rawHeaders = fields.rawHeaders;
      this.trailers = Object.create(null);
      this.rawTrailers = [];
      // The whole request is read before the handler runs, so it is complete by definition.
      this.complete = true;
      this.aborted = false;
      this.readableEnded = false;
      this.socket = remoteSocket(fields.peer);
      this.connection = this.socket;
      this._body = fields.body;
      this._offset = 0;
      this._delivered = false;
    }

    get readable() {
      return !this.readableEnded;
    }

    read() {
      if (this._offset >= this._body.length) return null;
      const chunk = Buffer.from(this._body.subarray(this._offset));
      this._offset = this._body.length;
      return chunk;
    }

    // Reading the body from a data listener: a microtask delivers it, so a handler that also
    // attaches 'end' after 'data' still sees it.
    on(event, listener) {
      super.on(event, listener);
      if (event === 'data' || event === 'end' || event === 'readable') this._flow();
      return this;
    }

    pause() {
      return this;
    }

    resume() {
      this._flow();
      return this;
    }

    setEncoding() {
      return this;
    }

    unpipe() {
      return this;
    }

    pipe(destination) {
      for (const chunk of this._chunks()) {
        if (typeof destination.write === 'function') destination.write(chunk);
      }
      if (typeof destination.end === 'function') destination.end();
      return destination;
    }

    destroy(error) {
      if (this.aborted) return this;
      this.aborted = true;
      this.readableEnded = true;
      queueMicrotask(() => {
        if (error !== undefined) this.emit('error', error);
        this.emit('close');
      });
      return this;
    }

    [Symbol.asyncIterator]() {
      return (async function* iterate(message) {
        for (const chunk of message._chunks()) {
          yield chunk;
        }
        message.readableEnded = true;
        message._offset = message._body.length;
      })(this);
    }

    // One Buffer per 64KB: Node hands a body over in pieces, and a body that arrives in one piece
    // would surprise code that concatenates them.
    *_chunks() {
      const size = 64 * 1024;
      while (this._offset < this._body.length) {
        const end = Math.min(this._offset + size, this._body.length);
        const chunk = Buffer.from(this._body.subarray(this._offset, end));
        this._offset = end;
        yield chunk;
      }
    }

    _flow() {
      if (this._delivered) return;
      this._delivered = true;
      queueMicrotask(() => {
        for (const chunk of this._chunks()) {
          this.emit('data', chunk);
        }
        this.readableEnded = true;
        this.emit('end');
        this.emit('close');
      });
    }
  }

  // ------------------------------------------------------------- ServerResponse

  class ServerResponse extends EventEmitter {
    constructor(id, request) {
      super();
      this.req = request;
      this._id = id;
      this.statusCode = 200;
      this.statusMessage = undefined;
      this.headersSent = false;
      this.writableEnded = false;
      this.finished = false;
      this.destroyed = false;
      this.sendDate = true;
      this.socket = request === undefined ? null : request.socket;
      this.connection = this.socket;
      this._headers = new Map();
    }

    get writable() {
      return !this.writableEnded;
    }

    get writableFinished() {
      return this.writableEnded;
    }

    setHeader(name, value) {
      this._headers.set(String(name).toLowerCase(), Array.isArray(value) ? value.map(String) : [String(value)]);
      return this;
    }

    getHeader(name) {
      const values = this._headers.get(String(name).toLowerCase());
      if (values === undefined) return undefined;
      return values.length === 1 ? values[0] : values.slice();
    }

    getHeaders() {
      const out = Object.create(null);
      for (const [name, values] of this._headers) {
        out[name] = values.length === 1 ? values[0] : values.slice();
      }
      return out;
    }

    getHeaderNames() {
      return [...this._headers.keys()];
    }

    hasHeader(name) {
      return this._headers.has(String(name).toLowerCase());
    }

    removeHeader(name) {
      this._headers.delete(String(name).toLowerCase());
      return this;
    }

    // Node returns the response from writeHead, so writeHead(...).end(...) is the idiom; keeping
    // that return value is the whole point of this method's shape.
    writeHead(status, message, headers) {
      let reason = message;
      let extra = headers;
      if (reason !== null && typeof reason === 'object' && !Array.isArray(reason)) {
        extra = reason;
        reason = undefined;
      }
      this.statusCode = status;
      if (typeof reason === 'string') this.statusMessage = reason;
      if (extra !== undefined && extra !== null) {
        for (const [name, values] of headerPairs(extra)) {
          this._headers.set(name, values);
        }
      }
      return this;
    }

    // Send the head now, before any body: an event stream has nothing to write yet, and the client
    // must see the 200 and the content-type before it starts waiting.
    flushHeaders() {
      if (!this.headersSent && !this.writableEnded) this._head();
      return this;
    }

    write(chunk, encoding, callback) {
      if (this.writableEnded) {
        const error = new Error('write after end');
        if (typeof encoding === 'function') encoding(error);
        else if (typeof callback === 'function') callback(error);
        return false;
      }
      if (!this.headersSent) this._head();
      const ok = __http_chunk(this._id, bytesOf(chunk));
      if (typeof encoding === 'function') queueMicrotask(encoding);
      else if (typeof callback === 'function') queueMicrotask(callback);
      // A connection that is gone cannot take more: saying so lets a handler stop writing.
      if (ok === false) this._dead();
      return ok !== false;
    }

    end(chunk, encoding, callback) {
      if (typeof chunk === 'function') {
        callback = chunk;
        chunk = undefined;
      } else if (typeof encoding === 'function') {
        callback = encoding;
        encoding = undefined;
      }
      if (this.writableEnded) {
        if (typeof callback === 'function') queueMicrotask(callback);
        return this;
      }
      if (this.headersSent) {
        if (chunk !== undefined && chunk !== null) __http_chunk(this._id, bytesOf(chunk));
        __http_end(this._id);
      } else {
        // No body was written first, so the whole answer is here: one call, and Rust frames it.
        __http_respond(
          this._id,
          this.statusCode,
          typeof this.statusMessage === 'string' ? this.statusMessage : '',
          renderHeaders(this._headers),
          bytesOf(chunk),
        );
      }
      this.writableEnded = true;
      this.finished = true;
      this.headersSent = true;
      queueMicrotask(() => {
        if (typeof callback === 'function') callback();
        this.emit('finish');
        this.emit('close');
      });
      return this;
    }

    _head() {
      this.headersSent = true;
      __http_stream(
        this._id,
        this.statusCode,
        typeof this.statusMessage === 'string' ? this.statusMessage : '',
        renderHeaders(this._headers),
      );
    }

    _dead() {
      if (this.destroyed) return;
      this.destroyed = true;
      this.writableEnded = true;
      this.emit('close');
    }

    destroy(error) {
      if (this.destroyed) return this;
      this.destroyed = true;
      this.writableEnded = true;
      // Nothing more will be written, so the waiting slot goes: a handler that never answers stops
      // holding the connection once it says so.
      if (!this.headersSent) __http_forget(this._id);
      queueMicrotask(() => {
        if (error !== undefined) this.emit('error', error);
        this.emit('close');
      });
      return this;
    }

    setTimeout() {
      return this;
    }

    addTrailers() {}
  }

  // ------------------------------------------------------------------- Server

  class Server extends EventEmitter {
    constructor(options, listener) {
      super();
      this._id = nextId++;
      this._host = '0.0.0.0';
      this._port = 0;
      this._closed = false;
      this.listening = false;
      this.maxConnections = undefined;
      this.keepAliveTimeout = 5000;
      this.headersTimeout = 60000;
      this.requestTimeout = 300000;
      servers.set(this._id, this);

      const handler =
        typeof options === 'function' ? options : typeof listener === 'function' ? listener : undefined;
      if (handler !== undefined) this.on('request', wrap(handler));
    }

    listen(...args) {
      const options = {};
      let callback;
      let sawPort = false;
      for (const argument of args) {
        if (typeof argument === 'function') callback = argument;
        else if (typeof argument === 'number') {
          options.port = argument;
          sawPort = true;
        } else if (typeof argument === 'string') {
          // A path is a unix socket, which this does not do; a string after a port is the host.
          if (!sawPort) {
            queueMicrotask(() =>
              this.emit('error', new Error('node:http: a unix socket path is not supported')),
            );
            return this;
          }
          options.host = argument;
        } else if (argument !== null && typeof argument === 'object') {
          Object.assign(options, argument);
          if (typeof options.port === 'number') sawPort = true;
        }
      }

      const host = options.host === undefined ? '0.0.0.0' : String(options.host);
      const port = options.port === undefined ? 0 : Number(options.port);
      let bound;
      try {
        // Binding happens here, not in a task: EADDRINUSE is reported to the error listener with
        // the port still unset, and a successful bind already knows its port.
        bound = __http_listen(this._id, host, port);
      } catch (error) {
        queueMicrotask(() => this.emit('error', error));
        return this;
      }
      this._host = host;
      this._port = bound;
      this.listening = true;
      this._closed = false;
      this._closing = undefined;
      queueMicrotask(() => {
        if (this._closed) return;
        this.emit('listening');
        if (typeof callback === 'function') callback();
      });
      return this;
    }

    address() {
      if (!this.listening) return null;
      return {
        address: this._host,
        family: this._host.indexOf(':') === -1 ? 'IPv4' : 'IPv6',
        port: this._port,
      };
    }

    close(callback) {
      const was = this.listening;
      this.listening = false;
      this._closed = true;
      servers.delete(this._id);
      if (this._closing === undefined) {
        this._closing = Promise.resolve(__http_close(this._id));
      }
      this._closing.then(() => {
        if (typeof callback === 'function') callback();
        if (was) this.emit('close');
      });
      return this;
    }

    closeAllConnections() {
      this.close();
    }

    closeIdleConnections() {}

    setTimeout() {
      return this;
    }

    ref() {
      return this;
    }

    unref() {
      return this;
    }
  }

  // A listener that rejects must not become an unhandled rejection: an async handler is the normal
  // case here, and its failure belongs on the response as a 500.
  function wrap(listener) {
    return function (request, response) {
      let result;
      try {
        result = listener.call(this, request, response);
      } catch (error) {
        fail(response, error);
        return;
      }
      if (result !== null && typeof result === 'object' && typeof result.then === 'function') {
        result.then(undefined, (error) => fail(response, error));
      }
    };
  }

  function fail(response, error) {
    const message = error !== null && typeof error === 'object' && typeof error.message === 'string'
      ? error.message
      : String(error);
    if (typeof console !== 'undefined' && typeof console.error === 'function') {
      console.error('http handler failed:', error);
    }
    if (response.headersSent || response.writableEnded) {
      response.destroy();
      return;
    }
    response.writeHead(500, { 'content-type': 'text/plain; charset=utf-8' }).end(message);
  }

  function createServer(options, listener) {
    return new Server(options, listener);
  }

  // -------------------------------------------------------------- client side

  // Node's client over this realm's fetch: the same pool, TLS and proxies. What it does not carry
  // is the raw socket, so upgrade() and the low-level socket events are absent by construction.
  class ClientRequest extends EventEmitter {
    constructor(input, options, callback) {
      super();
      [options, callback] = clientArgs(input, options, callback);
      this.method = options.method === undefined ? 'GET' : String(options.method).toUpperCase();
      this.protocol = options.protocol === undefined ? 'http:' : String(options.protocol);
      this.host = options.hostname ?? options.host ?? 'localhost';
      this.path = options.path === undefined ? '/' : String(options.path);
      this._options = options;
      this._chunks = [];
      this._headers = headerPairs(options.headers ?? {});
      this._aborted = false;
      this._sent = false;
      if (typeof callback === 'function') this.once('response', callback);
      if (options.signal !== undefined) {
        options.signal.addEventListener('abort', () => this.abort());
      }
    }

    setHeader(name, value) {
      this._headers.set(String(name).toLowerCase(), Array.isArray(value) ? value.map(String) : [String(value)]);
      return this;
    }

    getHeader(name) {
      const values = this._headers.get(String(name).toLowerCase());
      if (values === undefined) return undefined;
      return values.length === 1 ? values[0] : values.slice();
    }

    getHeaders() {
      const out = Object.create(null);
      for (const [name, values] of this._headers) out[name] = values.length === 1 ? values[0] : values.slice();
      return out;
    }

    removeHeader(name) {
      this._headers.delete(String(name).toLowerCase());
      return this;
    }

    write(chunk, encoding, callback) {
      this._chunks.push(bytesOf(chunk));
      if (typeof encoding === 'function') queueMicrotask(encoding);
      else if (typeof callback === 'function') queueMicrotask(callback);
      return true;
    }

    end(chunk, encoding, callback) {
      if (typeof chunk === 'function') {
        callback = chunk;
        chunk = undefined;
      } else if (typeof encoding === 'function') {
        callback = encoding;
        encoding = undefined;
      }
      if (chunk !== undefined && chunk !== null) this._chunks.push(bytesOf(chunk));
      this._send();
      if (typeof callback === 'function') this.once('finish', callback);
      queueMicrotask(() => this.emit('finish'));
      return this;
    }

    abort() {
      if (this._aborted) return;
      this._aborted = true;
      this.emit('abort');
      this.destroy(new Error('aborted'));
    }

    destroy(error) {
      this.destroyed = true;
      if (error !== undefined) this.emit('error', error);
      this.emit('close');
      return this;
    }

    setTimeout(milliseconds, callback) {
      if (typeof callback === 'function') this.once('timeout', callback);
      return this;
    }

    flushHeaders() {}

    get socket() {
      return undefined;
    }

    async _send() {
      if (this._sent) return;
      this._sent = true;
      const url = requestUrl(this._options);
      const headers = {};
      for (const [name, values] of this._headers) headers[name] = values.join(', ');
      const body =
        this._chunks.length === 0 ? undefined : this._chunks.length === 1 ? this._chunks[0] : concat(this._chunks);
      try {
        const init = { method: this.method, headers, body, redirect: 'manual' };
        init[Symbol.for('xmas.fetch.raw')] = true;
        const tls = tlsWire(this._options);
        const answer =
          tls === undefined ? await globalThis.fetch(url, init) : await globalThis.__fetch_tls(url, init, tls);
        if (this._aborted) return;
        const message = await incomingFrom(answer);
        this.emit('response', message);
      } catch (error) {
        if (this._aborted) return;
        this.emit('error', error);
      }
    }
  }

  // ------------------------------------------------------------------ TLS options

  // A PEM option as text: a string, a Buffer, or an array of either (a CA list, a chain). Node also
  // takes { pem, passphrase } for a key; the passphrase is what this runtime cannot use.
  function pemText(value, what) {
    if (value === undefined || value === null) return undefined;
    if (Array.isArray(value)) {
      const parts = value.map((item) => pemText(item, what)).filter((item) => item !== undefined);
      return parts.length === 0 ? undefined : parts.join('\n');
    }
    if (typeof value === 'string') return value;
    if (value instanceof Uint8Array || value instanceof ArrayBuffer) return Buffer.from(value).toString('utf8');
    if (typeof value === 'object' && value.pem !== undefined) {
      if (value.passphrase !== undefined) throw unsupported(what + ' with a passphrase');
      return pemText(value.pem, what);
    }
    throw new TypeError('node:https: ' + what + ' must be a string, a Buffer, or an array of them');
  }

  function unsupported(what) {
    const error = new Error('node:https: ' + what + ' is not supported');
    error.code = 'ENOTSUP';
    return error;
  }

  // The TLS options of an https request, in the shape __fetch_tls takes: NUL-joined ca, insecure,
  // cert, key, servername. undefined when there are none, so the request uses the shared client and its pool.
  // An agent's options count as well, the way Node reads them, under the request's own.
  function tlsWire(options) {
    if (options.protocol !== 'https:') return undefined;
    const agent = options.agent !== null && typeof options.agent === 'object' ? options.agent.options || {} : {};
    const pick = (name) => (options[name] !== undefined ? options[name] : agent[name]);
    if (pick('pfx') !== undefined) throw unsupported('pfx');
    if (pick('passphrase') !== undefined) throw unsupported('passphrase');
    const ca = pemText(pick('ca'), 'ca');
    const insecure = pick('rejectUnauthorized') === false;
    const cert = pemText(pick('cert'), 'cert');
    const key = pemText(pick('key'), 'key');
    const rawSni = pick('servername');
    const servername = typeof rawSni === 'string' && rawSni !== '' ? rawSni : undefined;
    if (ca === undefined && !insecure && cert === undefined && key === undefined && servername === undefined) return undefined;
    return [ca ?? '', insecure ? '1' : '', cert ?? '', key ?? '', servername ?? ''].join(SEP);
  }

  function concat(chunks) {
    let size = 0;
    for (const chunk of chunks) size += chunk.length === undefined ? 0 : chunk.length;
    const out = new Uint8Array(size);
    let offset = 0;
    for (const chunk of chunks) {
      const bytes = typeof chunk === 'string' ? Buffer.from(chunk) : chunk;
      out.set(bytes, offset);
      offset += bytes.length;
    }
    return out;
  }

  // Node's urlToHttpOptions: a URL as the options object it stands for, so that an options object
  // passed beside it can override any one field of it.
  function urlToHttpOptions(url) {
    const hostname = url.hostname.startsWith('[') ? url.hostname.slice(1, -1) : url.hostname;
    const options = {
      protocol: url.protocol,
      hostname,
      hash: url.hash,
      search: url.search,
      pathname: url.pathname,
      path: url.pathname + url.search,
      href: url.href,
    };
    if (url.port !== '') options.port = Number(url.port);
    if (url.username || url.password) {
      options.auth = decodeURIComponent(url.username) + ':' + decodeURIComponent(url.password);
    }
    return options;
  }

  // request(url[, options][, callback]) and request(options[, callback]), folded the way Node's
  // ClientRequest folds them: the url becomes options, and the options given beside it win.
  function clientArgs(input, options, callback) {
    if (typeof input === 'string') {
      input = urlToHttpOptions(new URL(input));
    } else if (input instanceof URL) {
      input = urlToHttpOptions(input);
    } else {
      callback = options;
      options = input;
      input = null;
    }
    if (typeof options === 'function') {
      callback = options;
      options = input ?? {};
    } else {
      options = Object.assign({}, input ?? {}, options ?? {});
    }
    return [options, callback];
  }

  function requestUrl(options) {
    const protocol = options.protocol === undefined ? 'http:' : String(options.protocol);
    let host = options.hostname ?? options.host ?? 'localhost';
    if (host.indexOf(':') !== -1 && !host.startsWith('[')) host = '[' + host + ']';
    const port = options.port === undefined ? '' : ':' + options.port;
    const path = options.path === undefined ? '/' : String(options.path);
    const auth =
      options.auth === undefined
        ? ''
        : (() => {
            const [user, password] = String(options.auth).split(':');
            return encodeURIComponent(user) + ':' + encodeURIComponent(password ?? '') + '@';
          })();
    return protocol + '//' + auth + host + port + (path.startsWith('/') ? path : '/' + path);
  }

  // The response of a client request reads like Node's: statusCode, headers, and a body that is one
  // async iterable over what fetch already buffered.
  async function incomingFrom(answer) {
    const body = new Uint8Array(await answer.arrayBuffer());
    const headers = Object.create(null);
    const rawHeaders = [];
    for (const [name, value] of answer.headers) {
      headers[name.toLowerCase()] = value;
      rawHeaders.push(name, value);
    }
    const message = new IncomingMessage({
      method: undefined,
      url: undefined,
      headers,
      rawHeaders,
      body,
      peer: '',
    });
    message.statusCode = answer.status;
    message.statusMessage = answer.statusText;
    message.ok = answer.ok;
    message.complete = true;
    return message;
  }

  function request(input, options, callback) {
    return new ClientRequest(input, options, callback);
  }

  function get(input, options, callback) {
    const client = new ClientRequest(input, options, callback);
    client.end();
    return client;
  }

  // ---------------------------------------------------------------- dispatch

  // Called by Rust for every request, on the realm's thread, with the engine in hand. It must not
  // await: the answer arrives later through the response object, which is the whole design.
  globalThis.__http_dispatch = function (serverId, requestId, method, url, headersText, body, peer, servername) {
    const server = servers.get(serverId);
    if (server === undefined) {
      // The server was closed while this request was on its way; nobody will answer it.
      __http_forget(requestId);
      return;
    }
    const { headers, rawHeaders } = splitHeaders(headersText);
    const bytes = body === undefined || body === null ? EMPTY : new Uint8Array(body);
    const message = new IncomingMessage({ method, url, headers, rawHeaders, body: bytes, peer });
    // An https server's connections are TLS ones; the socket says so the way Node's TLSSocket does.
    if (server._secure === true) {
      message.socket.encrypted = true;
      if (typeof servername === 'string' && servername !== '') {
        message.socket.servername = servername;
      }
    }
    const response = new ServerResponse(requestId, message);
    try {
      server.emit('request', message, response);
    } catch (error) {
      fail(response, error);
    }
  };

  const STATUS_CODES = {
    100: 'Continue',
    101: 'Switching Protocols',
    102: 'Processing',
    103: 'Early Hints',
    200: 'OK',
    201: 'Created',
    202: 'Accepted',
    203: 'Non-Authoritative Information',
    204: 'No Content',
    205: 'Reset Content',
    206: 'Partial Content',
    207: 'Multi-Status',
    208: 'Already Reported',
    226: 'IM Used',
    300: 'Multiple Choices',
    301: 'Moved Permanently',
    302: 'Found',
    303: 'See Other',
    304: 'Not Modified',
    305: 'Use Proxy',
    307: 'Temporary Redirect',
    308: 'Permanent Redirect',
    400: 'Bad Request',
    401: 'Unauthorized',
    402: 'Payment Required',
    403: 'Forbidden',
    404: 'Not Found',
    405: 'Method Not Allowed',
    406: 'Not Acceptable',
    407: 'Proxy Authentication Required',
    408: 'Request Timeout',
    409: 'Conflict',
    410: 'Gone',
    411: 'Length Required',
    412: 'Precondition Failed',
    413: 'Payload Too Large',
    414: 'URI Too Long',
    415: 'Unsupported Media Type',
    416: 'Range Not Satisfiable',
    417: 'Expectation Failed',
    418: "I'm a Teapot",
    421: 'Misdirected Request',
    422: 'Unprocessable Entity',
    423: 'Locked',
    424: 'Failed Dependency',
    425: 'Too Early',
    426: 'Upgrade Required',
    428: 'Precondition Required',
    429: 'Too Many Requests',
    431: 'Request Header Fields Too Large',
    451: 'Unavailable For Legal Reasons',
    500: 'Internal Server Error',
    501: 'Not Implemented',
    502: 'Bad Gateway',
    503: 'Service Unavailable',
    504: 'Gateway Timeout',
    505: 'HTTP Version Not Supported',
    506: 'Variant Also Negotiates',
    507: 'Insufficient Storage',
    508: 'Loop Detected',
    509: 'Bandwidth Limit Exceeded',
    510: 'Not Extended',
    511: 'Network Authentication Required',
  };

  const METHODS = [
    'ACL', 'BIND', 'CHECKOUT', 'CONNECT', 'COPY', 'DELETE', 'GET', 'HEAD', 'LINK', 'LOCK',
    'M-SEARCH', 'MERGE', 'MKACTIVITY', 'MKCALENDAR', 'MKCOL', 'MOVE', 'NOTIFY', 'OPTIONS',
    'PATCH', 'POST', 'PROPFIND', 'PROPPATCH', 'PURGE', 'PUT', 'REBIND', 'REPORT', 'SEARCH',
    'SOURCE', 'SUBSCRIBE', 'TRACE', 'UNBIND', 'UNLINK', 'UNLOCK', 'UNSUBSCRIBE',
  ];

  const api = {
    createServer,
    Server,
    IncomingMessage,
    ServerResponse,
    ClientRequest,
    request,
    get,
    STATUS_CODES,
    METHODS,
    maxHeaderSize: 16 * 1024,
    globalAgent: undefined,
  };
  api.default = api;
  // For node:https, which takes the same arguments: not part of node:http's surface.
  Object.defineProperty(api, '__clientArgs', { value: clientArgs });
  Object.defineProperty(api, '__pemText', { value: pemText });
  globalThis.__http_module = api;
})(globalThis);
