// sockets: connect() from the WinterCG sockets proposal, spelled the way cloudflare:sockets
// spells it, plus UDPSocket for the datagram side of the same idea. A socket is one id behind two
// web streams, so a read is a pull and a write is a write; nothing here reads ahead of the caller
// or buffers what nobody asked for.
//
// The one thing UDP changes: the readable side is a stream of datagrams, so the edges matter. One
// enqueued chunk is one datagram, exactly as it arrived, and an empty datagram is still a
// datagram rather than an end of stream.

// An IIFE for the same reason as temporal.js: as a script, connect, listen and the rest would
// otherwise be global bindings. __sockets_module is the one thing installed.
(function () {
  let nextSocket = 1;
  const EOF = 'eof';

  const typeError = (message) => new TypeError(message);

  // lowest is the smallest port allowed: 1 for connect, 0 for listen (0 asks the kernel for one).
  const readAddress = (address, lowest) => {
    if (address === null || typeof address !== 'object') {
      throw typeError('address must be an object');
    }
    const hasPath = typeof address.path === 'string' && address.path.length > 0;
    const hasHostname = typeof address.hostname === 'string' && address.hostname.length > 0;

    if (hasPath && hasHostname) {
      throw typeError('specify path or hostname+port, not both');
    }
    if (!hasPath && !hasHostname) {
      throw typeError('address needs path or hostname');
    }

    if (hasPath) {
      return { type: 'path', path: address.path };
    }

    const hostname = address.hostname;
    const port = address.port;
    if (typeof port !== 'number' || !Number.isInteger(port) || port < lowest || port > 65535) {
      throw typeError('port must be an integer between ' + lowest + ' and 65535');
    }
    return { type: 'tcp', hostname, port };
  };

  const connect = (address, options) => {
    const addr = readAddress(address, 1);
    if (options !== undefined && options !== null) {
      const transport = options.secureTransport;
      if (transport !== undefined && transport !== 'off') {
        throw typeError('secureTransport is not supported: this socket is plain TCP');
      }
    }

    const id = nextSocket;
    nextSocket += 1;

    let running = true;
    let resolveClosed;
    const closed = new Promise((resolve) => {
      resolveClosed = resolve;
    });
    const finish = () => {
      if (!running) {
        return;
      }
      running = false;
      resolveClosed();
    };

    const opened = (addr.type === 'path'
      ? __sockets_connect_pipe(id, addr.path)
      : __sockets_connect(id, addr.hostname, addr.port)
    ).then((text) => {
      const parts = String(text).split('\0');
      return { remoteAddress: parts[0], localAddress: parts[1] };
    });
    // A connect that fails is reported on opened, and the streams have nothing behind them. Handle
    // it here so a caller who only uses the socket does not also get an unhandled rejection.
    opened.catch(() => {
      finish();
      __sockets_close(id);
    });
    // A write or a read may be issued before the connection is up; the handle only exists once it
    // is, so both wait here rather than failing with "the socket is closed" for a socket that is
    // still being opened.
    const ready = opened.then(
      () => undefined,
      () => undefined,
    );

    const readable = new ReadableStream(
      {
        async pull(controller) {
          if (!running) {
            controller.close();
            return;
          }
          await ready;
          const chunk = await __sockets_read(id);
          if (typeof chunk === 'string') {
            controller.close();
            finish();
            __sockets_close(id);
            return;
          }
          controller.enqueue(new Uint8Array(chunk));
        },
        cancel() {
          finish();
          __sockets_close(id);
        },
      },
      { highWaterMark: 0 },
    );

    const writable = new WritableStream(
      {
        async write(chunk) {
          await ready;
          if (!running) {
            throw typeError('the socket is closed');
          }
          await __sockets_write(id, chunk);
        },
        async close() {
          if (!running) {
            return;
          }
          // A half close: the other side sees the end of the body, and whatever it still sends is
          // readable here.
          __sockets_end(id);
        },
        async abort() {
          finish();
          __sockets_close(id);
        },
      },
      { highWaterMark: 0 },
    );

    return {
      readable,
      writable,
      opened,
      closed,
      close() {
        finish();
        __sockets_close(id);
        return Promise.resolve();
      },
      startTls() {
        return Promise.reject(typeError('startTls is not supported'));
      },
    };
  };

  const openDatagram = (options) => {
    const remoteAddress = options.remoteAddress;
    if (typeof remoteAddress !== 'string' || remoteAddress.length === 0) {
      throw typeError('remoteAddress must be a non-empty string');
    }
    const remotePort = options.remotePort;
    if (
      typeof remotePort !== 'number' ||
      !Number.isInteger(remotePort) ||
      remotePort < 1 ||
      remotePort > 65535
    ) {
      throw typeError('remotePort must be an integer between 1 and 65535');
    }
    const localAddress = options.localAddress === undefined ? '' : options.localAddress;
    if (typeof localAddress !== 'string') {
      throw typeError('localAddress must be a string');
    }
    const localPort = options.localPort === undefined ? 0 : options.localPort;
    if (
      typeof localPort !== 'number' ||
      !Number.isInteger(localPort) ||
      localPort < 0 ||
      localPort > 65535
    ) {
      throw typeError('localPort must be an integer between 0 and 65535');
    }

    const id = nextSocket;
    nextSocket += 1;

    let running = true;
    let resolveClosed;
    const closed = new Promise((resolve) => {
      resolveClosed = resolve;
    });
    const finish = () => {
      if (!running) {
        return;
      }
      running = false;
      resolveClosed();
    };

    const opened = __udp_open(id, remoteAddress, remotePort, localAddress, localPort).then((text) => {
      const parts = String(text).split('\0');
      return { localAddress: parts[0], localPort: Number(parts[1]) };
    });
    opened.catch(() => {
      finish();
      __udp_close(id);
    });
    const ready = opened.then(
      () => undefined,
      () => undefined,
    );

    const readable = new ReadableStream(
      {
        async pull(controller) {
          if (!running) {
            controller.close();
            return;
          }
          await ready;
          const datagram = await __udp_recv(id);
          if (typeof datagram === 'string') {
            controller.close();
            finish();
            __udp_close(id);
            return;
          }
          // One datagram, whole: the buffer becomes the chunk as it is, no reassembly and no
          // coalescing with whatever came before it.
          controller.enqueue(new Uint8Array(datagram));
        },
        cancel() {
          finish();
          __udp_close(id);
        },
      },
      { highWaterMark: 0 },
    );

    const writable = new WritableStream(
      {
        async write(chunk) {
          await ready;
          if (!running) {
            throw typeError('the socket is closed');
          }
          // One write, one datagram. A chunk over 65507 bytes is refused by the host side rather
          // than split, because splitting would invent message boundaries the caller did not ask
          // for.
          await __udp_send(id, chunk);
        },
        async close() {
          // Nothing to say: a datagram socket has no end of stream to send.
        },
        async abort() {
          finish();
          __udp_close(id);
        },
      },
      { highWaterMark: 0 },
    );

    return {
      readable,
      writable,
      opened,
      closed,
      close() {
        finish();
        __udp_close(id);
        return Promise.resolve();
      },
    };
  };

  class UDPSocket {
    constructor(options) {
      if (options === null || typeof options !== 'object') {
        throw typeError('UDPSocket takes an object with remoteAddress and remotePort');
      }
      const socket = openDatagram(options);
      this.readable = socket.readable;
      this.writable = socket.writable;
      this.opened = socket.opened;
      this.closed = socket.closed;
      this.close = () => socket.close();
    }
  }

  const listen = (address, options) => {
    const addr = readAddress(address, 0);
    if (options !== undefined && options !== null) {
      const transport = options.secureTransport;
      if (transport !== undefined && transport !== 'off') {
        throw typeError('secureTransport is not supported: this socket is plain TCP');
      }
    }

    const id = nextSocket;
    nextSocket += 1;

    let running = true;
    let resolveClosed;
    const closed = new Promise((resolve) => {
      resolveClosed = resolve;
    });
    const finish = () => {
      if (!running) {
        return;
      }
      running = false;
      resolveClosed();
    };

    const opened = (addr.type === 'path'
      ? __sockets_listen_pipe(id, addr.path)
      : __sockets_listen(id, addr.hostname, addr.port)
    ).then((text) => {
      // A path listener has no port: the path is its whole address.
      if (addr.type === 'path') return { localAddress: String(text) };
      const parts = String(text).split('\0');
      return { localAddress: parts[0], localPort: Number(parts[1]) };
    });
    opened.catch(() => {
      finish();
      __sockets_unlisten(id);
    });
    const ready = opened.then(
      () => undefined,
      () => undefined,
    );

    const accept = async () => {
      await ready;
      if (!running) {
        return null;
      }
      const connectionId = nextSocket;
      nextSocket += 1;
      const text = await __sockets_accept(id, connectionId);
      if (typeof text === 'string' && text === EOF) {
        finish();
        __sockets_unlisten(id);
        return null;
      }
      const parts = String(text).split('\0');
      const remoteAddress = parts[0];
      const localAddress = parts[1];

      const readable = new ReadableStream(
        {
          async pull(controller) {
            const chunk = await __sockets_read(connectionId);
            if (typeof chunk === 'string') {
              controller.close();
              __sockets_close(connectionId);
              return;
            }
            controller.enqueue(new Uint8Array(chunk));
          },
          cancel() {
            __sockets_close(connectionId);
          },
        },
        { highWaterMark: 0 },
      );

      const writable = new WritableStream(
        {
          async write(chunk) {
            await __sockets_write(connectionId, chunk);
          },
          async close() {
            __sockets_end(connectionId);
          },
          async abort() {
            __sockets_close(connectionId);
          },
        },
        { highWaterMark: 0 },
      );

      return {
        readable,
        writable,
        remoteAddress,
        localAddress,
        close() {
          __sockets_close(connectionId);
          return Promise.resolve();
        },
      };
    };

    return {
      accept,
      opened,
      closed,
      close() {
        finish();
        __sockets_unlisten(id);
        return Promise.resolve();
      },
    };
  };

  globalThis.__sockets_module = { connect, listen, UDPSocket, default: { connect, listen, UDPSocket } };
})();
