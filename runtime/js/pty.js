// xmas:pty: POSIX pseudo-terminal interface over modules/pty.rs + host/pty.rs.

(function (global) {
  'use strict';

  let nextId = 1;

  function serializeEnv(env) {
    if (env === undefined || env === null) return '';
    const clean = {};
    for (const key of Object.keys(env)) {
      const value = env[key];
      if (value !== undefined) clean[key] = String(value);
    }
    return JSON.stringify(clean);
  }

  function spawn(file, args, options) {
    if (typeof file !== 'string' || file === '') {
      throw new TypeError('pty.spawn: file must be a non-empty string');
    }
    const argv = Array.isArray(args) ? args.map(String) : [];
    const opts = options && typeof options === 'object' ? options : {};
    const cwd = opts.cwd === undefined || opts.cwd === null ? '' : String(opts.cwd);
    const envJson = serializeEnv(opts.env);
    const cols = typeof opts.cols === 'number' && opts.cols > 0 ? Math.floor(opts.cols) : 80;
    const rows = typeof opts.rows === 'number' && opts.rows > 0 ? Math.floor(opts.rows) : 24;

    const id = nextId++;
    const pid = __pty_spawn(id, file, JSON.stringify(argv), cwd, envJson, cols, rows);

    const listeners = new Set();
    const early = [];
    let closed = false;
    let exitedDone = false;

    const deliver = (bytes) => {
      if (listeners.size === 0) {
        early.push(bytes);
        return;
      }
      for (const fn of [...listeners]) {
        try {
          fn(bytes);
        } catch {
          // Listener errors must not kill the PTY pump.
        }
      }
    };

    const readDone = (async () => {
      for (;;) {
        const chunk = await __pty_read(id);
        if (chunk === 'eof') return;
        deliver(new Uint8Array(chunk));
      }
    })();

    const exited = __pty_wait(id).then(async (raw) => {
      await readDone;
      exitedDone = true;
      __pty_free(id);
      return JSON.parse(raw);
    }, (error) => {
      exitedDone = true;
      __pty_free(id);
      throw error;
    });

    return {
      pid,
      exited,
      write(data) {
        if (closed || exitedDone) return;
        const payload = typeof data === 'string'
          ? new TextEncoder().encode(data)
          : data instanceof Uint8Array
            ? data
            : new Uint8Array(data);
        if (payload.byteLength === 0) return;
        __pty_write(id, payload);
      },
      resize(nextCols, nextRows) {
        if (closed || exitedDone) return;
        __pty_resize(id, Number(nextCols) || 80, Number(nextRows) || 24);
      },
      kill(signal) {
        if (exitedDone) return;
        __pty_kill(id, signal === undefined ? null : signal);
      },
      close() {
        if (closed || exitedDone) return;
        closed = true;
        __pty_close(id);
      },
      onData(listener) {
        if (typeof listener !== 'function') {
          throw new TypeError('pty.onData: listener must be a function');
        }
        listeners.add(listener);
        if (early.length > 0 && listeners.size === 1) {
          for (const chunk of early.splice(0)) deliver(chunk);
        }
        return () => {
          listeners.delete(listener);
        };
      },
    };
  }

  Object.defineProperty(global, '__pty_module', {
    value: { spawn, default: { spawn } },
    configurable: true,
  });
})(globalThis);
