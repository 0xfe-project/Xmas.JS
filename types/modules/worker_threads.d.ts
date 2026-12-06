// node:worker_threads: Worker runs a module in a realm of its own on a thread of its own (the same
// machinery as the global `Worker`, see runtime/docs/worker.md); MessageChannel and MessagePort are
// the single-thread kind. Implementation: runtime/js/worker_threads.js.

declare module "node:worker_threads" {
  /** `false` inside a worker, `true` elsewhere. */
  const isMainThread: boolean;
  /** `0` on the main thread; a worker's number, unique in the process, inside one. */
  const threadId: number;
  /**
   * Inside a worker started by this module's `Worker`: the port to the parent. `on("message")`
   * receives the value itself, as in Node, and keeps the worker alive; `close()` lets it end.
   * `null` elsewhere.
   */
  const parentPort: ParentPort | null;
  /** A structured clone of the `workerData` the worker was started with; `null` when none. */
  const workerData: any;
  /** Always an empty frozen object. */
  const resourceLimits: Readonly<Record<string, never>>;
  /** `Symbol.for("nodejs.worker_threads.SHARE_ENV")`; not acted on. */
  const SHARE_ENV: unique symbol;

  /** A worker's side of its channel to the parent. */
  interface ParentPort {
    postMessage(value: unknown, transferList?: readonly unknown[]): void;
    on(type: "message", listener: (value: any) => void): this;
    on(type: "close", listener: () => void): this;
    once(type: "message", listener: (value: any) => void): this;
    off(type: "message", listener: (value: any) => void): this;
    addEventListener(type: "message", listener: (event: { data: any }) => void): void;
    removeEventListener(type: "message", listener: (event: { data: any }) => void): void;
    onmessage: ((event: { data: any }) => void) | null;
    start(): this;
    ref(): this;
    unref(): this;
    close(): void;
  }

  /**
   * What a port's listeners receive: an event-shaped object. Note that this differs from Node,
   * where `port.on("message", fn)` gets the value itself: here `on`, `once`, `addEventListener`
   * and `onmessage` all receive `{ data, target }`.
   */
  interface PortMessageEvent<T = unknown> {
    /** The posted value, by reference: it is not structured-cloned. */
    data: T;
    /** The receiving port. */
    target: MessagePort;
  }

  type PortMessageListener = (event: PortMessageEvent) => void;

  /**
   * One end of a channel. Both ends live on the same thread: a posted message is delivered to
   * the other end on a microtask, in order, by reference (no structured clone, no transfer).
   * Only the `"message"` event exists; there is no `'close'` event.
   */
  class MessagePort {
    /** Creates an unwired port; posting on it does nothing. Use `MessageChannel` (or `pair()`). */
    constructor();
    /** Xmas.JS: two ports wired to each other. */
    static pair(): [MessagePort, MessagePort];

    /** Called with each message, before the `"message"` listeners. */
    onmessage: PortMessageListener | null;

    /**
     * Delivers `value` to the other end on a microtask. Silently dropped if either end is
     * closed or the port is unwired.
     * @throws Error with code `ENOTSUP` if `transferList` is a non-empty array.
     */
    postMessage(value: unknown, transferList?: readonly unknown[]): void;
    addEventListener(type: "message", listener: PortMessageListener): void;
    removeEventListener(type: "message", listener: PortMessageListener): void;
    /** Only `"message"` is honoured; other events are ignored. */
    on(type: "message", listener: PortMessageListener): this;
    once(type: "message", listener: PortMessageListener): this;
    off(type: "message", listener: PortMessageListener): this;
    /** No-op: delivery starts at once. */
    start(): this;
    /** No-op. */
    ref(): this;
    /** No-op. */
    unref(): this;
    /**
     * Stops this end: its listeners are dropped and nothing more is sent or delivered. The other
     * end is not told (no `'close'` event).
     */
    close(): this;
  }

  /** Two `MessagePort`s wired to each other. */
  class MessageChannel {
    constructor();
    readonly port1: MessagePort;
    readonly port2: MessagePort;
  }

  /**
   * In Node, takes a queued message off `port` synchronously. Here it always returns
   * `undefined`: messages are delivered to listeners on a microtask and never queued for it.
   */
  function receiveMessageOnPort(port: MessagePort): { message: unknown } | undefined;

  /** Marks an object as non-transferable / uncloneable for Worker serialization. */
  function markAsUncloneable(object: object): void;

  interface WorkerOptions {
    /** Cloned and handed to the worker as its `workerData`. */
    workerData?: unknown;
    /** `filename` is the module's source, not where it is. */
    eval?: boolean;
    name?: string;
    [option: string]: unknown;
  }

  /**
   * A module run in a realm of its own, on a thread of its own. `filename` is a path, a `file:` or
   * `blob:` URL, or (with `eval: true`) the source. Messages are structured clones (nothing is
   * transferred; a SharedArrayBuffer is copied, not shared). Events: `online`, `message`, `error`
   * (an uncaught error in the worker), `exit` (the code: 0, or 1 after an error or `terminate()`).
   * `process.exit()` in a worker ends the whole process.
   */
  class Worker {
    constructor(filename: string | URL, options?: WorkerOptions);
    /** The worker's thread id; `-1` once it has exited. */
    readonly threadId: number;
    postMessage(value: unknown, transferList?: readonly unknown[]): void;
    on(type: "message", listener: (value: any) => void): this;
    on(type: "error", listener: (error: Error) => void): this;
    on(type: "exit", listener: (code: number) => void): this;
    on(type: "online" | "messageerror", listener: (...args: any[]) => void): this;
    once(type: "message", listener: (value: any) => void): this;
    once(type: "error", listener: (error: Error) => void): this;
    once(type: "exit", listener: (code: number) => void): this;
    once(type: "online" | "messageerror", listener: (...args: any[]) => void): this;
    off(type: string, listener: (...args: any[]) => void): this;
    /** Ends it; settles with its exit code. */
    terminate(): Promise<number>;
    ref(): this;
    unref(): this;
  }

  /** The module object. */
  const worker_threads: typeof import("node:worker_threads");
  export default worker_threads;

  export {
    isMainThread,
    threadId,
    parentPort,
    workerData,
    ParentPort,
    resourceLimits,
    SHARE_ENV,
    PortMessageEvent,
    PortMessageListener,
    MessagePort,
    MessageChannel,
    receiveMessageOnPort,
    markAsUncloneable,
    WorkerOptions,
    Worker,
  };
}

declare module "worker_threads" {
  export * from "node:worker_threads";
  export { default } from "node:worker_threads";
}
