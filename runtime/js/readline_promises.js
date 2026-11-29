// node:readline/promises: the same interface, with answers instead of listeners.
//
// The line machinery is the one node:readline already has: this wraps an interface and turns its
// 'line' event into something a caller can await. Two things follow from that:
//   - a line that arrives with nobody waiting is kept, so question() asking later still gets it;
//   - close() settles every waiting question with null instead of leaving it pending forever.

(function (global) {
  'use strict';

  const base = global.__readline_module;
  if (!base) throw new Error('node:readline/promises: node:readline is not installed');

  function createInterface(options) {
    const inner = base.createInterface(options);
    const waiting = [];
    const buffered = [];
    let closed = false;

    inner.on('line', (line) => {
      const next = waiting.shift();
      if (next === undefined) buffered.push(line);
      else next.resolve(line);
    });

    inner.on('close', () => {
      closed = true;
      for (const next of waiting.splice(0)) next.resolve(null);
    });

    function nextLine() {
      if (buffered.length > 0) return Promise.resolve(buffered.shift());
      if (closed) return Promise.resolve(null);
      return new Promise((resolve) => waiting.push({ resolve }));
    }

    function output() {
      if (options && options.output) return options.output;
      return globalThis.process && globalThis.process.stdout ? globalThis.process.stdout : null;
    }

    const api = {
      /** question(query): writes the query, resolves with the next line. */
      question(query) {
        const stream = output();
        if (stream && typeof stream.write === 'function' && query !== undefined) stream.write(String(query));
        return nextLine().then((line) => (line === null ? '' : line));
      },

      /** A write goes to the terminal, not to the input stream. */
      write(data) {
        const stream = output();
        if (stream && typeof stream.write === 'function') stream.write(String(data));
      },

      close() {
        inner.close();
        return api;
      },

      pause() {
        if (typeof inner.pause === 'function') inner.pause();
        return api;
      },

      resume() {
        if (typeof inner.resume === 'function') inner.resume();
        return api;
      },

      on(event, listener) {
        inner.on(event, listener);
        return api;
      },

      once(event, listener) {
        inner.once(event, listener);
        return api;
      },

      off(event, listener) {
        if (typeof inner.off === 'function') inner.off(event, listener);
        return api;
      },

      removeListener(event, listener) {
        if (typeof inner.removeListener === 'function') inner.removeListener(event, listener);
        return api;
      },

      setPrompt(value) {
        api._prompt = String(value);
      },

      getPrompt() {
        return api._prompt === undefined ? '' : api._prompt;
      },

      get terminal() {
        return inner.terminal;
      },

      get closed() {
        return closed;
      },

      async *[Symbol.asyncIterator]() {
        while (true) {
          const line = await nextLine();
          if (line === null) return;
          yield line;
        }
      },

      /** The interface underneath, for a caller that wants the event form as well. */
      get base() {
        return inner;
      },
    };
    return api;
  }

  const api = { createInterface };
  api.default = api;
  global.__readline_promises_module = api;
})(globalThis);
