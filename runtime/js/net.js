// node:net - TCP and local-domain sockets, on the native socket layer in sockets.rs.
//
// A Socket is a Duplex: pipe(), readline over it and the async iterator all come from
// stream.js rather than from anything written here. What this file adds is the part
// stream.js has no opinion about: connecting, accepting, addressing, and deciding when
// 'close' is the truth rather than the first half of it.
//
// Every native call below is id-keyed. net and sockets.js share one native table, so the
// ids net hands out start far above the counter sockets.js runs from 1.
(function (global) {
  'use strict';

  const EE = global.EventEmitter;
  const Duplex = global.__stream_module.Duplex;

  const ID_BASE = 0x40000000;
  let nextSocketId = ID_BASE;
  const nextId = () => {
    nextSocketId += 1;
    return nextSocketId;
  };

  // Node's own test: a numeric string is a port, anything else is a path.
  const isPipeName = (value) => typeof value === 'string' && String(Number(value)) !== value;

  const noop = () => {};

  function nodeError(message, code) {
    const error = new Error(message);
    if (code) error.code = code;
    return error;
  }

  function notSupported(message) {
    return nodeError(message, 'ENOTSUP');
  }

  // The native layer reports a failure as the os error's text ("... (os error 98)").
  // The code node callers branch on, EADDRINUSE above all, is read from that errno in
  // Rust, so it does not depend on the platform's wording.
  function netError(reason, syscall) {
    const error = reason instanceof Error ? reason : new Error(String(reason === undefined ? 'socket error' : reason));
    if (!error.code) {
      const code = __net_error_code(error.message || '');
      if (code) error.code = code;
    }
    if (syscall && !error.syscall) error.syscall = syscall;
    return error;
  }

  const closedError = () => nodeError('This socket has been ended by the other party', 'ERR_STREAM_DESTROYED');

  // "127.0.0.1:443" or "[::1]:443", the way Rust prints a SocketAddr.
  function parseAddress(text) {
    const raw = String(text || '');
    const cut = raw.lastIndexOf(':');
    if (cut < 0) return null;
    const address = raw.slice(0, cut).replace(/^\[|\]$/g, '');
    const port = Number(raw.slice(cut + 1));
    if (!Number.isFinite(port)) return null;
    return { address: address, family: address.indexOf(':') >= 0 ? 'IPv6' : 'IPv4', port: port };
  }

  // A connect and an accept answer "remote\u0000local"; a bind answers "ip\u0000port".
  function splitPair(text) {
    const raw = String(text || '');
    const cut = raw.indexOf('\u0000');
    if (cut < 0) return [raw, ''];
    return [raw.slice(0, cut), raw.slice(cut + 1)];
  }

  function normalizeConnect(args) {
    const first = args[0];
    if (first && typeof first === 'object') {
      if (first.path !== undefined && first.path !== null && first.path !== '') {
        return { path: String(first.path), host: 'localhost', port: 0 };
      }
      return {
        path: null,
        host: typeof first.host === 'string' && first.host ? first.host : 'localhost',
        port: Number(first.port),
        lookup: typeof first.lookup === 'function' ? first.lookup : null,
        family: Number(first.family) || 0,
        hints: Number(first.hints) || 0,
      };
    }
    if (isPipeName(first)) return { path: String(first), host: 'localhost', port: 0, lookup: null, family: 0, hints: 0 };
    return {
      path: null,
      host: typeof args[1] === 'string' && args[1] ? args[1] : 'localhost',
      port: Number(first),
      lookup: null,
      family: 0,
      hints: 0,
    };
  }

  function normalizeListen(args) {
    const first = args[0];
    if (first && typeof first === 'object') {
      if (first.path !== undefined && first.path !== null && first.path !== '') {
        return { path: String(first.path), host: '0.0.0.0', port: 0 };
      }
      return {
        path: null,
        host: typeof first.host === 'string' && first.host ? first.host : '0.0.0.0',
        port: Number(first.port) || 0,
      };
    }
    if (isPipeName(first)) return { path: String(first), host: '0.0.0.0', port: 0 };
    return {
      path: null,
      host: typeof args[1] === 'string' && args[1] ? args[1] : '0.0.0.0',
      port: Number(first) || 0,
    };
  }

  class Socket extends Duplex {
    constructor(options) {
      super({});
      const settings = options || {};
      if (typeof settings.fd === 'number') {
        throw notSupported('a Socket over an existing file descriptor is not implemented: xmas owns every socket it creates');
      }
      this._id = 0;
      this._gone = false;
      this._pulling = false;
      this._eof = false;
      this._ready = Promise.resolve();
      this._closeWanted = false;
      this._closeEmitted = false;
      this._hadError = false;
      this._timeoutMs = 0;
      this._timeoutTimer = null;
      this._unrefed = false;
      this._pipePath = null;
      this.connecting = false;
      this.pending = false;
      this.allowHalfOpen = settings.allowHalfOpen === undefined ? false : !!settings.allowHalfOpen;
      this.server = null;
      this.remoteAddress = undefined;
      this.remoteFamily = undefined;
      this.remotePort = undefined;
      this.localAddress = undefined;
      this.localFamily = undefined;
      this.localPort = undefined;

      // stream.js calls these as this._readFn(), so they have to carry their own this.
      this._readFn = () => this._pump();
      this._writeFn = (data, encoding, done) => this._send(data, done);
      this._finalFn = (done) => this._finish(done);
    }

    // The read side emits 'close' as soon as its queue drains and the write side emits it
    // when it finishes, so both fire early and fire twice. This socket emits it once, when
    // both halves are actually done or the socket was destroyed.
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
      if (!this._destroyed && !(this.readableEnded && this.writableFinished)) return false;
      this._closeEmitted = true;
      this._teardown();
      return EE.prototype.emit.call(this, 'close', !!this._hadError);
    }

    _teardown() {
      if (this._gone) return;
      this._gone = true;
      this.connecting = false;
      this.pending = false;
      if (this._timeoutTimer) {
        clearTimeout(this._timeoutTimer);
        this._timeoutTimer = null;
      }
      const id = this._id;
      this._id = 0;
      if (id) {
        // Shuts the connection down under any read that is parked on it.
        try {
          __sockets_close(id);
        } catch (ignored) {
          // The native side had already dropped it.
        }
      }
    }

    destroy(error) {
      if (error) this._hadError = true;
      this._teardown();
      return super.destroy(error);
    }

    // One read at a time. stream.js drops _reading before this returns, so the guard has
    // to live here or every _flush would park another read on the same socket.
    _pump() {
      if (this._pulling || this._gone || this._eof || !this._id) return;
      this._pulling = true;
      const socket = this;
      // A read can be asked for before the connection is up: an async iterator starts
      // pulling as soon as it is created. The native table only knows the id once the
      // connect settles, so the read waits the same way a write does.
      this._ready.then(() => {
        if (socket._gone || socket._eof || !socket._id) {
          socket._pulling = false;
          return;
        }
        let started;
        try {
          started = __sockets_read(socket._id);
        } catch (error) {
          socket._pulling = false;
          socket.destroy(netError(error, 'read'));
          return;
        }
        Promise.resolve(started).then((chunk) => {
          socket._pulling = false;
          if (socket._gone) return;
          socket._touch();
          if (chunk === 'eof') {
            socket._remoteEnd();
            return;
          }
          if (socket.push(chunk) && !socket._gone && !socket._eof) {
            socket._pump();
          }
        }, (error) => {
          socket._pulling = false;
          if (socket._gone) return;
          socket.destroy(netError(error, 'read'));
        });
      });
    }

    _remoteEnd() {
      if (this._eof || this._gone) return;
      this._eof = true;
      this.push(null);
      if (!this.allowHalfOpen) this.end();
    }

    _send(data, done) {
      if (this._gone || !this._id) {
        done(closedError());
        return;
      }
      // A write issued right after connect() has to wait: the native table only learns the
      // id once the connection is up.
      this._ready.then(() => {
        if (this._gone || !this._id) {
          done(closedError());
          return;
        }
        let started;
        try {
          started = __sockets_write(this._id, data);
        } catch (error) {
          this._teardown();
          done(netError(error, 'write'));
          return;
        }
        this._touch();
        Promise.resolve(started).then(() => {
          done(null);
        }, (error) => {
          this._teardown();
          done(netError(error, 'write'));
        });
      });
    }

    _finish(done) {
      if (this._gone || !this._id) {
        done();
        return;
      }
      this._ready.then(() => {
        if (!this._gone && this._id) {
          // A half close: the peer sees the end of the stream and can still answer.
          try {
            __sockets_end(this._id);
          } catch (ignored) {
            // Nothing left to shut down.
          }
        }
        done();
      });
    }

    _setAddresses(remote, local) {
      if (this._pipePath !== null) {
        this.remoteAddress = remote || this._pipePath;
        this.localAddress = local || this._pipePath;
        this.remoteFamily = 'unix';
        this.localFamily = 'unix';
        this.remotePort = undefined;
        this.localPort = undefined;
        return;
      }
      const peer = parseAddress(remote);
      if (peer) {
        this.remoteAddress = peer.address;
        this.remoteFamily = peer.family;
        this.remotePort = peer.port;
      }
      const own = parseAddress(local);
      if (own) {
        this.localAddress = own.address;
        this.localFamily = own.family;
        this.localPort = own.port;
      }
    }

    _adopt(id, remote, local, pipePath) {
      this._id = id;
      this._pipePath = pipePath === undefined ? null : pipePath;
      this.connecting = false;
      this.pending = false;
      this._setAddresses(remote, local);
      this._pump();
    }

    connect() {
      const args = Array.prototype.slice.call(arguments);
      let callback = null;
      if (args.length && typeof args[args.length - 1] === 'function') callback = args.pop();
      const target = normalizeConnect(args);
      if (callback) this.once('connect', callback);
      if (this._id || this.connecting) {
        throw nodeError('Socket is already connected', 'ERR_SOCKET_ALREADY_CONNECTED');
      }
      if (target.path === null && !Number.isFinite(target.port)) {
        throw nodeError('connect: the port must be a number', 'ERR_INVALID_ARG_VALUE');
      }
      const id = nextId();
      this._id = id;
      this._pipePath = target.path;
      this.connecting = true;
      this.pending = true;

      const onConnected = (text) => {
        this.connecting = false;
        this.pending = false;
        if (this._gone) return;
        const pair = splitPair(text);
        this._setAddresses(pair[0], pair[1]);
        this.emit('connect');
        this.emit('ready');
        this._pump();
      };
      const onConnectError = (error) => {
        this.connecting = false;
        this.pending = false;
        this.destroy(netError(error, 'connect'));
      };

      if (target.path === null && target.lookup) {
        this._ready = new Promise((resolve, reject) => {
          const failLookup = (error) => {
            this.connecting = false;
            this.pending = false;
            this._teardown();
            const failure = netError(error, 'lookup');
            setTimeout(() => this.destroy(failure), 0);
            reject(failure);
          };
          queueMicrotask(() => {
            if (this._gone) {
              resolve();
              return;
            }
            try {
              target.lookup(
                target.host,
                { family: target.family, hints: target.hints, all: false },
                (err, address, family) => {
                  if (this._gone) {
                    resolve();
                    return;
                  }
                  if (err) {
                    failLookup(err);
                    return;
                  }
                  let resolvedAddress = address;
                  let resolvedFamily = family;
                  if (Array.isArray(address)) {
                    const first = address[0];
                    resolvedAddress = typeof first === 'string' ? first : first && first.address;
                    resolvedFamily = first && first.family ? first.family : family;
                  } else if (address && typeof address === 'object') {
                    resolvedAddress = address.address;
                    resolvedFamily = address.family || family;
                  }
                  if (typeof resolvedAddress !== 'string' || !resolvedAddress) {
                    failLookup(new Error('lookup returned no address'));
                    return;
                  }
                  this.emit('lookup', null, resolvedAddress, resolvedFamily, target.host);
                  let started;
                  try {
                    started = __sockets_connect(id, resolvedAddress, target.port);
                  } catch (error) {
                    onConnectError(error);
                    reject(error);
                    return;
                  }
                  Promise.resolve(started).then((text) => {
                    onConnected(text);
                    resolve();
                  }, (error) => {
                    onConnectError(error);
                    reject(error);
                  });
                }
              );
            } catch (error) {
              failLookup(error);
            }
          });
        });
        this._ready.catch(noop);
        return this;
      }

      let started;
      try {
        started = target.path === null
          ? __sockets_connect(id, target.host, target.port)
          : __sockets_connect_pipe(id, target.path);
      } catch (error) {
        this._teardown();
        this._ready = Promise.resolve();
        const failure = netError(error, 'connect');
        setTimeout(() => this.destroy(failure), 0);
        return this;
      }

      this._ready = Promise.resolve(started).then(onConnected, onConnectError);
      return this;
    }

    address() {
      if (!this._id) return null;
      if (this._pipePath !== null) return this._pipePath;
      if (this.localAddress === undefined) return null;
      return { address: this.localAddress, family: this.localFamily, port: this.localPort };
    }

    // Nagle and keepalive are real socket options, so they are set on the real socket
    // rather than accepted and dropped. Both wait for the connection like a write does.
    setNoDelay(noDelay) {
      const on = noDelay === undefined ? true : !!noDelay;
      this._ready.then(() => {
        if (this._gone || !this._id) return;
        try {
          __sockets_nodelay(this._id, on);
        } catch (ignored) {
          // The socket went away between the check and the call.
        }
      });
      return this;
    }

    setKeepAlive(enable, initialDelay) {
      const on = !!enable;
      const delay = Number(initialDelay) > 0 ? Number(initialDelay) : 0;
      this._ready.then(() => {
        if (this._gone || !this._id) return;
        try {
          __sockets_keepalive(this._id, on, delay);
        } catch (ignored) {
          // The socket went away between the check and the call.
        }
      });
      return this;
    }

    _armTimeout() {
      if (this._timeoutTimer) {
        clearTimeout(this._timeoutTimer);
        this._timeoutTimer = null;
      }
      if (this._gone || !this._timeoutMs) return;
      const socket = this;
      this._timeoutTimer = setTimeout(function () {
        socket._timeoutTimer = null;
        if (socket._gone) return;
        socket.emit('timeout');
      }, this._timeoutMs);
      if (this._unrefed && this._timeoutTimer && typeof this._timeoutTimer.unref === 'function') {
        this._timeoutTimer.unref();
      }
    }

    _touch() {
      if (this._timeoutMs && !this._gone) this._armTimeout();
    }

    setTimeout(ms, callback) {
      if (callback) this.once('timeout', callback);
      this._timeoutMs = Number(ms) > 0 ? Number(ms) : 0;
      this._armTimeout();
      return this;
    }

    // xmas holds the process open for every parked native operation, and a listening
    // socket or a socket with a read parked is exactly that. There is no reference count
    // to lower, so ref and unref are bookkeeping only; the flag does reach the idle timer.
    ref() {
      this._unrefed = false;
      if (this._timeoutTimer && typeof this._timeoutTimer.ref === 'function') this._timeoutTimer.ref();
      return this;
    }

    unref() {
      this._unrefed = true;
      if (this._timeoutTimer && typeof this._timeoutTimer.unref === 'function') this._timeoutTimer.unref();
      return this;
    }
  }

  class Server extends EE {
    constructor(options, connectionListener) {
      super();
      let settings = options;
      let listener = connectionListener;
      if (typeof settings === 'function') {
        listener = settings;
        settings = undefined;
      }
      const config = settings || {};
      this.allowHalfOpen = config.allowHalfOpen === undefined ? false : !!config.allowHalfOpen;
      this.maxConnections = undefined;
      this.listening = false;
      this._handle = 0;
      this._bound = false;
      this._connections = 0;
      this._address = null;
      this._pipePath = null;
      this._closing = false;
      this._closeEmitted = false;
      this._unrefed = false;
      if (typeof listener === 'function') this.on('connection', listener);
    }

    listen() {
      const args = Array.prototype.slice.call(arguments);
      let callback = null;
      if (args.length && typeof args[args.length - 1] === 'function') callback = args.pop();
      if (this._handle) {
        throw nodeError('Listen method has been called more than once without closing.', 'ERR_SERVER_ALREADY_LISTEN');
      }
      if (callback) this.once('listening', callback);
      const target = normalizeListen(args);
      const id = nextId();
      this._handle = id;
      this._pipePath = target.path;
      this._closing = false;

      let started;
      try {
        started = target.path === null
          ? __sockets_listen(id, target.host, target.port)
          : __sockets_listen_pipe(id, target.path);
      } catch (error) {
        this._handle = 0;
        const failure = netError(error, 'bind');
        setTimeout(() => this.emit('error', failure), 0);
        return this;
      }

      Promise.resolve(started).then((text) => {
        if (this._handle !== id) {
          // close() landed while the bind was still in flight: give the port back.
          try {
            __sockets_unlisten(id);
          } catch (ignored) {
            // The bind had not finished registering the listener.
          }
          this._maybeClose();
          return;
        }
        if (target.path === null) {
          const pair = splitPair(text);
          this._address = {
            address: pair[0],
            family: pair[0].indexOf(':') >= 0 ? 'IPv6' : 'IPv4',
            port: Number(pair[1]) || 0,
          };
        } else {
          this._address = String(text);
        }
        this._bound = true;
        this.listening = true;
        this.emit('listening');
        if (this._handle === id) this._accept();
      }, (error) => {
        if (this._handle !== id) return;
        this._handle = 0;
        this.emit('error', netError(error, 'bind'));
      });
      return this;
    }

    // One accept in flight at a time, re-armed after each connection. close() wakes the
    // parked one with "eof", which is the loop's only exit.
    _accept() {
      if (!this._handle) return;
      const serverId = this._handle;
      const id = nextId();
      let started;
      try {
        started = __sockets_accept(serverId, id);
      } catch (error) {
        if (!this._handle) {
          this._maybeClose();
          return;
        }
        this.emit('error', netError(error, 'accept'));
        return;
      }
      Promise.resolve(started).then((text) => {
        if (text === 'eof') {
          if (this._handle) this._accept();
          else this._maybeClose();
          return;
        }
        if (!this._handle) {
          // Accepted after close was asked for: refuse it rather than leak the connection.
          try {
            __sockets_close(id);
          } catch (ignored) {
            // Nothing to close.
          }
          this._maybeClose();
          return;
        }
        const pair = splitPair(text);
        const socket = new Socket({ allowHalfOpen: this.allowHalfOpen });
        socket._adopt(id, pair[0], pair[1], this._pipePath);
        socket.server = this;
        this._connections += 1;
        const server = this;
        socket.once('close', function () {
          server._connections -= 1;
          if (server._connections <= 0) server._maybeClose();
        });
        if (this.maxConnections && this._connections > this.maxConnections) {
          socket.destroy();
        } else {
          this.emit('connection', socket);
        }
        this._accept();
      }, (error) => {
        if (!this._handle) {
          this._maybeClose();
          return;
        }
        this.emit('error', netError(error, 'accept'));
        // A failure to accept is not a reason to stop accepting, but retrying in the same
        // tick would spin if it keeps failing.
        if (this._handle) {
          const server = this;
          setTimeout(function () {
            if (server._handle) server._accept();
          }, 0);
        }
      });
    }

    _maybeClose() {
      if (this._closeEmitted || !this._closing) return false;
      if (this._handle !== 0 || this._connections > 0) return false;
      this._closeEmitted = true;
      return this.emit('close');
    }

    close(callback) {
      if (typeof callback === 'function') this.once('close', callback);
      if (this._handle === 0 && !this._bound) {
        if (typeof callback === 'function') this.removeListener('close', callback);
        const failure = nodeError('Server is not running.', 'ERR_SERVER_NOT_RUNNING');
        const server = this;
        setTimeout(function () {
          server.emit('error', failure);
        }, 0);
        return this;
      }
      this._closing = true;
      this.listening = false;
      const id = this._handle;
      this._handle = 0;
      if (id) {
        try {
          __sockets_unlisten(id);
        } catch (ignored) {
          // The listener was already gone.
        }
      }
      this._maybeClose();
      return this;
    }

    address() {
      if (!this.listening || this._address === null) return null;
      if (typeof this._address === 'string') return this._address;
      return {
        address: this._address.address,
        family: this._address.family,
        port: this._address.port,
      };
    }

    getConnections(callback) {
      if (typeof callback === 'function') {
        const count = this._connections;
        setTimeout(function () {
          callback(null, count);
        }, 0);
      }
      return this;
    }

    ref() {
      this._unrefed = false;
      return this;
    }

    unref() {
      this._unrefed = true;
      return this;
    }
  }

  function createServer(options, connectionListener) {
    return new Server(options, connectionListener);
  }

  function connect() {
    const args = Array.prototype.slice.call(arguments);
    const first = args[0];
    const socket = new Socket(first && typeof first === 'object' ? first : undefined);
    return Socket.prototype.connect.apply(socket, args);
  }

  const api = {
    Socket: Socket,
    Stream: Socket,
    Server: Server,
    createServer: createServer,
    connect: connect,
    createConnection: connect,
    isIP: global.isIP,
    isIPv4: global.isIPv4,
    isIPv6: global.isIPv6,
  };
  api.default = api;
  global.__net_module = api;
})(globalThis);
