// node:net - TCP and IPC socket API, Node.js compatible.
//
// Minimal implementation for @botiverse/oar compatibility:
// - Socket class for instanceof checks
// - unref() / ref() methods (no-op, since we don't have Node's event loop control)
// - isIP / isIPv4 / isIPv6 from Rust side

(function (global) {
  'use strict';

  // Socket class - minimal implementation
  // oar only uses: instanceof Socket, socket.unref()
  class Socket {
    constructor(options) {
      this._handle = null;
      this._unrefed = false;
      
      // If constructed with { fd: 3, readable: true, writable: true },
      // it's wrapping an existing file descriptor (oar uses this for IPC pipe)
      if (options && typeof options.fd === 'number') {
        this._fd = options.fd;
      }
    }

    unref() {
      // In Node.js, unref() allows the process to exit even if this socket is open.
      // In xmas we don't have event loop ref counting, so this is a no-op.
      this._unrefed = true;
      return this;
    }

    ref() {
      this._unrefed = false;
      return this;
    }

    // Minimal stubs to prevent crashes if called
    destroy(error) {
      this._handle = null;
      return this;
    }

    get destroyed() {
      return this._handle === null;
    }
  }

  // Export as node:net module
  const api = {
    Socket,
    isIP: global.isIP,
    isIPv4: global.isIPv4,
    isIPv6: global.isIPv6,
  };
  
  api.default = api;
  global.__net_module = api;
})(globalThis);
