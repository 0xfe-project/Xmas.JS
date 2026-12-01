// node:worker_threads: the parts that work on one thread, and a refusal for the rest.
//
// A worker is a second JavaScript realm on a second thread. This runtime has one realm per
// runtime: the engine handle is an Rc over a single-threaded runtime, and it is entered from the
// thread that owns it. There is nowhere to put a second one, so Worker is refused instead of
// faked -- a Worker that ran the script inline would deadlock the moment it waited for a message.
//
// What is not a thread and does work here: MessageChannel and MessagePort. Two ports wired to each
// other deliver in order, on the same thread, through a microtask per message. That is what the
// ports mean; only the "different thread" half of a worker is missing.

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

  class Worker {
    constructor() {
      const error = new Error(
        'node:worker_threads: this runtime has one realm per runtime, so it cannot start a ' +
          'worker thread. Run the work inline, or wait for a second realm to exist.',
      );
      error.code = 'ENOTSUP';
      throw error;
    }
  }

  const api = {
    isMainThread: true,
    threadId: 0,
    workerData: undefined,
    parentPort: null,
    resourceLimits: Object.freeze({}),
    SHARE_ENV: Symbol.for('nodejs.worker_threads.SHARE_ENV'),
    Worker,
    MessageChannel,
    MessagePort,
    receiveMessageOnPort,
  };
  api.default = api;
  global.__worker_threads_module = api;
})(globalThis);
