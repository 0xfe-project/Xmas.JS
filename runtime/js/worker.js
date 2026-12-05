(function (global) {
  'use strict';
  // Worker, the web's, and what a worker's own global scope has: self, postMessage, onmessage,
  // close. A worker is a second realm on a thread of its own (src/modules/worker.rs); a message
  // crosses between the two as text, written by `encode` and read back by `decode` below, which keep
  // what structuredClone keeps (cycles, shared references, Map, Set, Date, RegExp, Error, BigInt,
  // ArrayBuffer and typed arrays) and refuse what it refuses.

  const fail = (what) => {
    const message = what + ' could not be cloned.';
    const error = typeof DOMException === 'function' ? new DOMException(message, 'DataCloneError') : new Error(message);
    if (error.name !== 'DataCloneError') error.name = 'DataCloneError';
    return error;
  };
  const ERRORS = { Error, EvalError, RangeError, ReferenceError, SyntaxError, TypeError, URIError };
  const VIEWS = {
    Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array,
    Float32Array, Float64Array, BigInt64Array, BigUint64Array, DataView,
  };

  // A value is a small array: ['u'] undefined, ['l'] null, ['b', x], ['s', x], ['n', x] (a finite
  // number that is not -0), ['N', 'NaN' | 'Infinity' | '-Infinity' | '-0'], ['z', digits], or
  // ['r', i]: the i-th object of the message, so a shared reference stays shared.
  function encode(root) {
    const objects = [];
    const seen = new Map();
    const value = (item) => {
      const type = typeof item;
      if (item === undefined) return ['u'];
      if (item === null) return ['l'];
      if (type === 'boolean') return ['b', item];
      if (type === 'string') return ['s', item];
      if (type === 'number') {
        if (Number.isNaN(item)) return ['N', 'NaN'];
        if (item === Infinity) return ['N', 'Infinity'];
        if (item === -Infinity) return ['N', '-Infinity'];
        if (item === 0 && 1 / item < 0) return ['N', '-0'];
        return ['n', item];
      }
      if (type === 'bigint') return ['z', item.toString()];
      if (type === 'function') throw fail(String(item).slice(0, 40));
      if (type === 'symbol') throw fail('Symbol()');
      if (seen.has(item)) return ['r', seen.get(item)];
      const index = objects.length;
      seen.set(item, index);
      objects.push(null);
      objects[index] = object(item);
      return ['r', index];
    };
    const entries = (item) => Object.keys(item).map((key) => [key, value(item[key])]);
    const object = (item) => {
      const tag = Object.prototype.toString.call(item);
      switch (tag) {
        case '[object Boolean]':
        case '[object Number]':
        case '[object String]':
        case '[object BigInt]':
          return ['P', value(item.valueOf())];
        case '[object Date]': return ['D', value(item.getTime())];
        case '[object RegExp]': return ['R', item.source, item.flags];
        case '[object ArrayBuffer]': return ['B', Buffer.from(item).toString('base64')];
        // Not shared across realms here: the worker gets a copy of what it held when posted.
        case '[object SharedArrayBuffer]':
          return ['H', Buffer.from(new Uint8Array(item)).toString('base64')];
        case '[object Map]': return ['M', Array.from(item, ([k, v]) => [value(k), value(v)])];
        case '[object Set]': return ['S', Array.from(item, (v) => value(v))];
        case '[object Array]': return ['A', item.length, entries(item)];
        default:
      }
      if (ArrayBuffer.isView(item)) {
        const name = item instanceof DataView ? 'DataView' : tag.slice(8, -1);
        if (!(name in VIEWS)) throw fail(name);
        const length = item instanceof DataView ? item.byteLength : item.length;
        return ['V', name, value(item.buffer), item.byteOffset, length];
      }
      if (item instanceof Error) {
        return ['E', String(item.name), String(item.message),
          item.stack === undefined ? ['u'] : value(String(item.stack)),
          item.cause === undefined ? ['u'] : value(item.cause)];
      }
      if (tag === '[object Promise]' || tag === '[object WeakMap]' || tag === '[object WeakSet]' ||
          tag === '[object WeakRef]') {
        throw fail(tag.slice(8, -1));
      }
      return ['O', entries(item)];
    };
    const top = value(root);
    return JSON.stringify([top, objects]);
  }

  function decode(text) {
    const [top, objects] = JSON.parse(text);
    const made = new Array(objects.length);
    const value = (item) => {
      switch (item[0]) {
        case 'u': return undefined;
        case 'l': return null;
        case 'b': case 's': case 'n': return item[1];
        case 'N': return item[1] === '-0' ? -0 : Number(item[1]);
        case 'z': return BigInt(item[1]);
        case 'r': return object(item[1]);
        default: throw new TypeError('worker message: unknown value ' + item[0]);
      }
    };
    const object = (index) => {
      if (made[index] !== undefined) return made[index];
      const item = objects[index];
      let out;
      switch (item[0]) {
        case 'P': return (made[index] = Object(value(item[1])));
        case 'D': return (made[index] = new Date(value(item[1])));
        case 'R': return (made[index] = new RegExp(item[1], item[2]));
        case 'B': {
          const bytes = Buffer.from(item[1], 'base64');
          out = new ArrayBuffer(bytes.length);
          new Uint8Array(out).set(bytes);
          return (made[index] = out);
        }
        case 'H': {
          const bytes = Buffer.from(item[1], 'base64');
          out = typeof SharedArrayBuffer === 'function' ? new SharedArrayBuffer(bytes.length) : new ArrayBuffer(bytes.length);
          new Uint8Array(out).set(bytes);
          return (made[index] = out);
        }
        case 'M':
          made[index] = out = new Map();
          for (const [k, v] of item[1]) out.set(value(k), value(v));
          return out;
        case 'S':
          made[index] = out = new Set();
          for (const v of item[1]) out.add(value(v));
          return out;
        case 'A':
          made[index] = out = new Array(item[1]);
          for (const [key, v] of item[2]) out[key] = value(v);
          return out;
        case 'O':
          made[index] = out = {};
          for (const [key, v] of item[1]) out[key] = value(v);
          return out;
        case 'V': {
          const buffer = value(item[2]);
          return (made[index] = new VIEWS[item[1]](buffer, item[3], item[4]));
        }
        case 'E': {
          const Ctor = ERRORS[item[1]] || Error;
          made[index] = out = Object.create(Ctor.prototype);
          Object.defineProperty(out, 'message', { value: item[2], writable: true, configurable: true });
          const stack = value(item[3]);
          if (stack !== undefined) Object.defineProperty(out, 'stack', { value: stack, writable: true, configurable: true });
          const cause = value(item[4]);
          if (cause !== undefined) Object.defineProperty(out, 'cause', { value: cause, writable: true, configurable: true });
          return out;
        }
        default: throw new TypeError('worker message: unknown object ' + item[0]);
      }
    };
    return value(top);
  }

  class MessageEvent extends Event {
    constructor(type, options) {
      super(type, options);
      const settings = options || {};
      this.data = settings.data;
      this.origin = settings.origin === undefined ? '' : String(settings.origin);
      this.lastEventId = '';
      this.source = null;
      this.ports = [];
    }
  }

  class ErrorEvent extends Event {
    constructor(type, options) {
      super(type, options);
      const settings = options || {};
      this.message = settings.message === undefined ? '' : String(settings.message);
      this.filename = settings.filename === undefined ? '' : String(settings.filename);
      this.lineno = settings.lineno || 0;
      this.colno = settings.colno || 0;
      this.error = settings.error;
    }
  }

  // Calls the `on<type>` handler, then the listeners, as an EventTarget does for its own events.
  const fire = (target, handler, event) => {
    if (typeof handler === 'function') {
      try {
        handler.call(target, event);
      } catch (error) {
        if (globalThis.console) console.error(error);
      }
    }
    target.dispatchEvent(event);
  };

  const errorOf = (message) => {
    const error = new Error(message);
    return new ErrorEvent('error', { message, error });
  };

  class Worker extends EventTarget {
    #id;
    constructor(url, options) {
      super();
      if (url === undefined) throw new TypeError("Failed to construct 'Worker': 1 argument required");
      const href = url instanceof URL ? url.href : String(url);
      const name = options && options.name !== undefined ? String(options.name) : '';
      this.onmessage = null;
      this.onmessageerror = null;
      this.onerror = null;
      this.#id = __worker_start(href, name, (kind, payload) => {
        if (kind === 'message') {
          let data;
          try {
            data = decode(payload);
          } catch (error) {
            fire(this, this.onmessageerror, new MessageEvent('messageerror', { data: undefined }));
            return;
          }
          fire(this, this.onmessage, new MessageEvent('message', { data }));
        } else if (kind === 'error') {
          fire(this, this.onerror, errorOf(payload));
        } else if (kind === 'exit') {
          this.dispatchEvent(new Event('close'));
        }
      }, '', false);
    }
    postMessage(message, transfer) {
      __worker_post(this.#id, encode(message));
    }
    terminate() {
      __worker_terminate(this.#id);
    }
    /** Bun's and Node's: whether this worker keeps the process alive (it does until unref). */
    ref() {
      __worker_ref(this.#id, true);
      return this;
    }
    unref() {
      __worker_ref(this.#id, false);
      return this;
    }
  }

  // URL.createObjectURL: a blob's bytes, registered for the process, so a Worker started from the
  // URL on any thread finds them. revokeObjectURL lets them go.
  if (typeof URL === 'function') {
    URL.createObjectURL = function createObjectURL(blob) {
      if (!(blob instanceof Blob)) throw new TypeError('URL.createObjectURL needs a Blob');
      return __blob_register(new Uint8Array(blob._joined()), blob.type);
    };
    URL.revokeObjectURL = function revokeObjectURL(url) {
      __blob_revoke(String(url));
    };
  }

  // node:worker_threads (js/worker_threads.js) sends and reads its messages the same way.
  global.__worker_codec = { encode, decode };

  global.MessageEvent = MessageEvent;
  global.ErrorEvent = ErrorEvent;
  global.Worker = Worker;

  // Called by the worker's thread, before its module runs: the global scope of a worker.
  global.__worker_scope = function workerScope(name) {
    const target = new EventTarget();
    global.self = global;
    global.name = name;
    global.onmessage = null;
    global.onmessageerror = null;
    global.onerror = null;
    global.addEventListener = target.addEventListener.bind(target);
    global.removeEventListener = target.removeEventListener.bind(target);
    global.dispatchEvent = target.dispatchEvent.bind(target);
    global.postMessage = function postMessage(message, transfer) {
      __worker_self_post(encode(message));
    };
    global.close = function close() {
      __worker_self_close();
    };
    __worker_self_listen((payload) => {
      let data;
      try {
        data = decode(payload);
      } catch (error) {
        fire(target, global.onmessageerror, new MessageEvent('messageerror', { data: undefined }));
        return;
      }
      const event = new MessageEvent('message', { data });
      // Uncaught in the worker: the parent's Worker gets an error event, as on the web.
      const uncaught = (error) => {
        const text = error && error.stack ? String(error.stack) : String(error);
        if (globalThis.console) console.error(error);
        __worker_self_error(error && error.message !== undefined ? String(error.message) : text);
      };
      if (typeof global.onmessage === 'function') {
        try {
          global.onmessage(event);
        } catch (error) {
          uncaught(error);
        }
      }
      target.dispatchEvent(event);
      // A node:worker_threads worker hears it on parentPort.
      const port = global.__worker_parent_port;
      if (port) {
        try {
          port._deliver(data);
        } catch (error) {
          uncaught(error);
        }
      }
    });
    delete global.__worker_scope;
  };
})(globalThis);
