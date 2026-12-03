(function () {
  globalThis.__timer_invoke = (callback, args) => callback(...args);

  // Timeout and Immediate are Node's handle objects. The host keeps the timer under a numeric
  // handle; the object carries it, and converts to it (Symbol.toPrimitive), so `+timer` and
  // `clearTimeout(Number(timer))` work the way they do in Node.
  const known = new Map();
  const asHandle = (value) => {
    if (value === null || value === undefined) return 0;
    if (typeof value === 'object' && typeof value._handle === 'number') return value._handle;
    const number = Number(value);
    return Number.isFinite(number) ? number : 0;
  };
  const checkCallback = (callback) => {
    if (typeof callback !== 'function') {
      const error = new TypeError(`The "callback" argument must be of type function. Received ${callback === null ? 'null' : typeof callback}`);
      error.code = 'ERR_INVALID_ARG_TYPE';
      throw error;
    }
  };
  const toDelay = (delay) => {
    const number = Number(delay);
    // Node: a delay that is not a number, or outside [1, 2^31 - 1], becomes 1.
    return number >= 1 && number <= 2147483647 ? number : 1;
  };

  class Timeout {
    constructor(callback, delay, args, repeat) {
      this._onTimeout = callback;
      this._idleTimeout = delay;
      this._timerArgs = args;
      this._repeat = repeat ? delay : null;
      this._destroyed = false;
      this._refed = true;
      this._handle = 0;
      this._arm();
    }
    _arm() {
      const run = () => {
        if (this._repeat === null) {
          this._destroyed = true;
          known.delete(this._handle);
        }
        this._onTimeout(...this._timerArgs);
      };
      this._handle = __timer_set(run, this._idleTimeout, [], this._repeat !== null, this._handle);
      if (!this._refed) __timer_ref(this._handle, false);
    }
    ref() {
      this._refed = true;
      if (!this._destroyed) __timer_ref(this._handle, true);
      return this;
    }
    unref() {
      this._refed = false;
      if (!this._destroyed) __timer_ref(this._handle, false);
      return this;
    }
    hasRef() {
      return this._refed;
    }
    // Start the timer over from now, keeping its callback; a timeout that already fired is armed
    // again, one that was cleared stays cleared.
    refresh() {
      if (!this._cleared) {
        this._destroyed = false;
        this._arm();
      }
      return this;
    }
    close() {
      clear(this);
      return this;
    }
    [Symbol.toPrimitive]() {
      if (!this._destroyed) known.set(this._handle, this);
      return this._handle;
    }
  }

  class Immediate {
    constructor(callback, args) {
      this._onImmediate = callback;
      this._argv = args;
      this._destroyed = false;
      this._refed = true;
      this._handle = __timer_set(() => {
        this._destroyed = true;
        known.delete(this._handle);
        this._onImmediate(...this._argv);
      }, -1, [], false, 0);
    }
    ref() {
      this._refed = true;
      if (!this._destroyed) __timer_ref(this._handle, true);
      return this;
    }
    unref() {
      this._refed = false;
      if (!this._destroyed) __timer_ref(this._handle, false);
      return this;
    }
    hasRef() {
      return this._refed;
    }
    [Symbol.toPrimitive]() {
      if (!this._destroyed) known.set(this._handle, this);
      return this._handle;
    }
  }

  const clear = (value) => {
    const handle = asHandle(value);
    if (!handle) return;
    const timer = typeof value === 'object' ? value : known.get(handle);
    known.delete(handle);
    if (timer) {
      timer._destroyed = true;
      timer._cleared = true;
    }
    __timer_clear(handle);
  };

  globalThis.setTimeout = (callback, delay, ...args) => {
    checkCallback(callback);
    return new Timeout(callback, toDelay(delay), args, false);
  };
  globalThis.setInterval = (callback, delay, ...args) => {
    checkCallback(callback);
    return new Timeout(callback, toDelay(delay), args, true);
  };
  globalThis.setImmediate = (callback, ...args) => {
    checkCallback(callback);
    return new Immediate(callback, args);
  };
  globalThis.clearTimeout = (handle) => { clear(handle); };
  globalThis.clearInterval = (handle) => { clear(handle); };
  globalThis.clearImmediate = (handle) => { clear(handle); };
  globalThis.queueMicrotask = (callback) => Promise.resolve().then(callback);

  globalThis.__timers_module = {
    setTimeout: globalThis.setTimeout,
    setInterval: globalThis.setInterval,
    setImmediate: globalThis.setImmediate,
    clearTimeout: globalThis.clearTimeout,
    clearInterval: globalThis.clearInterval,
    clearImmediate: globalThis.clearImmediate,
    queueMicrotask: globalThis.queueMicrotask,
  };
  const abortError = () => Object.assign(new Error('The operation was aborted'), { name: 'AbortError', code: 'ABORT_ERR' });
  const delayed = (start, value, options) => new Promise((resolve, reject) => {
    const signal = options && options.signal;
    if (signal && signal.aborted) return reject(abortError());
    const onAbort = () => { globalThis.clearTimeout(handle); reject(abortError()); };
    const handle = start(() => { if (signal) signal.removeEventListener('abort', onAbort); resolve(value); });
    if (options && options.ref === false) handle.unref();
    if (signal) signal.addEventListener('abort', onAbort, { once: true });
  });
  const promisesSetTimeout = (delay = 0, value, options) => delayed((fn) => globalThis.setTimeout(fn, delay), value, options);
  const promisesSetImmediate = (value, options) => delayed((fn) => globalThis.setImmediate(fn), value, options);
  async function* promisesSetInterval(delay = 0, value, options) {
    const signal = options && options.signal;
    while (true) {
      if (signal && signal.aborted) throw abortError();
      await promisesSetTimeout(delay, undefined, options);
      yield value;
    }
  }
  globalThis.__timers_promises = {
    setTimeout: promisesSetTimeout,
    setImmediate: promisesSetImmediate,
    setInterval: promisesSetInterval,
    scheduler: {
      wait: (delay, options) => promisesSetTimeout(delay, undefined, options),
      yield: () => promisesSetImmediate(),
    },
  };
})();
