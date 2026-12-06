(function () {
  // process is an EventEmitter in Node, and so are its stdio streams. Everything
  // that does not change is read once here; the rest stays a host call.
  const meta = JSON.parse(__process_meta());
  const EE = globalThis.EventEmitter;

  const process = new EE();
  const ticks = [];
  let scheduled = false;

  const report = (error) => {
    if (process.listenerCount('uncaughtException') > 0) {
      process.emit('uncaughtException', error);
      return;
    }
    __process_write('stderr', String(error && error.stack ? error.stack : error) + '\n');
  };

  const drainTicks = () => {
    scheduled = false;
    // A tick that schedules another tick belongs to the next drain, so the
    // length is taken once instead of re-read.
    const pending = ticks.splice(0, ticks.length);
    for (let i = 0; i < pending.length; i += 1) {
      try {
        pending[i][0].apply(undefined, pending[i][1]);
      } catch (error) {
        report(error);
      }
    }
  };

  const nextTick = (callback, ...args) => {
    if (typeof callback !== 'function') throw new TypeError('process.nextTick needs a function');
    ticks.push([callback, args]);
    if (!scheduled) {
      scheduled = true;
      Promise.resolve().then(drainTicks);
    }
  };

  const hrtime = (previous) => {
    const now = __process_now_ns();
    const seconds = Math.floor(now / 1e9);
    const nanos = Math.floor(now - seconds * 1e9);
    if (previous === undefined) return [seconds, nanos];
    let differenceSeconds = seconds - previous[0];
    let differenceNanos = nanos - previous[1];
    if (differenceNanos < 0) {
      differenceNanos += 1e9;
      differenceSeconds -= 1;
    }
    return [differenceSeconds, differenceNanos];
  };
  hrtime.bigint = () => BigInt(Math.floor(__process_now_ns()));

  // process.env writes have to reach the native side, or a spawned child would
  // not see them. Reads stay plain property reads when Proxy is around.
  const snapshot = meta.env;
  let env = snapshot;
  if (typeof Proxy === 'function') {
    const winEnv = meta.platform === 'win32';
    const findKey = (target, key) => {
      if (typeof key !== 'string') return undefined;
      if (Object.prototype.hasOwnProperty.call(target, key)) return key;
      if (!winEnv) return undefined;
      const needle = key.toLowerCase();
      for (const existing of Object.keys(target)) {
        if (existing.toLowerCase() === needle) return existing;
      }
      return undefined;
    };
    env = new Proxy(snapshot, {
      get(target, key, receiver) {
        if (typeof key === 'string') {
          const found = findKey(target, key);
          return found !== undefined ? target[found] : undefined;
        }
        return Reflect.get(target, key, receiver);
      },
      has(target, key) {
        if (typeof key === 'string') return findKey(target, key) !== undefined;
        return Reflect.has(target, key);
      },
      getOwnPropertyDescriptor(target, key) {
        if (typeof key === 'string') {
          const found = findKey(target, key);
          return found !== undefined ? Object.getOwnPropertyDescriptor(target, found) : undefined;
        }
        return Object.getOwnPropertyDescriptor(target, key);
      },
      set(target, key, value) {
        const name = String(key);
        const existing = findKey(target, name);
        const actual = existing !== undefined ? existing : name;
        const text = String(value);
        target[actual] = text;
        __process_set_env(actual, text);
        return true;
      },
      deleteProperty(target, key) {
        const name = String(key);
        const existing = findKey(target, name);
        const actual = existing !== undefined ? existing : name;
        delete target[actual];
        __process_del_env(actual);
        return true;
      },
    });
  }

  const stdio = (fd, name) => {
    const stream = new EE();
    stream.fd = fd;
    stream.isTTY = __process_isatty(fd);
    stream.columns = 80;
    stream.rows = 24;
    stream.write = (chunk, encoding, callback) => {
      let enc = encoding;
      let done = callback;
      if (typeof enc === 'function') {
        done = enc;
        enc = undefined;
      }
      let payload;
      if (typeof chunk === 'string') {
        if (enc && enc !== 'utf8' && enc !== 'utf-8' && globalThis.Buffer) {
          payload = globalThis.Buffer.from(chunk, enc);
        } else {
          payload = chunk;
        }
      } else if (chunk instanceof ArrayBuffer || ArrayBuffer.isView(chunk)) {
        payload = chunk;
      } else {
        payload = String(chunk);
      }
      __process_write(name, payload);
      if (typeof done === 'function') done(null);
      return true;
    };
    stream.end = (chunk, encoding, callback) => {
      let data = chunk;
      let enc = encoding;
      let done = callback;
      if (typeof data === 'function') {
        done = data;
        data = undefined;
        enc = undefined;
      } else if (typeof enc === 'function') {
        done = enc;
        enc = undefined;
      }
      if (data !== undefined && data !== null) stream.write(data, enc);
      if (typeof done === 'function') done();
    };
    return stream;
  };

  let exited = false;
  const finishStatus = (code) => {
    const raw = code === undefined ? process.exitCode : code;
    return raw === undefined || raw === null ? 0 : Number(raw) | 0;
  };
  const exit = (code) => {
    const status = finishStatus(code);
    process.exitCode = status;
    if (!exited) {
      exited = true;
      process.emit('exit', status);
    }
    // Returns only when the host captures output, where exiting would take the
    // harness down with it; in that case it throws instead.
    __process_exit(status);
  };
  Object.defineProperty(globalThis, '__process_finish', {
    value: () => {
      const status = finishStatus(undefined);
      if (!exited) {
        exited = true;
        process.emit('exit', status);
      }
      return finishStatus(undefined);
    },
  });
  Object.defineProperty(globalThis, '__process_unhandled_rejection', {
    value: (reason, promise) => {
      if (process.listenerCount('unhandledRejection') > 0) {
        process.emit('unhandledRejection', reason, promise);
        return true;
      }
      return false;
    },
    configurable: true,
  });

  process.argv = meta.argv;
  process.argv0 = meta.argv.length > 0 ? meta.argv[0] : '';
  process.execPath = meta.execPath;
  if (process.execArgv === undefined) process.execArgv = [];
  if (process.title === undefined) process.title = 'xmas';
  if (process.release === undefined) process.release = { name: 'xmas' };
  if (process.emitWarning === undefined) process.emitWarning = (warning) => { if (globalThis.console) console.error('Warning:', warning && warning.message ? warning.message : warning); };
  if (process.umask === undefined) process.umask = () => 0o22;
  process.env = env;
  process.platform = meta.platform;
  process.arch = meta.arch;
  process.pid = meta.pid;
  process.ppid = meta.ppid;
  process.version = meta.version;
  process.versions = meta.versions;
  process.title = 'xmas';
  process.cwd = () => __process_cwd();
  process.chdir = (path) => {
    __process_chdir(String(path));
  };
  process.nextTick = nextTick;
  process.hrtime = hrtime;
  process.uptime = () => __process_uptime();
  process.cpuUsage = (previousValue) => {
    const current = JSON.parse(__process_cpu_usage());
    if (previousValue === undefined) return current;
    if (
      previousValue === null ||
      typeof previousValue !== 'object' ||
      typeof previousValue.user !== 'number' ||
      typeof previousValue.system !== 'number' ||
      !Number.isFinite(previousValue.user) ||
      !Number.isFinite(previousValue.system) ||
      previousValue.user < 0 ||
      previousValue.system < 0
    ) {
      throw new TypeError('The "previousValue" argument must be a CpuUsage object');
    }
    return {
      user: Math.max(0, current.user - previousValue.user),
      system: Math.max(0, current.system - previousValue.system),
    };
  };
  process.memoryUsage = () => JSON.parse(__process_memory());
  process.memoryUsage.rss = () => JSON.parse(__process_memory()).rss;
  const base = EE.prototype;
  const stdin = new EE();
  stdin.fd = 0;
  stdin.isTTY = __process_isatty(0);
  stdin.readable = true;
  stdin.readableEnded = false;
  stdin.readableFlowing = null;
  stdin.destroyed = false;

  let stdinEncoding = null;
  let stdinDecoder = null;
  const stdinBuffered = [];
  const stdinIterWaiters = [];
  const stdinPipes = [];
  let stdinPumping = false;
  let stdinPaused = false;
  let stdinEnded = false;
  let stdinUnrefed = false;

  const isUtf8 = (enc) => {
    const lower = String(enc).toLowerCase();
    return lower === 'utf8' || lower === 'utf-8';
  };
  const decodeStdinChunk = (buf) => {
    if (stdinEncoding === null) return buf;
    if (stdinDecoder !== null) return stdinDecoder.decode(buf, { stream: true });
    return buf.toString(stdinEncoding);
  };
  const flushStdinDecoder = () => {
    if (stdinDecoder === null) return '';
    return stdinDecoder.decode();
  };
  const hasStdinDemand = () =>
    base.listenerCount.call(stdin, 'data') > 0 || stdinPipes.length > 0 || stdinIterWaiters.length > 0;

  const deliverStdin = (value) => {
    if (stdinIterWaiters.length > 0) {
      const waiter = stdinIterWaiters.shift();
      waiter.resolve({ value, done: false });
      return;
    }
    stdin.emit('data', value);
  };

  const flushStdinBuffered = () => {
    while (stdinBuffered.length > 0 && !stdinPaused && !stdin.destroyed && hasStdinDemand()) {
      const buf = stdinBuffered.shift();
      const value = decodeStdinChunk(buf);
      if (value !== '') deliverStdin(value);
    }
  };

  const pumpStdin = () => {
    if (stdinPumping || stdinEnded || stdin.destroyed || stdinPaused || stdinUnrefed) return;
    if (!hasStdinDemand()) return;
    flushStdinBuffered();
    if (stdinPaused || stdin.destroyed || !hasStdinDemand()) return;
    stdinPumping = true;
    __process_stdin_read().then(
      (result) => {
        stdinPumping = false;
        if (result === 'paused') return;
        if (result === 'eof') {
          stdinEnded = true;
          const tail = flushStdinDecoder();
          if (tail !== '') deliverStdin(tail);
          stdin.readable = false;
          stdin.readableEnded = true;
          while (stdinIterWaiters.length > 0) {
            stdinIterWaiters.shift().resolve({ value: undefined, done: true });
          }
          stdin.emit('end');
          stdin.emit('close');
          return;
        }
        const buf = globalThis.Buffer ? globalThis.Buffer.from(new Uint8Array(result)) : new Uint8Array(result);
        if (stdinPaused || stdin.destroyed || !hasStdinDemand()) {
          stdinBuffered.push(buf);
          return;
        }
        const value = decodeStdinChunk(buf);
        if (value !== '') deliverStdin(value);
        pumpStdin();
      },
      (error) => {
        stdinPumping = false;
        while (stdinIterWaiters.length > 0) {
          stdinIterWaiters.shift().reject(error);
        }
        stdin.emit('error', error);
      },
    );
  };

  stdin.setEncoding = (encoding) => {
    if (encoding === undefined || encoding === null) {
      stdinEncoding = null;
      stdinDecoder = null;
    } else {
      stdinEncoding = String(encoding);
      stdinDecoder = isUtf8(stdinEncoding) && typeof TextDecoder === 'function'
        ? new TextDecoder('utf-8', { fatal: false })
        : null;
    }
    return stdin;
  };
  stdin.read = () => {
    if (stdinBuffered.length === 0) return null;
    const buf = stdinBuffered.shift();
    return decodeStdinChunk(buf);
  };
  stdin.pause = () => {
    stdinPaused = true;
    stdin.readableFlowing = false;
    __process_stdin_stop();
    return stdin;
  };
  stdin.resume = () => {
    stdinPaused = false;
    stdinUnrefed = false;
    stdin.readableFlowing = true;
    pumpStdin();
    return stdin;
  };
  stdin.setRawMode = () => stdin;
  stdin.ref = () => {
    stdinUnrefed = false;
    if (stdin.readableFlowing === true && !stdinPaused) pumpStdin();
    return stdin;
  };
  stdin.unref = () => {
    stdinUnrefed = true;
    __process_stdin_stop();
    return stdin;
  };
  stdin.destroy = (error) => {
    if (stdin.destroyed) return stdin;
    stdin.destroyed = true;
    stdin.readable = false;
    stdin.readableFlowing = false;
    __process_stdin_stop();
    while (stdinIterWaiters.length > 0) {
      const waiter = stdinIterWaiters.shift();
      if (error) waiter.reject(error);
      else waiter.resolve({ value: undefined, done: true });
    }
    if (error) stdin.emit('error', error);
    stdin.emit('close');
    return stdin;
  };
  stdin.pipe = (destination, options) => {
    const settings = options || {};
    const onData = (chunk) => {
      if (destination.write(chunk) === false) stdin.pause();
    };
    const onDrain = () => stdin.resume();
    const onEnd = () => {
      if (settings.end !== false && typeof destination.end === 'function') destination.end();
    };
    const onError = (error) => {
      cleanup();
      if (typeof destination.destroy === 'function') destination.destroy(error);
      else if (typeof destination.emit === 'function') destination.emit('error', error);
    };
    const cleanup = () => {
      const at = stdinPipes.findIndex((entry) => entry.destination === destination);
      if (at >= 0) stdinPipes.splice(at, 1);
      stdin.removeListener('data', onData);
      stdin.removeListener('end', onEnd);
      stdin.removeListener('error', onError);
      if (typeof destination.removeListener === 'function') destination.removeListener('drain', onDrain);
    };
    stdinPipes.push({ destination, cleanup });
    stdin.on('data', onData);
    stdin.once('end', onEnd);
    stdin.once('error', onError);
    if (typeof destination.on === 'function') destination.on('drain', onDrain);
    return destination;
  };
  stdin.unpipe = (destination) => {
    if (destination === undefined) {
      for (const entry of stdinPipes.splice(0)) entry.cleanup();
    } else {
      for (let i = stdinPipes.length - 1; i >= 0; i -= 1) {
        if (stdinPipes[i].destination === destination) stdinPipes[i].cleanup();
      }
    }
    return stdin;
  };
  stdin.addListener = function (name, listener) {
    base.addListener.call(this, name, listener);
    if (name === 'data') {
      stdinPaused = false;
      stdin.readableFlowing = true;
      pumpStdin();
    }
    return this;
  };
  stdin.prependListener = function (name, listener) {
    base.prependListener.call(this, name, listener);
    if (name === 'data') {
      stdinPaused = false;
      stdin.readableFlowing = true;
      pumpStdin();
    }
    return this;
  };
  stdin.removeListener = function (name, listener) {
    base.removeListener.call(this, name, listener);
    if (name === 'data' && !hasStdinDemand()) {
      stdinPaused = true;
      stdin.readableFlowing = false;
      __process_stdin_stop();
    }
    return this;
  };
  stdin.removeAllListeners = function (name) {
    base.removeAllListeners.call(this, name);
    if ((name === undefined || name === 'data') && !hasStdinDemand()) {
      stdinPaused = true;
      stdin.readableFlowing = false;
      __process_stdin_stop();
    }
    return this;
  };
  stdin[Symbol.asyncIterator] = () => ({
    next() {
      if (stdinBuffered.length > 0) {
        const value = decodeStdinChunk(stdinBuffered.shift());
        if (value !== '') return Promise.resolve({ value, done: false });
        return this.next();
      }
      if (stdinEnded || stdin.destroyed) {
        const tail = flushStdinDecoder();
        if (tail !== '') return Promise.resolve({ value: tail, done: false });
        return Promise.resolve({ value: undefined, done: true });
      }
      return new Promise((resolve, reject) => {
        stdinIterWaiters.push({ resolve, reject });
        stdinPaused = false;
        stdinUnrefed = false;
        stdin.readableFlowing = true;
        pumpStdin();
      });
    },
    return() {
      if (!hasStdinDemand()) {
        stdinPaused = true;
        stdin.readableFlowing = false;
        __process_stdin_stop();
      }
      return Promise.resolve({ value: undefined, done: true });
    },
    [Symbol.asyncIterator]() { return this; },
  });

  process.stdin = stdin;
  process.stdout = stdio(1, 'stdout');
  process.stderr = stdio(2, 'stderr');
  process.exit = exit;
  process.abort = () => {
    throw new Error('process.abort is not supported');
  };
  process.emitWarning = (warning) => {
    const text = warning && warning.message ? warning.message : String(warning);
    process.emit('warning', warning);
    __process_write('stderr', '(Warning) ' + text + '\n');
  };

  // Signals. A signal with a listener is caught and emitted here as (name, number); the first
  // listener for it installs the handler and the last one to go puts the default back, so SIGTERM
  // with nobody listening still ends the process. Listening does not keep the loop alive.
  const signals = JSON.parse(__process_signals());
  const watching = new Set();
  // process.kill(pid, signal): any process by pid, as Node does. Signal 0 sends nothing and only
  // asks whether the process is there: it throws ESRCH when it is not, EPERM when it is but belongs
  // to someone else.
  const errnos = { ESRCH: -3, EPERM: -1, EINVAL: -22, ENOSYS: -38, EIO: -5 };
  process.kill = (pid, signal) => {
    if (typeof pid !== 'number' || pid !== (pid | 0)) {
      const error = new TypeError('The "pid" argument must be of type number. Received ' + (typeof pid === 'number' ? pid : typeof pid));
      error.code = 'ERR_INVALID_ARG_TYPE';
      throw error;
    }
    let number;
    if (signal === undefined) number = signals.SIGTERM;
    else if (typeof signal === 'number' && signal === (signal | 0)) number = signal;
    else if (typeof signal === 'string' && isSignal(signal)) number = signals[signal];
    else {
      const error = new TypeError('Unknown signal: ' + String(signal));
      error.code = 'ERR_UNKNOWN_SIGNAL';
      throw error;
    }
    const reason = __process_kill(pid, number);
    if (reason) {
      const error = new Error('kill ' + reason);
      error.errno = errnos[reason];
      error.code = reason;
      error.syscall = 'kill';
      throw error;
    }
    return true;
  };
  const isSignal = (name) => typeof name === 'string' && Object.prototype.hasOwnProperty.call(signals, name);
  const startWatching = (name) => {
    if (!isSignal(name) || watching.has(name)) return;
    const reason = __process_signal_watch(signals[name]);
    if (reason) {
      // What Node throws for SIGKILL and SIGSTOP, which no process can catch.
      const error = new Error('uv_signal_start ' + reason);
      if (reason === 'EINVAL') error.errno = -22;
      error.code = reason;
      error.syscall = 'uv_signal_start';
      throw error;
    }
    watching.add(name);
  };
  const stopIfIdle = (name) => {
    if (!watching.has(name) || base.listenerCount.call(process, name) > 0) return;
    watching.delete(name);
    __process_signal_unwatch(signals[name]);
  };
  // on and once both end up in addListener, and off in removeListener.
  process.addListener = function (name, listener) {
    startWatching(name);
    return base.addListener.call(this, name, listener);
  };
  process.prependListener = function (name, listener) {
    startWatching(name);
    return base.prependListener.call(this, name, listener);
  };
  process.removeListener = function (name, listener) {
    base.removeListener.call(this, name, listener);
    stopIfIdle(name);
    return this;
  };
  process.removeAllListeners = function (name) {
    base.removeAllListeners.call(this, name);
    for (const signal of [...watching]) stopIfIdle(signal);
    return this;
  };
  globalThis.__process_signal_emit = (name, number) => {
    try {
      process.emit(name, name, number);
    } catch (error) {
      report(error);
    }
  };

  globalThis.process = process;
  // Node and Bun both put `global` on the global object, and packages from before `globalThis`
  // reach for it. It is the same object; a package that writes `global.x` means this.
  globalThis.global = globalThis;
})();
