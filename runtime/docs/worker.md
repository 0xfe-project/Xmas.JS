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

## node:worker_threads

`node:worker_threads`'s `Worker` is the same thing in Node's shape:

```js
import { Worker } from 'node:worker_threads';
const worker = new Worker(new URL('./index.ts', import.meta.url), { workerData: { path: '/tmp/db' } });
worker.on('message', (value) => console.log(value));
worker.on('exit', (code) => console.log('exit', code));
worker.postMessage({ type: 'sync' });
```

```js
// index.ts, in the worker
import { parentPort, workerData, isMainThread, threadId } from 'node:worker_threads';
parentPort.on('message', (request) => parentPort.postMessage({ done: workerData.path }));
```

- `new Worker(filename, { workerData, eval, name })`: `filename` as for the web's Worker (a path, a
  `file:` or `blob:` URL), or the source itself with `eval: true`. `workerData` is cloned like a
  message.
- Events on the Worker: `online`, `message` (the value itself), `messageerror`, `error` (an `Error`
  for what the worker did not catch), `exit` with the code: 0, or 1 when its module failed or it was
  terminated. `terminate()` returns a promise of the code; `ref()`/`unref()`; `threadId`.
- In the worker: `isMainThread` is `false`, `threadId` its number, `workerData` the clone (`null`
  when none was given, as on the main thread), and `parentPort` an EventEmitter whose `'message'`
  listeners get the value. As in Node, the worker stays alive while `parentPort` has a `'message'`
  listener and is neither closed nor `unref()`'d, and otherwise ends when its work is done.

## Not there

`SharedArrayBuffer` and `Atomics` are not shared between workers: a `SharedArrayBuffer` in a message
or in `workerData` arrives as a copy of what it held when it was posted. Nothing is transferred.
There is no `importScripts`, no `resourceLimits`, no `SHARE_ENV`/`env` handling, and no
`MessagePort` passed between threads (`MessageChannel` works on one thread). `process.exit()` in a
worker ends the whole process, not only the worker. An error a worker's message handler throws is
an `error` event; it does not end the worker as it would in Node.

## Where the code is

| File | Holds |
| --- | --- |
| `runtime/src/modules/worker.rs` | the thread, its realm, the blob URL table |
| `runtime/js/worker.js` | `Worker`, `MessageEvent`, `ErrorEvent`, the worker's global scope, the message encoding |
| `runtime/js/worker_threads.js`, `runtime/src/modules/worker_threads.rs` | `node:worker_threads`: Node's `Worker`, `parentPort`, `workerData` |
| `runtime/src/host/pending.rs` | `Mailbox`: posting to a realm from any thread |
| `runtime/tests/worker.rs` | the tests |
