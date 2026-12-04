# Worker

The web's `Worker`: a module run in a realm of its own, on a thread of its own, that talks to the
code that started it with `postMessage`.

```js
const source = `self.onmessage = ({ data }) => postMessage(data * 2);`;
const worker = new Worker(URL.createObjectURL(new Blob([source], { type: 'text/javascript' })));
worker.onmessage = ({ data }) => { console.log(data); worker.terminate(); }; // 42
worker.postMessage(21);
```

## Starting one

`new Worker(url, { name })`, where `url` is

- a `blob:` URL from `URL.createObjectURL(blob)`; a blob whose type mentions `typescript` is compiled
  as TypeScript;
- a `file:` URL or a path (relative to the working directory), compiled by its extension like any
  module, its imports resolved against it.

`http(s):` and `data:` URLs throw. The module is read when the Worker is made, so a missing file
throws there; one that throws while it runs is an `error` event on the Worker.

A worker is a whole realm: every module and global the main one has, `xmas:ffi` included in the libc
build. Its global scope also has `self` (the global object), `name`, `postMessage(message)`,
`onmessage`, `onmessageerror`, `addEventListener`/`removeEventListener`, and `close()`, which ends it
once the work in hand is done.

## Messages

What is posted is a structured clone: primitives (with `NaN`, `-0` and BigInts), plain objects and
arrays, `Map`, `Set`, `Date`, `RegExp`, errors, `ArrayBuffer`s and typed arrays, with cycles and
shared references kept. A function or a symbol throws a `DataCloneError` at `postMessage`. Nothing is
transferred: a transfer list is accepted and ignored, and buffers are copied.

A message arrives as a `MessageEvent` whose `data` is the clone, on the receiving realm's own event
loop, in the order it was posted. Posting never waits for the other side, so a worker blocked inside
a long FFI call can post from a callback C makes during it (an SCM control handler, a comparator),
and the parent gets the message while the call is still running.

## Lifetime

- A running worker keeps its parent alive, as in Bun and Node, until it ends; `worker.unref()` lets
  the parent exit without it and `worker.ref()` undoes that.
- A worker lives while it has something to do or can still be sent something: it ends when its loop
  is idle after `close()`, after `terminate()`, or after its module failed. The parent then gets a
  `close` event.
- `worker.terminate()` ends it from outside: running JS is interrupted, and nothing more is delivered
  either way. JS cannot interrupt C, so a worker inside a blocking FFI call ends when the call returns.
- `process.exit()` in a worker ends the whole process.

## Not there

`node:worker_threads`'s `Worker` (with `parentPort`, `workerData`) still refuses to start; this is
the web's API. `SharedArrayBuffer` and `Atomics` are not shared between workers. There is no
`importScripts`.

## Where the code is

| File | Holds |
| --- | --- |
| `runtime/src/modules/worker.rs` | the thread, its realm, the blob URL table |
| `runtime/js/worker.js` | `Worker`, `MessageEvent`, `ErrorEvent`, the worker's global scope, the message encoding |
| `runtime/src/host/pending.rs` | `Mailbox`: posting to a realm from any thread |
| `runtime/tests/worker.rs` | the tests |
