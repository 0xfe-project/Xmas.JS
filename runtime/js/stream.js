(function () {
  const EE = globalThis.EventEmitter;
  const defer = (fn) => setTimeout(fn, 0);

  // Normalize what the caller handed us. Byte streams keep strings as strings so
  // the native side can encode them straight into its buffer (no Buffer is built
  // only to be copied); anything with a non-UTF-8 encoding becomes bytes first.
  const asChunk = (owner, chunk, encoding) => {
    if (chunk === undefined || chunk === null) return chunk;
    if (owner.objectMode) return chunk;
    if (typeof chunk === 'string') {
      if (encoding && encoding !== 'utf8' && encoding !== 'utf-8') return Buffer.from(chunk, encoding);
      return chunk;
    }
    if (chunk instanceof ArrayBuffer || chunk instanceof Uint8Array) return chunk;
    return Buffer.from(String(chunk), encoding || 'utf8');
  };

  // Chunks come back as ArrayBuffers; Buffer.from over one is a view, not a copy.
  const wrap = (value) => (value instanceof ArrayBuffer ? Buffer.from(value) : value);
  const asBytes = (value) => (typeof value === 'string' ? Buffer.from(value) : wrap(value));

  // Byte length of one chunk, as the queue counts it: bytes for a byte stream,
  // one per value for an object stream.
  const sizeOf = (owner, chunk) => {
    if (chunk === undefined || chunk === null) return 0;
    if (owner.objectMode) return 1;
    if (typeof chunk === 'string') return chunk.length;
    return chunk.byteLength !== undefined ? chunk.byteLength : (chunk.length || 0);
  };

  // The native queue is authoritative, but every length query used to be a host
  // call, and the flowing path asks once per chunk. The counter is mirrored here
  // from the values the native calls return, so the hot path stays in JS.
  const lengthOf = (stream) => stream._buffered;

  class Stream extends EE {
    pipe(destination, options) {
      return destination;
    }
  }

  class Readable extends Stream {
    constructor(options) {
      super();
      const settings = options || {};
      this.objectMode = !!settings.objectMode || !!settings.readableObjectMode;
      this.highWaterMark = settings.highWaterMark || 16384;
      this._readFn = typeof settings.read === 'function' ? settings.read : null;
      this._stream = __stream_open(this.objectMode);
      this._buffered = 0;
      this._ended = false;
      this._endEmitted = false;
      this._destroyed = false;
      this.destroyed = false;
      this._destroyFn = typeof settings.destroy === 'function' ? settings.destroy : null;
      this._flowing = false;
      this._reading = false;
      this._pushed = false;
      this._resumeScheduled = false;
      this._flushing = false;
      this._error = null;
      this._waiters = [];
      this._encoding = null;
      this._utf8Tail = null;
      this.readable = true;
      this.readableEnded = false;
      this.readableFlowing = null;
      this.readableEncoding = null;
      this.readableDidRead = false;
    }

    setEncoding(encoding) {
      this._encoding = encoding ? String(encoding).toLowerCase() : null;
      this.readableEncoding = this._encoding;
      this._utf8Tail = null;
      return this;
    }

    _decodeChunk(chunk, flush) {
      if (chunk === null || chunk === undefined || !this._encoding || this.objectMode) return chunk;
      const enc = this._encoding;
      if (enc === 'utf8' || enc === 'utf-8') {
        let buf = typeof chunk === 'string' ? Buffer.from(chunk, 'utf8') : Buffer.from(chunk);
        if (this._utf8Tail && this._utf8Tail.length > 0) {
          buf = Buffer.concat([this._utf8Tail, buf]);
          this._utf8Tail = null;
        }
        if (!flush && buf.length > 0) {
          let cut = buf.length;
          const floor = Math.max(0, buf.length - 3);
          for (let i = buf.length - 1; i >= floor; i -= 1) {
            const byte = buf[i];
            if (byte < 0x80) break;
            if ((byte & 0xc0) === 0xc0) {
              const need = (byte & 0xe0) === 0xc0 ? 2 : (byte & 0xf0) === 0xe0 ? 3 : (byte & 0xf8) === 0xf0 ? 4 : 1;
              if (buf.length - i < need) cut = i;
              break;
            }
          }
          if (cut < buf.length) {
            this._utf8Tail = buf.subarray(cut).slice();
            buf = buf.subarray(0, cut);
          }
        }
        return buf.length === 0 ? '' : buf.toString('utf8');
      }
      if (typeof chunk === 'string') return chunk;
      return Buffer.from(chunk).toString(enc);
    }

    // Do not override on: EventEmitter's on forwards to this.addListener, so
    // overriding both makes them call each other forever.
    addListener(name, listener) {
      super.addListener(name, listener);
      if (name === 'data') this.resume();
      return this;
    }

    push(chunk) {
      if (this._destroyed) return false;
      this._pushed = true;
      if (chunk === null) {
        this._ended = true;
        __stream_end(this._stream);
        this._flush();
        return false;
      }
      const data = asChunk(this, chunk);
      // Flowing with an empty queue and nobody waiting: hand the chunk straight
      // to the data listeners instead of queueing it in the native buffer.
      if (this._flowing && this._waiters.length === 0 && lengthOf(this) === 0) {
        const out = this._encoding ? this._decodeChunk(asBytes(data), false) : asBytes(data);
        if (!this._encoding || out !== '') {
          this.readableDidRead = true;
          this.emit('data', out);
        }
        // An asynchronous source (a child's pipe) is only asked for more when something pulls.
        if (!this._reading) this._flush();
        return true;
      }
      const length = __stream_push(this._stream, data);
      if (length < 0) return false;
      this._buffered = length;
      if (this.listenerCount('readable')) this.emit('readable');
      this._flush();
      return length < this.highWaterMark;
    }

    unshift(chunk) {
      if (chunk === null || this._destroyed) return;
      const length = __stream_unshift(this._stream, asChunk(this, chunk));
      if (length >= 0) this._buffered = length;
      this._flush();
    }

    readableLength() {
      return this._destroyed ? 0 : this._buffered;
    }

    read(size) {
      if (this._destroyed) return null;
      const wanted = this.objectMode || size === undefined || size === null ? -1 : size;
      let chunk = this._buffered > 0 ? __stream_read(this._stream, wanted) : null;
      if (chunk === null) {
        this._pull();
        chunk = this._buffered > 0 ? __stream_read(this._stream, wanted) : null;
      }
      if (chunk === null) return null;
      const value = wrap(chunk);
      this._buffered -= sizeOf(this, value);
      this._maybeDrain();
      const out = this._encoding ? this._decodeChunk(value, false) : value;
      this.readableDidRead = true;
      this._flush();
      return out;
    }

    resume() {
      this._flowing = true;
      this.readableFlowing = true;
      if (!this._resumeScheduled) {
        this._resumeScheduled = true;
        Promise.resolve().then(() => {
          this._resumeScheduled = false;
          if (this._flowing && !this._destroyed) this._flush();
        });
      }
      return this;
    }

    pause() {
      this._flowing = false;
      this.readableFlowing = false;
      return this;
    }

    isPaused() {
      return !this._flowing;
    }

    pipe(destination, options) {
      const settings = options || {};
      const onData = (chunk) => {
        if (destination._destroyed || destination.writable === false) {
          cleanup();
          return;
        }
        if (destination.write(chunk) === false) this.pause();
      };
      const onDrain = () => this.resume();
      const onEnd = () => {
        cleanup();
        if (settings.end !== false && !destination._destroyed && !destination.writableEnded) {
          destination.end();
        }
      };
      const onError = (error) => {
        cleanup();
        if (destination.destroy) destination.destroy(error);
        else destination.emit('error', error);
      };
      const onDestClose = () => {
        cleanup();
        this.pause();
      };
      const cleanup = () => {
        this.removeListener('data', onData);
        this.removeListener('end', onEnd);
        this.removeListener('error', onError);
        if (destination.removeListener) {
          destination.removeListener('drain', onDrain);
          destination.removeListener('close', onDestClose);
        }
      };
      this.once('end', onEnd);
      this.once('error', onError);
      if (destination.on) destination.on('drain', onDrain);
      if (destination.once) destination.once('close', onDestClose);
      this.on('data', onData);
      return destination;
    }

    _destroy(error, callback) {
      if (this._destroyFn) {
        this._destroyFn(error, callback);
      } else {
        callback(error);
      }
    }

    destroy(error) {
      if (this._destroyed) return this;
      this._destroyed = true;
      this.destroyed = true;
      this.readable = false;
      if ('writable' in this) this.writable = false;
      this._ended = true;
      const finalError = error || null;
      let finalized = false;
      const finalize = (err) => {
        if (finalized) return;
        finalized = true;
        const effective = err || null;
        try {
          const waiters = this._waiters.splice(0);
          if (effective) {
            this._error = effective;
            for (const waiter of waiters) waiter.reject(effective);
            this.emit('error', effective);
          } else {
            for (const waiter of waiters) waiter.resolve(null);
          }
        } finally {
          this.emit('close');
          __stream_close(this._stream);
        }
      };
      let syncPhase = true;
      let syncSettled = false;
      let syncError = finalError;
      let thrownInDestroy = null;
      try {
        this._destroy(finalError, (cbError) => {
          if (syncPhase) {
            syncSettled = true;
            syncError = cbError !== undefined ? cbError : finalError;
          } else {
            finalize(cbError !== undefined ? cbError : finalError);
          }
        });
      } catch (caught) {
        thrownInDestroy = caught;
      }
      syncPhase = false;
      if (thrownInDestroy !== null) {
        finalize(thrownInDestroy);
      } else if (syncSettled) {
        finalize(syncError);
      }
      return this;
    }

    _maybeDrain() {
      if (
        this._needDrain &&
        !this._destroyed &&
        this._pending < this.highWaterMark &&
        this._buffered < this.highWaterMark
      ) {
        this._needDrain = false;
        this.emit('drain');
      }
    }

    _pull() {
      if (!this._readFn || this._reading || this._ended || this._destroyed) return;
      this._reading = true;
      try {
        this._readFn(this.highWaterMark);
      } catch (error) {
        this._reading = false;
        this.destroy(error);
        return;
      }
      this._reading = false;
    }

    _flush() {
      if (this._flushing || this._destroyed) return;
      this._flushing = true;
      for (;;) {
        let moved = false;
        if (this._destroyed || this._error) break;
        while (this._flowing && this._waiters.length === 0 && this._buffered > 0) {
          const raw = wrap(__stream_read(this._stream, -1));
          this._buffered -= sizeOf(this, raw);
          this._maybeDrain();
          moved = true;
          const out = this._encoding ? this._decodeChunk(raw, false) : raw;
          if (!this._encoding || out !== '') {
            this.readableDidRead = true;
            this.emit('data', out);
          }
          if (this._destroyed || this._error) break;
        }
        if (this._destroyed || this._error) break;
        while (this._waiters.length && (this._buffered > 0 || (this._ended && this._utf8Tail && this._utf8Tail.length > 0) || this._ended)) {
          const waiter = this._waiters.shift();
          moved = true;
          if (this._buffered > 0) {
            const raw = wrap(__stream_read(this._stream, -1));
            this._buffered -= sizeOf(this, raw);
            this._maybeDrain();
            this.readableDidRead = true;
            waiter.resolve(this._encoding ? this._decodeChunk(raw, false) : raw);
          } else if (this._utf8Tail && this._utf8Tail.length > 0) {
            const tail = this._utf8Tail.toString('utf8');
            this._utf8Tail = null;
            this.readableDidRead = true;
            waiter.resolve(tail);
          } else {
            waiter.resolve(null);
          }
        }
        if (this._destroyed || this._error) break;
        if (this._ended && this._buffered <= 0 && !this._endEmitted) {
          if (this._utf8Tail && this._utf8Tail.length > 0) {
            const tail = this._utf8Tail.toString('utf8');
            this._utf8Tail = null;
            if (this._flowing) {
              this.readableDidRead = true;
              this.emit('data', tail);
            }
          }
          this._endEmitted = true;
          this.readable = false;
          this.readableEnded = true;
          moved = true;
          this.emit('end');
          this.emit('close');
        }
        if ((this._flowing || this._waiters.length > 0) && !this._ended && this._buffered <= 0 && !this._reading) {
          this._pushed = false;
          this._pull();
          if (this._pushed || this._ended || this._buffered > 0) moved = true;
        }
        if (!moved) break;
      }
      this._flushing = false;
    }

    _nextChunk() {
      if (this._error) return Promise.reject(this._error);
      if (this._buffered > 0) {
        const raw = wrap(__stream_read(this._stream, -1));
        this._buffered -= sizeOf(this, raw);
        this._maybeDrain();
        this.readableDidRead = true;
        return Promise.resolve(this._encoding ? this._decodeChunk(raw, false) : raw);
      }
      if (this._ended && this._utf8Tail && this._utf8Tail.length > 0) {
        const tail = this._utf8Tail.toString('utf8');
        this._utf8Tail = null;
        this.readableDidRead = true;
        return Promise.resolve(tail);
      }
      if (this._ended || this._destroyed) return Promise.resolve(null);
      return new Promise((resolve, reject) => {
        this._waiters.push({ resolve, reject });
        this._flush();
      });
    }

    [Symbol.asyncIterator]() {
      const stream = this;
      let detached = false;
      const onError = () => {};
      const detach = () => {
        if (detached) return;
        detached = true;
        stream.removeListener('error', onError);
        stream.removeListener('close', detach);
        stream.removeListener('end', detach);
      };
      stream.on('error', onError);
      stream.once('close', detach);
      stream.once('end', detach);
      return {
        next() {
          return stream._nextChunk().then(
            (chunk) => {
              if (chunk === null) {
                detach();
                return { value: undefined, done: true };
              }
              return { value: chunk, done: false };
            },
            (error) => {
              detach();
              throw error;
            },
          );
        },
        return() {
          detach();
          stream.destroy();
          return Promise.resolve({ value: undefined, done: true });
        },
        [Symbol.asyncIterator]() { return this; },
      };
    }

    toArray() {
      return (async () => {
        const parts = [];
        for await (const chunk of this) parts.push(chunk);
        return parts;
      })();
    }

    static from(iterable, options) {
      const stream = new Readable(Object.assign({ objectMode: true }, options || {}));
      (async () => {
        try {
          for await (const item of iterable) {
            if (stream._destroyed) return;
            stream.push(item);
          }
          stream.push(null);
        } catch (error) {
          stream.destroy(error);
        }
      })();
      return stream;
    }
  }

  const initWritable = (target, options) => {
    const settings = options || {};
    target.objectMode = target.objectMode || !!settings.objectMode || !!settings.writableObjectMode;
    target.highWaterMark = settings.highWaterMark || target.highWaterMark || 16384;
    target._writeFn = typeof settings.write === 'function' ? settings.write : null;
    target._finalFn = typeof settings.final === 'function' ? settings.final : null;
    target._callbacks = [];
    target._pending = 0;
    target._needDrain = false;
    target._writing = false;
    target._draining = false;
    target._ending = false;
    target._finishing = false;
    target._corked = 0;
    target.writable = true;
    target.writableEnded = false;
    target.writableFinished = false;
    target.writableCorked = 0;
  };

  const toWriteChunk = (data) => (typeof data === 'string' ? Buffer.from(data) : wrap(data));

  // Shared tail of both write paths: settle one write, then look at what is left.
  const settledWrite = (target, callback, error) => {
    target._writing = false;
    if (error) {
      target.writable = false;
      if (callback) callback(error);
      if (typeof target.destroy === 'function') target.destroy(error);
      else target.emit('error', error);
      return;
    }
    try {
      if (callback) callback(null);
    } catch (caught) {
      if (typeof target.destroy === 'function') target.destroy(caught);
      else target.emit('error', caught);
      return;
    }
    // Node only fires drain after a write that came back false once.
    if (
      target._needDrain &&
      !target._destroyed &&
      target._pending < target.highWaterMark &&
      !(typeof target._buffered === 'number' && target._buffered >= target.highWaterMark)
    ) {
      target._needDrain = false;
      target.emit('drain');
    }
    target._drainWrites();
    target._finishIfDone();
  };

  const writableMethods = {
    write(chunk, encoding, callback) {
      if (typeof encoding === 'function') {
        callback = encoding;
        encoding = undefined;
      }
      if (this._destroyed) {
        const error = new Error('Cannot call write after a stream was destroyed');
        error.code = 'ERR_STREAM_DESTROYED';
        if (callback) defer(() => callback(error));
        else this.emit('error', error);
        return false;
      }
      if (this.writableEnded) {
        const error = new Error('write after end');
        if (callback) defer(() => callback(error));
        else this.emit('error', error);
        return false;
      }
      const data = asChunk(this, chunk, encoding);
      const size = sizeOf(this, data);
      this._pending += size;
      // An idle uncorked writer takes the chunk straight to _write: queueing it in the
      // native buffer only to shift it back out costs two host calls per write.
      if (!this._writing && !this._corked && this._callbacks.length === 0) {
        this._writeNow(data, size, callback || null);
      } else {
        __stream_write(this._stream, data);
        this._callbacks.push(callback || null);
        if (!this._corked) this._drainWrites();
      }
      const writable =
        !this._destroyed &&
        this._pending < this.highWaterMark &&
        !(typeof this._buffered === 'number' && this._buffered >= this.highWaterMark);
      if (!writable && !this._destroyed) this._needDrain = true;
      return writable;
    },

    end(chunk, encoding, callback) {
      if (typeof chunk === 'function') {
        callback = chunk;
        chunk = undefined;
      } else if (typeof encoding === 'function') {
        callback = encoding;
        encoding = undefined;
      }
      if (this._destroyed) return this;
      if (chunk !== undefined && chunk !== null) this.write(chunk, encoding);
      if (this._destroyed) return this;
      this.writableEnded = true;
      this._ending = true;
      if (callback) this.once('finish', callback);
      if (this._corked > 0) {
        this._corked = 0;
        this.writableCorked = 0;
        this._drainWrites();
      }
      this._finishIfDone();
      return this;
    },

    cork() {
      this._corked += 1;
      this.writableCorked = this._corked;
    },

    uncork() {
      if (this._corked > 0) {
        this._corked -= 1;
        this.writableCorked = this._corked;
        if (this._corked === 0) this._drainWrites();
      }
    },

    _writeNow(data, size, callback) {
      this._writing = true;
      let settled = false;
      const done = (error) => {
        if (settled) return;
        settled = true;
        this._pending -= size;
        settledWrite(this, callback, error);
      };
      if (!this._writeFn) {
        done(null);
        return;
      }
      try {
        this._writeFn(toWriteChunk(data), 'buffer', done);
      } catch (error) {
        done(error);
      }
    },

    _drainWrites() {
      if (this._draining) return;
      this._draining = true;
      while (!this._writing && !this._corked && this._callbacks.length > 0) {
        const raw = __stream_shift_write(this._stream);
        if (raw === null) break;
        const callback = this._callbacks.shift();
        const data = this.objectMode ? raw : wrap(raw);
        const size = sizeOf(this, data);
        this._writing = true;
        let settled = false;
        const done = (error) => {
          if (settled) return;
          settled = true;
          this._pending -= size;
          settledWrite(this, callback, error);
        };
        if (!this._writeFn) {
          done(null);
          continue;
        }
        try {
          this._writeFn(data, 'buffer', done);
        } catch (error) {
          done(error);
          return;
        }
      }
      this._draining = false;
      this._finishIfDone();
    },

    _finishIfDone() {
      if (this._destroyed || !this._ending || this._finishing || this._writing) return;
      if (this._callbacks.length > 0 || this._pending > 0) return;
      this._finishing = true;
      const finish = () => {
        if (this._destroyed) return;
        this.writable = false;
        this.writableFinished = true;
        this.emit('finish');
        this.emit('close');
      };
      if (!this._finalFn) {
        finish();
        return;
      }
      try {
        this._finalFn((error) => {
          if (error) {
            if (typeof this.destroy === 'function') this.destroy(error);
            else this.emit('error', error);
          } else {
            finish();
          }
        });
      } catch (error) {
        if (typeof this.destroy === 'function') this.destroy(error);
        else this.emit('error', error);
      }
    },
  };

  class Writable extends Stream {
    constructor(options) {
      super();
      this._stream = __stream_open(false);
      this._destroyed = false;
      initWritable(this, options);
    }
  }
  Object.assign(Writable.prototype, writableMethods);

  class Duplex extends Readable {
    constructor(options) {
      super(options);
      initWritable(this, options);
    }
  }
  Object.assign(Duplex.prototype, writableMethods);

  class Transform extends Duplex {
    constructor(options) {
      super(options);
      const settings = options || {};
      this._transformFn = typeof settings.transform === 'function'
        ? settings.transform
        : (chunk, encoding, done) => done(null, chunk);
      this._flushTransformFn = typeof settings.flush === 'function' ? settings.flush : null;
      this._startTransform();
      // Sealing the write side has to seal the read side too, otherwise downstream
      // never sees 'end' and pipeline waits forever.
      if (!settings.final) {
        this._finalFn = (done) => {
          const close = () => {
            this.push(null);
            done();
          };
          if (!this._flushTransformFn) {
            close();
            return;
          }
          try {
            this._flushTransformFn((error, output) => {
              if (error) return done(error);
              if (output !== undefined && output !== null) this.push(output);
              close();
            });
          } catch (error) {
            done(error);
          }
        };
      }
    }
  }
  Object.assign(Transform.prototype, writableMethods, {
    _startTransform() {
      this._writeFn = (data, encoding, done) => {
        try {
          this._transformFn(data, encoding, (error, output) => {
            if (error) return done(error);
            if (output !== undefined && output !== null) this.push(output);
            done(null);
          });
        } catch (error) {
          done(error);
        }
      };
    },
  });

  class PassThrough extends Transform {}

  const finished = (stream, callback) => {
    const promise = new Promise((resolve, reject) => {
      let done = false;
      const settle = (error) => {
        if (done) return;
        done = true;
        if (error) reject(error);
        else resolve();
      };
      stream.once('error', settle);
      stream.once('end', () => settle());
      stream.once('finish', () => settle());
      if (stream.readableEnded || stream.writableFinished) settle();
    });
    if (callback) {
      promise.then(() => callback(null), (error) => callback(error));
      return undefined;
    }
    return promise;
  };

  const pipeline = (...args) => {
    const callback = typeof args[args.length - 1] === 'function' ? args.pop() : null;
    // Node takes the streams spread out or as one array: pipeline([a, b, c], callback).
    const streams = args.length === 1 && Array.isArray(args[0]) ? args[0] : args;
    const promise = new Promise((resolve, reject) => {
      if (streams.length === 0) {
        resolve();
        return;
      }
      let settled = false;
      const fail = (error) => {
        if (settled) return;
        settled = true;
        for (const stream of streams) {
          if (stream && typeof stream.destroy === 'function') {
            try { stream.destroy(error); } catch (ignored) { /* already tearing down */ }
          }
        }
        reject(error);
      };
      for (const stream of streams) {
        if (stream && typeof stream.once === 'function') stream.once('error', fail);
      }
      for (let index = 0; index < streams.length - 1; index += 1) {
        streams[index].pipe(streams[index + 1]);
      }
      const last = streams[streams.length - 1];
      const isReadableOnly = last instanceof Readable && !(last instanceof Writable);
      last.once(isReadableOnly ? 'end' : 'finish', () => {
        if (settled) return;
        settled = true;
        resolve();
      });
    });
    if (callback) {
      promise.then(() => callback(null), (error) => callback(error));
      return undefined;
    }
    return promise;
  };

  const isDisturbed = (stream) => Boolean(stream && (stream._disturbed || stream.readableDidRead || stream.readableEnded));
  const isErrored = (stream) => Boolean(
    stream &&
      (stream._state === 'errored' ||
        (stream._storedError !== undefined && stream._storedError !== null) ||
        (typeof stream._error !== 'function' && Boolean(stream._error)))
  );
  const isReadable = (stream) => Boolean(
    stream &&
      ((typeof stream.readable === 'boolean' &&
        stream.readable &&
        !stream._destroyed &&
        !stream._ended &&
        (typeof stream._error === 'function' || !stream._error)) ||
        stream._state === 'readable')
  );

  const api = {
    Stream, Readable, Writable, Duplex, Transform, PassThrough,
    getDefaultHighWaterMark: (objectMode) => (objectMode ? 16 : 65536),
    pipeline, finished, promises: { pipeline, finished },
    isDisturbed, isErrored, isReadable,
  };
  api.default = api;
  globalThis.stream = api;
  globalThis.__stream_module = api;
  globalThis.__stream_promises = { pipeline, finished };
})();
