// node:http2: client subset over Tokio + rustls + pure-Rust h2.
//
// Implementation: runtime/src/modules/http2.rs. Only the client surface is
// implemented (connect, ClientHttp2Session, ClientHttp2Stream, constants,
// sensitiveHeaders, getDefaultSettings).

(function (global) {
  'use strict';

  const EE = global.__events_module.EventEmitter;
  const Duplex = global.__stream_module.Duplex;
  const Buffer = global.__buffer_module.Buffer;

  const SEP = '\u0000';
  const sensitiveHeaders = Symbol('nodejs.http2.sensitiveHeaders');

  const constants = Object.freeze({
    // Session types
    NGHTTP2_SESSION_SERVER: 0,
    NGHTTP2_SESSION_CLIENT: 1,

    // Stream states
    NGHTTP2_STREAM_STATE_IDLE: 1,
    NGHTTP2_STREAM_STATE_OPEN: 2,
    NGHTTP2_STREAM_STATE_RESERVED_LOCAL: 3,
    NGHTTP2_STREAM_STATE_RESERVED_REMOTE: 4,
    NGHTTP2_STREAM_STATE_HALF_CLOSED_LOCAL: 5,
    NGHTTP2_STREAM_STATE_HALF_CLOSED_REMOTE: 6,
    NGHTTP2_STREAM_STATE_CLOSED: 7,

    // Flags
    NGHTTP2_FLAG_NONE: 0,
    NGHTTP2_FLAG_END_STREAM: 1,
    NGHTTP2_FLAG_END_HEADERS: 4,
    NGHTTP2_FLAG_ACK: 1,
    NGHTTP2_FLAG_PADDED: 8,
    NGHTTP2_FLAG_PRIORITY: 32,

    // Settings identifiers
    NGHTTP2_SETTINGS_HEADER_TABLE_SIZE: 1,
    NGHTTP2_SETTINGS_ENABLE_PUSH: 2,
    NGHTTP2_SETTINGS_MAX_CONCURRENT_STREAMS: 3,
    NGHTTP2_SETTINGS_INITIAL_WINDOW_SIZE: 4,
    NGHTTP2_SETTINGS_MAX_FRAME_SIZE: 5,
    NGHTTP2_SETTINGS_MAX_HEADER_LIST_SIZE: 6,
    NGHTTP2_SETTINGS_ENABLE_CONNECT_PROTOCOL: 8,

    // Default settings
    DEFAULT_SETTINGS_HEADER_TABLE_SIZE: 4096,
    DEFAULT_SETTINGS_ENABLE_PUSH: 1,
    DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS: 4294967295,
    DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE: 65535,
    DEFAULT_SETTINGS_MAX_FRAME_SIZE: 16384,
    DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE: 65535,
    DEFAULT_SETTINGS_ENABLE_CONNECT_PROTOCOL: 0,

    // Error codes
    NGHTTP2_NO_ERROR: 0,
    NGHTTP2_PROTOCOL_ERROR: 1,
    NGHTTP2_INTERNAL_ERROR: 2,
    NGHTTP2_FLOW_CONTROL_ERROR: 3,
    NGHTTP2_SETTINGS_TIMEOUT: 4,
    NGHTTP2_STREAM_CLOSED: 5,
    NGHTTP2_FRAME_SIZE_ERROR: 6,
    NGHTTP2_REFUSED_STREAM: 7,
    NGHTTP2_CANCEL: 8,
    NGHTTP2_COMPRESSION_ERROR: 9,
    NGHTTP2_CONNECT_ERROR: 10,
    NGHTTP2_ENHANCE_YOUR_CALM: 11,
    NGHTTP2_INADEQUATE_SECURITY: 12,
    NGHTTP2_HTTP_1_1_REQUIRED: 13,
    NGHTTP2_ERR_FRAME_SIZE_ERROR: -522,
    NGHTTP2_DEFAULT_WEIGHT: 16,

    // Pseudo-headers
    HTTP2_HEADER_STATUS: ':status',
    HTTP2_HEADER_METHOD: ':method',
    HTTP2_HEADER_AUTHORITY: ':authority',
    HTTP2_HEADER_SCHEME: ':scheme',
    HTTP2_HEADER_PATH: ':path',
    HTTP2_HEADER_PROTOCOL: ':protocol',

    // Common headers
    HTTP2_HEADER_ACCEPT_ENCODING: 'accept-encoding',
    HTTP2_HEADER_ACCEPT_LANGUAGE: 'accept-language',
    HTTP2_HEADER_ACCEPT_RANGES: 'accept-ranges',
    HTTP2_HEADER_ACCEPT: 'accept',
    HTTP2_HEADER_ACCESS_CONTROL_ALLOW_CREDENTIALS: 'access-control-allow-credentials',
    HTTP2_HEADER_ACCESS_CONTROL_ALLOW_HEADERS: 'access-control-allow-headers',
    HTTP2_HEADER_ACCESS_CONTROL_ALLOW_METHODS: 'access-control-allow-methods',
    HTTP2_HEADER_ACCESS_CONTROL_ALLOW_ORIGIN: 'access-control-allow-origin',
    HTTP2_HEADER_ACCESS_CONTROL_EXPOSE_HEADERS: 'access-control-expose-headers',
    HTTP2_HEADER_ACCESS_CONTROL_MAX_AGE: 'access-control-max-age',
    HTTP2_HEADER_ACCESS_CONTROL_REQUEST_HEADERS: 'access-control-request-headers',
    HTTP2_HEADER_ACCESS_CONTROL_REQUEST_METHOD: 'access-control-request-method',
    HTTP2_HEADER_AGE: 'age',
    HTTP2_HEADER_AUTHORIZATION: 'authorization',
    HTTP2_HEADER_CACHE_CONTROL: 'cache-control',
    HTTP2_HEADER_CONNECTION: 'connection',
    HTTP2_HEADER_CONTENT_DISPOSITION: 'content-disposition',
    HTTP2_HEADER_CONTENT_ENCODING: 'content-encoding',
    HTTP2_HEADER_CONTENT_LENGTH: 'content-length',
    HTTP2_HEADER_CONTENT_TYPE: 'content-type',
    HTTP2_HEADER_COOKIE: 'cookie',
    HTTP2_HEADER_DATE: 'date',
    HTTP2_HEADER_ETAG: 'etag',
    HTTP2_HEADER_EXPECT: 'expect',
    HTTP2_HEADER_HOST: 'host',
    HTTP2_HEADER_IF_MATCH: 'if-match',
    HTTP2_HEADER_IF_MODIFIED_SINCE: 'if-modified-since',
    HTTP2_HEADER_IF_NONE_MATCH: 'if-none-match',
    HTTP2_HEADER_KEEP_ALIVE: 'keep-alive',
    HTTP2_HEADER_LAST_MODIFIED: 'last-modified',
    HTTP2_HEADER_LOCATION: 'location',
    HTTP2_HEADER_ORIGIN: 'origin',
    HTTP2_HEADER_PROXY_AUTHENTICATE: 'proxy-authenticate',
    HTTP2_HEADER_PROXY_AUTHORIZATION: 'proxy-authorization',
    HTTP2_HEADER_PROXY_CONNECTION: 'proxy-connection',
    HTTP2_HEADER_RANGE: 'range',
    HTTP2_HEADER_REFERER: 'referer',
    HTTP2_HEADER_RETRY_AFTER: 'retry-after',
    HTTP2_HEADER_SERVER: 'server',
    HTTP2_HEADER_SET_COOKIE: 'set-cookie',
    HTTP2_HEADER_TE: 'te',
    HTTP2_HEADER_TRANSFER_ENCODING: 'transfer-encoding',
    HTTP2_HEADER_UPGRADE: 'upgrade',
    HTTP2_HEADER_USER_AGENT: 'user-agent',
    HTTP2_HEADER_VARY: 'vary',
    HTTP2_HEADER_WWW_AUTHENTICATE: 'www-authenticate',

    // Common methods
    HTTP2_METHOD_DELETE: 'DELETE',
    HTTP2_METHOD_GET: 'GET',
    HTTP2_METHOD_HEAD: 'HEAD',
    HTTP2_METHOD_OPTIONS: 'OPTIONS',
    HTTP2_METHOD_PATCH: 'PATCH',
    HTTP2_METHOD_POST: 'POST',
    HTTP2_METHOD_PUT: 'PUT',
    HTTP2_METHOD_TRACE: 'TRACE',
    HTTP2_METHOD_CONNECT: 'CONNECT',

    // Common status codes
    HTTP_STATUS_CONTINUE: 100,
    HTTP_STATUS_OK: 200,
    HTTP_STATUS_CREATED: 201,
    HTTP_STATUS_ACCEPTED: 202,
    HTTP_STATUS_NO_CONTENT: 204,
    HTTP_STATUS_MOVED_PERMANENTLY: 301,
    HTTP_STATUS_FOUND: 302,
    HTTP_STATUS_NOT_MODIFIED: 304,
    HTTP_STATUS_TEMPORARY_REDIRECT: 307,
    HTTP_STATUS_PERMANENT_REDIRECT: 308,
    HTTP_STATUS_BAD_REQUEST: 400,
    HTTP_STATUS_UNAUTHORIZED: 401,
    HTTP_STATUS_FORBIDDEN: 403,
    HTTP_STATUS_NOT_FOUND: 404,
    HTTP_STATUS_METHOD_NOT_ALLOWED: 405,
    HTTP_STATUS_CONFLICT: 409,
    HTTP_STATUS_PAYLOAD_TOO_LARGE: 413,
    HTTP_STATUS_TOO_MANY_REQUESTS: 429,
    HTTP_STATUS_INTERNAL_SERVER_ERROR: 500,
    HTTP_STATUS_BAD_GATEWAY: 502,
    HTTP_STATUS_SERVICE_UNAVAILABLE: 503,
    HTTP_STATUS_GATEWAY_TIMEOUT: 504,
  });

  const NGHTTP2_ERROR_NAMES = [
    'NGHTTP2_NO_ERROR',
    'NGHTTP2_PROTOCOL_ERROR',
    'NGHTTP2_INTERNAL_ERROR',
    'NGHTTP2_FLOW_CONTROL_ERROR',
    'NGHTTP2_SETTINGS_TIMEOUT',
    'NGHTTP2_STREAM_CLOSED',
    'NGHTTP2_FRAME_SIZE_ERROR',
    'NGHTTP2_REFUSED_STREAM',
    'NGHTTP2_CANCEL',
    'NGHTTP2_COMPRESSION_ERROR',
    'NGHTTP2_CONNECT_ERROR',
    'NGHTTP2_ENHANCE_YOUR_CALM',
    'NGHTTP2_INADEQUATE_SECURITY',
    'NGHTTP2_HTTP_1_1_REQUIRED',
  ];

  function nghttp2ErrorName(code) {
    return NGHTTP2_ERROR_NAMES[code] || ('0x' + (code >>> 0).toString(16));
  }

  const FORBIDDEN_CONNECTION_HEADERS = new Set([
    'connection',
    'keep-alive',
    'proxy-connection',
    'transfer-encoding',
    'upgrade',
  ]);

  const NO_BODY_METHODS = new Set(['GET', 'HEAD', 'DELETE', 'OPTIONS']);

  function codedError(code, message) {
    const error = new Error(message);
    error.code = code;
    return error;
  }

  function typeError(code, message) {
    const error = new TypeError(message);
    error.code = code;
    return error;
  }

  function getDefaultSettings() {
    return {
      headerTableSize: constants.DEFAULT_SETTINGS_HEADER_TABLE_SIZE,
      enablePush: true,
      initialWindowSize: constants.DEFAULT_SETTINGS_INITIAL_WINDOW_SIZE,
      maxFrameSize: constants.DEFAULT_SETTINGS_MAX_FRAME_SIZE,
      maxConcurrentStreams: constants.DEFAULT_SETTINGS_MAX_CONCURRENT_STREAMS,
      maxHeaderListSize: constants.DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE,
      maxHeaderSize: constants.DEFAULT_SETTINGS_MAX_HEADER_LIST_SIZE,
      enableConnectProtocol: false,
    };
  }

  function pemText(value, what) {
    if (value === undefined || value === null) return undefined;
    if (Array.isArray(value)) {
      const parts = value.map((item) => pemText(item, what)).filter((item) => item !== undefined);
      return parts.length === 0 ? undefined : parts.join('\n');
    }
    if (typeof value === 'string') return value;
    if (value instanceof Uint8Array || value instanceof ArrayBuffer) {
      return Buffer.from(value).toString('utf8');
    }
    if (typeof value === 'object' && value.pem !== undefined) {
      if (value.passphrase !== undefined) {
        throw codedError('ENOTSUP', 'node:http2: ' + what + ' with a passphrase is not supported');
      }
      return pemText(value.pem, what);
    }
    throw new TypeError('node:http2: ' + what + ' must be a string, a Buffer, or an array of them');
  }

  function parseHeadersText(text) {
    const headers = Object.create(null);
    if (typeof text === 'string' && text.length > 0) {
      const parts = text.split(SEP);
      for (let i = 0; i + 1 < parts.length; i += 2) {
        const name = parts[i];
        const value = parts[i + 1];
        if (!name) continue;
        const key = name.toLowerCase();
        if (key === 'set-cookie') {
          if (headers[key] === undefined) headers[key] = [value];
          else headers[key].push(value);
        } else if (key === 'cookie') {
          headers[key] = headers[key] === undefined ? value : headers[key] + '; ' + value;
        } else {
          headers[key] = headers[key] === undefined ? value : headers[key] + ', ' + value;
        }
      }
    }
    headers[sensitiveHeaders] = [];
    return headers;
  }

  function parseAuthority(authority) {
    const url = authority instanceof URL ? authority : new URL(String(authority));
    if (url.protocol !== 'http:' && url.protocol !== 'https:') {
      throw codedError(
        'ERR_HTTP2_UNSUPPORTED_PROTOCOL',
        'Protocol "' + url.protocol + '" is unsupported. Expected "http:" or "https:"',
      );
    }
    const isHttps = url.protocol === 'https:';
    const scheme = isHttps ? 'https' : 'http';
    const defaultPort = isHttps ? 443 : 80;
    const rawHost = url.hostname;
    const host = rawHost.startsWith('[') && rawHost.endsWith(']') ? rawHost.slice(1, -1) : rawHost;
    const port = url.port === '' ? defaultPort : Number(url.port);
    const authorityHeader =
      url.port !== '' && port !== defaultPort ? rawHost + ':' + port : rawHost;
    return { scheme, isHttps, host, port, authorityHeader };
  }

  function normalizeRequestHeaders(rawHeaders, session) {
    const sent = Object.create(null);
    const flat = [];
    let method;
    let path;
    let scheme;
    let authority;
    let hostFallback;

    const source = rawHeaders === undefined || rawHeaders === null ? {} : rawHeaders;
    const entries =
      source instanceof Map ? source.entries() : Object.entries(source);
    for (const [rawName, rawValue] of entries) {
      if (rawValue === undefined) continue;
      const name = String(rawName).toLowerCase();
      if (FORBIDDEN_CONNECTION_HEADERS.has(name)) {
        throw codedError(
          'ERR_HTTP2_INVALID_CONNECTION_HEADERS',
          'HTTP/1 Connection specific headers are forbidden: "' + name + '"',
        );
      }
      if (name === 'te') {
        const teValue = Array.isArray(rawValue)
          ? rawValue.map((v) => String(v).trim().toLowerCase()).join(', ')
          : String(rawValue).trim().toLowerCase();
        if (teValue !== 'trailers') {
          throw codedError(
            'ERR_HTTP2_INVALID_CONNECTION_HEADERS',
            'Invalid "te" header value: "' + teValue + '"',
          );
        }
      }
      const list = Array.isArray(rawValue) ? rawValue.map(String) : [String(rawValue)];
      if (list.length === 0) continue;
      if (name === ':method') {
        method = list[0].toUpperCase();
      } else if (name === ':path') {
        path = list[0];
      } else if (name === ':scheme') {
        scheme = list[0].toLowerCase();
      } else if (name === ':authority') {
        authority = list[0];
      } else if (name === 'host') {
        hostFallback = list[0];
      } else {
        sent[name] = list.length === 1 ? list[0] : list.slice();
        for (const v of list) flat.push(name, v);
      }
    }

    method = method || 'GET';
    path = path && path.length > 0 ? path : '/';
    scheme = scheme || session._scheme;
    authority = authority || hostFallback || session._authority;

    sent[':method'] = method;
    sent[':path'] = path;
    sent[':scheme'] = scheme;
    sent[':authority'] = authority;

    return { sent, flat, method, path, scheme, authority };
  }

  class Http2Stream extends Duplex {
    constructor(session, streamId, sentHeaders, endStream) {
      super({ highWaterMark: 16384 });
      this._session = session;
      this.session = session;
      this._streamId = streamId;
      this.id = streamId;
      this.sentHeaders = sentHeaders;
      this.rstCode = 0;
      this.closed = false;
      this.destroyed = false;
      this.aborted = false;
      this.endAfterHeaders = false;

      this._closeWanted = false;
      this._closeEmitted = false;
      this._closeScheduled = false;
      this._pulling = true;
      this._paused = false;
      this._eof = false;
      this._unreleasedBytes = 0;
      this._nextWriteId = 1;
      this._writeCallbacks = new Map();

      if (endStream) {
        this.writable = false;
        this.writableEnded = true;
        this.writableFinished = true;
        this._ending = true;
        this._finishing = true;
      }

      this._readFn = () => {
        if (!this._paused) this._requestMore();
      };
      this._writeFn = (data, encoding, done) => this._sendChunk(data, done);
      this._finalFn = (done) => this._sendEnd(done);
    }

    emit(name) {
      if (name === 'close') {
        this._closeWanted = true;
        return this._maybeClose();
      }
      const result = EE.prototype.emit.apply(this, arguments);
      if (name === 'end' || name === 'finish') this._maybeClose();
      return result;
    }

    _maybeClose() {
      if (this._closeEmitted || !this._closeWanted) return false;
      if (!this._destroyed && !this.closed && !(this.readableEnded && this.writableFinished)) {
        return false;
      }
      this._closeEmitted = true;
      this.closed = true;
      this.destroyed = true;
      this._session._streams.delete(this._streamId);
      if (this._stream) {
        __stream_close(this._stream);
        this._stream = 0;
      }
      return EE.prototype.emit.call(this, 'close');
    }

    _scheduleClose() {
      if (this._closeEmitted || this._closeScheduled) return;
      this._closeScheduled = true;
      queueMicrotask(() => {
        this._closeScheduled = false;
        this.emit('close');
      });
    }

    _clearWriteCallbacks() {
      this._writeCallbacks.clear();
    }

    _sendChunk(data, done) {
      if (this._destroyed || this.closed || this._session.destroyed) {
        done(codedError('ERR_STREAM_DESTROYED', 'Cannot call write after a stream was destroyed'));
        return;
      }
      const writeId = this._nextWriteId++;
      this._writeCallbacks.set(writeId, done);
      __http2_write(this._session._id, this._streamId, data, false, writeId);
    }

    _sendEnd(done) {
      if (this._destroyed || this.closed || this._session.destroyed) {
        done();
        return;
      }
      const writeId = this._nextWriteId++;
      this._writeCallbacks.set(writeId, done);
      __http2_end(this._session._id, this._streamId, writeId);
    }

    _onWriteDone(writeId, errorMessage) {
      const done = this._writeCallbacks.get(writeId);
      if (!done) return;
      this._writeCallbacks.delete(writeId);
      if (this._destroyed || this.closed) return;
      if (errorMessage !== null && errorMessage !== undefined) {
        done(codedError('ERR_HTTP2_STREAM_ERROR', errorMessage));
      } else {
        done(null);
      }
    }

    _requestMore() {
      if (this._pulling || this._eof || this._destroyed || this.closed || this._paused) return;
      if (this._session.destroyed) return;
      const release = Math.max(0, this._unreleasedBytes - this._buffered);
      this._unreleasedBytes -= release;
      this._pulling = true;
      __http2_stream_pull(this._session._id, this._streamId, release);
    }

    pause() {
      this._paused = true;
      return super.pause();
    }

    resume() {
      this._paused = false;
      const result = super.resume();
      Promise.resolve().then(() => {
        if (
          !this._paused &&
          this._flowing &&
          !this._destroyed &&
          !this.closed &&
          !this._eof &&
          this._buffered < this.highWaterMark
        ) {
          this._requestMore();
        }
      });
      return result;
    }

    _onResponse(status, headersText, endStream) {
      if (this._destroyed || this.closed) return;
      const headers = parseHeadersText(headersText);
      headers[':status'] = Number(status);
      this.endAfterHeaders = !!endStream;
      const flags =
        constants.NGHTTP2_FLAG_END_HEADERS |
        (endStream ? constants.NGHTTP2_FLAG_END_STREAM : 0);
      this.emit('response', headers, flags);
    }

    _onData(arrayBuf) {
      this._pulling = false;
      if (this._destroyed || this.closed) return;
      const buf = Buffer.from(arrayBuf);
      this._unreleasedBytes += buf.byteLength;
      this.push(buf);
      if (
        !this._destroyed &&
        !this.closed &&
        !this._eof &&
        !this._paused &&
        (this._flowing || this._waiters.length > 0) &&
        this._buffered < this.highWaterMark
      ) {
        this._requestMore();
      }
    }

    _onTrailers(headersText) {
      if (this._destroyed || this.closed) return;
      const trailers = parseHeadersText(headersText);
      const flags = constants.NGHTTP2_FLAG_END_HEADERS | constants.NGHTTP2_FLAG_END_STREAM;
      this.emit('trailers', trailers, flags);
    }

    _onEnd() {
      this._pulling = false;
      this._eof = true;
      if (this._destroyed || this.closed) return;
      this.push(null);
    }

    _onReset(rstCode) {
      if (this._closeEmitted) return;
      this._pulling = false;
      this._eof = true;
      this.rstCode = rstCode >>> 0;
      this.aborted = true;
      this.closed = true;
      this._clearWriteCallbacks();
      this._session._streams.delete(this._streamId);
      this.emit('aborted');
      if (this.rstCode !== 0) {
        const error = codedError(
          'ERR_HTTP2_STREAM_ERROR',
          'Stream closed with error code ' + nghttp2ErrorName(this.rstCode),
        );
        super.destroy(error);
      } else {
        this._teardown(null);
      }
    }

    _clearTimeout() {
      if (this._timeoutTimer) {
        clearTimeout(this._timeoutTimer);
        this._timeoutTimer = null;
      }
    }

    _teardown(error) {
      if (this._destroyed) return;
      this._destroyed = true;
      this.destroyed = true;
      this.closed = true;
      this.readable = false;
      this.writable = false;
      this._ended = true;
      this._clearTimeout();
      this._clearWriteCallbacks();
      if (this._stream) {
        __stream_close(this._stream);
        this._stream = 0;
      }
      const waiters = this._waiters.splice(0);
      if (error) {
        this._error = error;
        for (const waiter of waiters) waiter.reject(error);
      } else {
        for (const waiter of waiters) waiter.resolve(null);
      }
      this._scheduleClose();
    }

    close(code, callback) {
      if (typeof code === 'function') {
        callback = code;
        code = constants.NGHTTP2_NO_ERROR;
      }
      if (typeof callback === 'function') {
        if (this._closeEmitted) queueMicrotask(callback);
        else this.once('close', callback);
      }
      if (this.closed || this._destroyed) return;
      this.rstCode = (code === undefined ? constants.NGHTTP2_NO_ERROR : code) >>> 0;
      this.closed = true;
      this._session._streams.delete(this._streamId);
      if (!this._session.destroyed) {
        __http2_stream_close(this._session._id, this._streamId, this.rstCode);
      }
      this._teardown(null);
    }

    destroy(error) {
      if (this._destroyed) return this;
      if (!this.closed) {
        this.closed = true;
        if (this.rstCode === 0 && !(this.readableEnded && this.writableFinished)) {
          this.rstCode = error ? constants.NGHTTP2_INTERNAL_ERROR : constants.NGHTTP2_CANCEL;
        }
        this._session._streams.delete(this._streamId);
        if (!this._session.destroyed) {
          __http2_stream_close(this._session._id, this._streamId, this.rstCode);
        }
      }
      this._clearTimeout();
      this._clearWriteCallbacks();
      return super.destroy(error);
    }

    setTimeout(msecs, callback) {
      if (typeof callback === 'function') this.once('timeout', callback);
      if (this._timeoutTimer) {
        clearTimeout(this._timeoutTimer);
        this._timeoutTimer = null;
      }
      if (typeof msecs === 'number' && msecs > 0 && Number.isFinite(msecs)) {
        const timer = setTimeout(() => {
          this._timeoutTimer = null;
          if (!this.closed && !this._destroyed) this.emit('timeout');
        }, msecs);
        if (timer && typeof timer.unref === 'function') timer.unref();
        this._timeoutTimer = timer;
      }
      return this;
    }
  }

  class ClientHttp2Stream extends Http2Stream {}

  class Http2Session extends EE {
    constructor() {
      super();
      this.connecting = true;
      this.closed = false;
      this.destroyed = false;
      this.alpnProtocol = undefined;
      this.encrypted = false;
      this.type = constants.NGHTTP2_SESSION_CLIENT;
      this._id = 0;
      this._scheme = 'http';
      this._authority = '';
      this._nextStreamId = 1;
      this._nextPingId = 1;
      this._streams = new Map();
      this._pings = new Map();
      this._closeEmitted = false;
      this._timeoutTimer = null;
      this.socket = {
        encrypted: false,
        destroyed: false,
        alpnProtocol: undefined,
        destroy: () => {
          this.destroy();
          return this.socket;
        },
        setTimeout: () => this.socket,
        setNoDelay: () => this.socket,
        ref: () => {
          this.ref();
          return this.socket;
        },
        unref: () => {
          this.unref();
          return this.socket;
        },
        on: () => this.socket,
        once: () => this.socket,
      };
    }

    _clearTimeout() {
      if (this._timeoutTimer) {
        clearTimeout(this._timeoutTimer);
        this._timeoutTimer = null;
      }
    }

    _cancelPings() {
      const pending = [...this._pings.values()];
      this._pings.clear();
      const error = codedError('ERR_HTTP2_PING_CANCEL', 'HTTP2 ping cancelled');
      for (const callback of pending) {
        queueMicrotask(() => callback(error, 0, Buffer.alloc(8)));
      }
    }

    _emitClose() {
      if (this._closeEmitted) return;
      this._closeEmitted = true;
      this.closed = true;
      this.destroyed = true;
      this.connecting = false;
      this.socket.destroyed = true;
      this._clearTimeout();
      this._cancelPings();
      this.emit('close');
    }

    _onEvent(kind, a, b, c, d) {
      switch (kind) {
        case 'connect':
          if (this.destroyed || this._closeEmitted) return;
          this.connecting = false;
          this.alpnProtocol = a;
          this.socket.alpnProtocol = a;
          this.emit('connect', this, this.socket);
          break;
        case 'connectError': {
          if (this._closeEmitted) return;
          const error = new Error(a);
          this.connecting = false;
          this.closed = true;
          this.destroyed = true;
          this.socket.destroyed = true;
          this._clearTimeout();
          this._cancelPings();
          for (const stream of [...this._streams.values()]) {
            stream._teardown(error);
          }
          this._streams.clear();
          this.emit('error', error);
          this._emitClose();
          break;
        }
        case 'response': {
          const stream = this._streams.get(a);
          if (stream) stream._onResponse(b, c, d);
          break;
        }
        case 'data': {
          const stream = this._streams.get(a);
          if (stream) stream._onData(b);
          break;
        }
        case 'trailers': {
          const stream = this._streams.get(a);
          if (stream) stream._onTrailers(b);
          break;
        }
        case 'streamEnd': {
          const stream = this._streams.get(a);
          if (stream) stream._onEnd();
          break;
        }
        case 'writeDone': {
          const stream = this._streams.get(a);
          if (stream) stream._onWriteDone(b, c);
          break;
        }
        case 'streamReset': {
          const stream = this._streams.get(a);
          if (stream) stream._onReset(b);
          break;
        }
        case 'pong': {
          const callback = this._pings.get(a);
          if (!callback) return;
          this._pings.delete(a);
          const buf = Buffer.from(c);
          if (d !== null && d !== undefined) {
            callback(codedError('ERR_HTTP2_PING_CANCEL', d), b, buf);
          } else {
            callback(null, b, buf);
          }
          break;
        }
        case 'goaway':
          this.emit('goaway', a, b, Buffer.from(c));
          break;
        case 'frameError':
          this.emit('frameError', a, b, c);
          break;
        case 'error': {
          const error = new Error(a);
          if (b !== null && b !== undefined) error.code = nghttp2ErrorName(b);
          this.emit('error', error);
          break;
        }
        case 'close': {
          for (const stream of [...this._streams.values()]) {
            stream._teardown(null);
          }
          this._streams.clear();
          this._emitClose();
          break;
        }
      }
    }

    ping(payload, callback) {
      if (typeof payload === 'function') {
        callback = payload;
        payload = Buffer.alloc(8);
      }
      if (typeof callback !== 'function') {
        throw typeError('ERR_INVALID_ARG_TYPE', 'The "callback" argument must be of type function');
      }
      if (!ArrayBuffer.isView(payload)) {
        throw typeError(
          'ERR_INVALID_ARG_TYPE',
          'The "payload" argument must be an instance of Buffer, TypedArray, or DataView',
        );
      }
      if (payload.byteLength !== 8) {
        throw codedError('ERR_HTTP2_PING_LENGTH', 'HTTP2 ping payload must be 8 bytes');
      }
      if (this.closed || this.destroyed) {
        throw codedError('ERR_HTTP2_INVALID_SESSION', 'The session has been destroyed');
      }
      const copy = Buffer.from(payload.buffer, payload.byteOffset, 8).slice();
      const pingId = this._nextPingId++;
      this._pings.set(pingId, callback);
      __http2_ping(this._id, pingId, copy);
      return true;
    }

    close(callback) {
      if (typeof callback === 'function') {
        if (this._closeEmitted) queueMicrotask(callback);
        else this.once('close', callback);
      }
      if (this.closed || this.destroyed) return;
      this.closed = true;
      __http2_session_close(this._id);
    }

    destroy(error, code) {
      if (typeof error === 'number' && code === undefined) {
        code = error;
        error = undefined;
      }
      if (this.destroyed) return;
      this.closed = true;
      this.destroyed = true;
      this.connecting = false;
      this.socket.destroyed = true;
      this._clearTimeout();
      const rstCode = (code === undefined ? constants.NGHTTP2_NO_ERROR : code) >>> 0;
      __http2_session_destroy(this._id, rstCode);
      this._cancelPings();
      for (const stream of [...this._streams.values()]) {
        stream._teardown(error || null);
      }
      this._streams.clear();
      queueMicrotask(() => {
        if (error !== undefined && error !== null) this.emit('error', error);
        this._emitClose();
      });
    }

    ref() {
      if (!this.destroyed) __http2_session_ref(this._id, true);
      return this;
    }

    unref() {
      if (!this.destroyed) __http2_session_ref(this._id, false);
      return this;
    }

    setTimeout(msecs, callback) {
      if (typeof callback === 'function') this.once('timeout', callback);
      this._clearTimeout();
      if (typeof msecs === 'number' && msecs > 0 && Number.isFinite(msecs)) {
        const timer = setTimeout(() => {
          this._timeoutTimer = null;
          if (!this.closed && !this.destroyed) this.emit('timeout');
        }, msecs);
        if (timer && typeof timer.unref === 'function') timer.unref();
        this._timeoutTimer = timer;
      }
      return this;
    }
  }

  class ClientHttp2Session extends Http2Session {
    request(headers, options) {
      if (this.closed || this.destroyed) {
        throw codedError('ERR_HTTP2_INVALID_SESSION', 'The session has been destroyed');
      }
      const settings = options || {};
      const normalized = normalizeRequestHeaders(headers, this);
      const endStream =
        typeof settings.endStream === 'boolean'
          ? settings.endStream
          : NO_BODY_METHODS.has(normalized.method);
      const streamId = this._nextStreamId++;
      const stream = new ClientHttp2Stream(this, streamId, normalized.sent, endStream);
      this._streams.set(streamId, stream);
      __http2_request(
        this._id,
        streamId,
        normalized.method,
        normalized.scheme,
        normalized.authority,
        normalized.path,
        normalized.flat,
        endStream,
      );
      return stream;
    }
  }

  function connect(authority, options, listener) {
    if (typeof options === 'function') {
      listener = options;
      options = {};
    }
    const opts = options || {};
    const parsed = parseAuthority(authority);

    if (opts.pfx !== undefined) {
      throw codedError('ENOTSUP', 'node:http2: pfx is not supported');
    }
    if (opts.passphrase !== undefined) {
      throw codedError('ENOTSUP', 'node:http2: passphrase is not supported');
    }
    const ca = parsed.isHttps ? pemText(opts.ca, 'ca') || '' : '';
    const insecure = parsed.isHttps && opts.rejectUnauthorized === false;
    const cert = parsed.isHttps ? pemText(opts.cert, 'cert') || '' : '';
    const key = parsed.isHttps ? pemText(opts.key, 'key') || '' : '';
    const servername =
      parsed.isHttps && typeof opts.servername === 'string' && opts.servername.length > 0
        ? opts.servername
        : '';

    const settingsJson =
      opts.settings && typeof opts.settings === 'object' ? JSON.stringify(opts.settings) : '';

    const session = new ClientHttp2Session();
    session._scheme = parsed.scheme;
    session._authority = parsed.authorityHeader;
    session.encrypted = parsed.isHttps;
    session.socket.encrypted = parsed.isHttps;
    if (typeof listener === 'function') session.once('connect', listener);

    session._id = __http2_connect(
      parsed.host,
      parsed.port,
      parsed.isHttps,
      ca,
      insecure,
      cert,
      key,
      servername,
      settingsJson,
      (kind, a, b, c, d) => session._onEvent(kind, a, b, c, d),
    );
    return session;
  }

  const api = {
    connect,
    constants,
    ClientHttp2Session,
    ClientHttp2Stream,
    Http2Session,
    Http2Stream,
    sensitiveHeaders,
    getDefaultSettings,
  };
  api.default = api;
  global.__http2_module = api;
})(globalThis);
