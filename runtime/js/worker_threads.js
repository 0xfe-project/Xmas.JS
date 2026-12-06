// node:worker_threads: Node's Worker, parentPort and workerData, and MessageChannel/MessagePort.
//
// A Worker here is the same thing as the web's (js/worker.js, src/modules/worker.rs): a module run
// in a realm of its own on a thread of its own, messages crossing as structured clones through
// mailboxes. This file is Node's shape over it: an EventEmitter with 'online', 'message', 'error'
// and 'exit', workerData handed to the worker, and parentPort on the worker's side.
//
// MessageChannel and MessagePort are not threads: two ports wired to each other deliver in order,
// on the same thread, through a microtask per message.

(function (global) {
  'use strict';

  class MessagePort {
    constructor() {
      this._peer = null;
      this._listeners = [];
      this._closed = false;
      // Messages posted to this port and not yet delivered. A delivery microtask and
      // receiveMessageOnPort both take from the front, so a message is seen exactly once.
      this._queue = [];
      this.onmessage = null;
    }

    /** Wires two ports to each other. Each end is useless until it is wired. */
    static pair() {
      const a = new MessagePort();
      const b = new MessagePort();
      a._peer = b;
      b._peer = a;
      return [a, b];
    }

    postMessage(value, transferList) {
      if (this._closed) return;
      const peer = this._peer;
      if (peer === null || peer._closed) return;
      if (Array.isArray(transferList) && transferList.length > 0) {
        const error = new Error('node:worker_threads: transferring owned objects is not supported');
        error.code = 'ENOTSUP';
        throw error;
      }
      // One microtask per message: the sender finishes its turn first, which is the order a
      // receiver can rely on. The message waits in the peer's queue until then, where
      // receiveMessageOnPort can take it synchronously; a microtask that finds the queue
      // already drained has nothing to deliver.
      peer._queue.push(value);
      queueMicrotask(() => {
        if (peer._closed || peer._queue.length === 0) return;
        const event = { data: peer._queue.shift(), target: peer };
        if (typeof peer.onmessage === 'function') peer.onmessage(event);
        for (const listener of peer._listeners.slice()) listener(event);
      });
    }

    addEventListener(type, listener) {
      if (type === 'message' && typeof listener === 'function') this._listeners.push(listener);
    }

    removeEventListener(type, listener) {
      if (type !== 'message') return;
      const index = this._listeners.indexOf(listener);
      if (index !== -1) this._listeners.splice(index, 1);
    }

    on(type, listener) {
      if (type === 'message') this.addEventListener('message', listener);
      return this;
    }

    once(type, listener) {
      if (type !== 'message') return this;
      const self = this;
      function wrap(event) {
        self.removeEventListener('message', wrap);
        listener(event);
      }
      this.addEventListener('message', wrap);
      return this;
    }

    off(type, listener) {
      this.removeEventListener(type, listener);
      return this;
    }

    start() {
      return this;
    }

    ref() {
      return this;
    }

    unref() {
      return this;
    }

    close() {
      this._closed = true;
      this._listeners.length = 0;
      this._queue.length = 0;
      return this;
    }
  }

  class MessageChannel {
    constructor() {
      const [port1, port2] = MessagePort.pair();
      this.port1 = port1;
      this.port2 = port2;
    }
  }

  /**
   * receiveMessageOnPort(port): takes the oldest undelivered message off the port, as
   * `{ message }`, or undefined when none is waiting. A message taken here is never also
   * delivered as a 'message' event.
   */
  function receiveMessageOnPort(port) {
    if (!(port instanceof MessagePort)) {
      const error = new TypeError('The "port" argument must be a MessagePort instance');
      error.code = 'ERR_INVALID_ARG_TYPE';
      throw error;
    }
    if (port._closed || port._queue.length === 0) return undefined;
    return { message: port._queue.shift() };
  }

  const { EventEmitter } = global.__events_module;
  const codec = global.__worker_codec;
  const init = global.__worker_threads_init;
  delete global.__worker_threads_init;

  // What a worker can be started from: a path, or a file: or blob: URL. `eval: true` makes the
  // first argument the source itself.
  const hrefOf = (filename, options) => {
    if (options && options.eval) {
      const blob = new Blob([String(filename)], { type: 'text/javascript' });
      return URL.createObjectURL(blob);
    }
    if (filename instanceof URL) return filename.href;
    if (typeof filename !== 'string') {
      const error = new TypeError('The "filename" argument must be of type string or an instance of URL');
      error.code = 'ERR_INVALID_ARG_TYPE';
      throw error;
    }
    return filename;
  };

  class Worker extends EventEmitter {
    #id;
    #exited = false;
    #exitCode = undefined;
    #waiting = [];
    constructor(filename, options) {
      super();
      const settings = options || {};
      const href = hrefOf(filename, settings);
      const data = settings.workerData === undefined ? '' : codec.encode(settings.workerData);
      const name = settings.name === undefined ? '' : String(settings.name);
      this.#id = __worker_start(href, name, (kind, payload) => {
        if (kind === 'message') {
          let value;
          try {
            value = codec.decode(payload);
          } catch (error) {
            this.emit('messageerror', error);
            return;
          }
          this.emit('message', value);
        } else if (kind === 'error') {
          const error = new Error(String(payload));
          if (this.listenerCount('error') > 0) this.emit('error', error);
          else if (globalThis.console) console.error('Uncaught error in worker:', error.message);
        } else if (kind === 'exit') {
          this.#finish(typeof payload === 'number' ? payload : 0);
        }
      }, data, true);
      this.threadId = this.#id;
      this.resourceLimits = {};
      // Node says 'online' once the worker has started running; its thread is starting now.
      queueMicrotask(() => {
        if (!this.#exited) this.emit('online');
      });
    }
    #finish(code) {
      if (this.#exited) return;
      this.#exited = true;
      this.#exitCode = code;
      this.threadId = -1;
      for (const resolve of this.#waiting.splice(0)) resolve(code);
      this.emit('exit', code);
    }
    postMessage(value, transferList) {
      if (this.#exited) return;
      __worker_post(this.#id, codec.encode(value));
    }
    /** Ends the worker; the promise settles with its exit code once it has ended. */
    terminate() {
      if (this.#exited) return Promise.resolve(this.#exitCode);
      __worker_terminate(this.#id);
      // A terminated worker's thread says nothing more, so it is finished here. Node's code for it is 1.
      queueMicrotask(() => this.#finish(1));
      return new Promise((resolve) => this.#waiting.push(resolve));
    }
    ref() {
      if (!this.#exited) __worker_ref(this.#id, true);
      return this;
    }
    unref() {
      if (!this.#exited) __worker_ref(this.#id, false);
      return this;
    }
  }

  // The worker's side: messages from the parent arrive here (js/worker.js calls _deliver), and the
  // worker stays alive while 'message' is listened for and the port is not closed or unref'd, as
  // in Node.
  class ParentPort extends EventEmitter {
    #closed = false;
    #unref = false;
    #sync() {
      const keep = !this.#closed && !this.#unref && this.listenerCount('message') > 0;
      __worker_self_ref(keep);
    }
    _deliver(value) {
      if (this.#closed) return;
      this.emit('message', value);
    }
    addListener(name, listener) {
      super.addListener(name, listener);
      if (name === 'message') this.#sync();
      return this;
    }
    on(name, listener) { return this.addListener(name, listener); }
    prependListener(name, listener) {
      super.prependListener(name, listener);
      if (name === 'message') this.#sync();
      return this;
    }
    removeListener(name, listener) {
      super.removeListener(name, listener);
      if (name === 'message') this.#sync();
      return this;
    }
    off(name, listener) { return this.removeListener(name, listener); }
    removeAllListeners(name) {
      super.removeAllListeners(name);
      this.#sync();
      return this;
    }
    // EventTarget's spelling, which Node's ports also have.
    addEventListener(type, listener) {
      if (type === 'message' && typeof listener === 'function') {
        const wrap = (data) => listener({ data, target: this });
        wrap.listener = listener;
        this.addListener('message', wrap);
      }
    }
    removeEventListener(type, listener) {
      if (type === 'message') this.removeListener('message', listener);
    }
    set onmessage(listener) {
      if (this._onmessage) this.removeListener('message', this._onmessage);
      this._onmessage = typeof listener === 'function' ? (data) => listener({ data, target: this }) : null;
      if (this._onmessage) this.addListener('message', this._onmessage);
    }
    get onmessage() { return this._onmessage || null; }
    postMessage(value, transferList) {
      if (this.#closed) return;
      __worker_self_post(codec.encode(value));
    }
    start() { return this; }
    ref() { this.#unref = false; this.#sync(); return this; }
    unref() { this.#unref = true; this.#sync(); return this; }
    /** Stops receiving: the worker ends once nothing else keeps it running. */
    close() {
      if (this.#closed) return;
      this.#closed = true;
      __worker_self_ref(false);
      __worker_self_close();
      queueMicrotask(() => this.emit('close'));
    }
  }

  const inWorker = init !== null && init !== undefined;
  let parentPort = null;
  // null where none was given (and on the main thread), as in Node, so it is always importable.
  let workerData = null;
  if (inWorker && init.node) {
    parentPort = new ParentPort();
    Object.defineProperty(global, '__worker_parent_port', { value: parentPort, configurable: true });
  }
  if (inWorker && init.data !== '') workerData = codec.decode(init.data);

  const markAsUncloneable = (value) => {
    if (value && (typeof value === 'object' || typeof value === 'function')) {
      try {
        Object.defineProperty(value, Symbol.for('nodejs.worker_threads.uncloneable'), {
          value: true,
          enumerable: false,
          configurable: true,
        });
      } catch {
        // Non-extensible objects ignore the marker cleanly.
      }
    }
  };

  for (const [name, value] of [['MessageChannel', MessageChannel], ['MessagePort', MessagePort]]) {
    Object.defineProperty(global, name, {
      value,
      writable: true,
      enumerable: false,
      configurable: true,
    });
  }

  const api = {
    isMainThread: !inWorker,
    threadId: inWorker ? init.threadId : 0,
    workerData,
    parentPort,
    resourceLimits: Object.freeze({}),
    SHARE_ENV: Symbol.for('nodejs.worker_threads.SHARE_ENV'),
    Worker,
    MessageChannel,
    MessagePort,
    receiveMessageOnPort,
    markAsUncloneable,
  };
  api.default = api;
  global.__worker_threads_module = api;
})(globalThis);
