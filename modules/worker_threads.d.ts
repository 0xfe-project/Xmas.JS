// node:worker_threads: the single-thread parts (MessageChannel, MessagePort) work; starting a
// worker is refused. Xmas.JS has one realm per runtime, so there is no second thread to run a
// worker on. Implementation: runtime/js/worker_threads.js.

declare module "node:worker_threads" {
  /** Always `true`: there are no worker threads. */
  const isMainThread: true;
  /** Always `0`. */
  const threadId: 0;
  /** Always `null`: this is never a worker. */
  const parentPort: null;
  /** Always an empty frozen object. */
  const resourceLimits: Readonly<Record<string, never>>;
  /** `Symbol.for("nodejs.worker_threads.SHARE_ENV")`; accepted nowhere, since `Worker` cannot be built. */
  const SHARE_ENV: unique symbol;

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

  /** Node's worker options; never read, since the constructor always throws. */
  interface WorkerOptions {
    [option: string]: unknown;
  }

  /**
   * Not supported. The constructor always throws an `Error` with code `ENOTSUP`
   * ("this runtime has one realm per runtime, so it cannot start a worker thread"). Run the work
   * inline instead.
   */
  class Worker {
    /** @throws Error with code `ENOTSUP`, always. */
    constructor(filename: string | URL, options?: WorkerOptions);
  }

  /** The module object; it also has `workerData: undefined`. */
  const worker_threads: typeof import("node:worker_threads") & { workerData: undefined };
  export default worker_threads;

  export {
    isMainThread,
    threadId,
    parentPort,
    resourceLimits,
    SHARE_ENV,
    PortMessageEvent,
    PortMessageListener,
    MessagePort,
    MessageChannel,
    receiveMessageOnPort,
    WorkerOptions,
    Worker,
  };
}

declare module "worker_threads" {
  export * from "node:worker_threads";
  export { default } from "node:worker_threads";
}
