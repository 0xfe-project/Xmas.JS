// node:readline and node:readline/promises, as runtime/js/readline.js and readline_promises.js
// build them. This is a line splitter over an input stream, not a line editor: there is no
// terminal handling, history, completer, cursor movement, prompt() or question() on the event
// interface, and `output` is only used by the promise interface's question()/write().

declare module "node:readline" {
    import { EventEmitter } from "node:events";

    /** What `input` may be: an async iterable of chunks (a Readable is one), or an emitter of `'data'`/`'end'`. */
    export type LineInput = AsyncIterable<unknown> | EventEmitter;

    export interface ReadLineOptions {
        /** Required: a TypeError is thrown without it. Chunks are decoded as UTF-8. */
        input: LineInput;
        /** Where question()/write() go in `readline/promises` (default process.stdout). Unused here. */
        output?: { write(data: string): unknown };
        /** Any value > 0 makes `\r\n` one line ending; otherwise lines are split on `\n` only and keep a trailing `\r`. */
        crlfDelay?: number;
        /** Ignored. */
        terminal?: boolean;
        /** Ignored. */
        prompt?: string;
        /** Ignored. */
        historySize?: number;
    }

    /**
     * Reads `input` and emits `'line'` (line without its ending) for each line, including a last
     * one without a newline, then `'close'`. `'error'` if the input fails. Reading starts at once.
     */
    export class Interface extends EventEmitter {
        constructor(options: ReadLineOptions);
        /** Stops reading, closes or destroys the input, and emits `'close'` (once). */
        close(): void;
    }

    /** `new Interface(options)`. Only the options-object form is taken. */
    export function createInterface(options: ReadLineOptions): Interface;

    const readline: typeof import("node:readline");
    export default readline;
}

declare module "readline" {
    export * from "node:readline";
    export { default } from "node:readline";
}

declare module "node:readline/promises" {
    import type { Interface as BaseInterface, ReadLineOptions } from "node:readline";

    /**
     * The promise interface: a plain object (not a class instance) over a `node:readline`
     * Interface. A line that arrives with no question waiting is kept for the next one.
     */
    export interface Interface extends AsyncIterable<string> {
        /** Writes `query` to the output, then resolves with the next line ('' once closed). No `signal` option. */
        question(query?: string): Promise<string>;
        /** Writes to the output (default process.stdout), not to the input. */
        write(data: unknown): void;
        /** Closes the underlying interface; waiting questions resolve with ''. */
        close(): this;
        /** No effect: the underlying interface cannot pause. */
        pause(): this;
        /** No effect: the underlying interface cannot pause. */
        resume(): this;
        on(event: "line", listener: (line: string) => void): this;
        on(event: "close", listener: () => void): this;
        on(event: "error", listener: (error: unknown) => void): this;
        on(event: string, listener: (...args: any[]) => void): this;
        once(event: "line", listener: (line: string) => void): this;
        once(event: "close", listener: () => void): this;
        once(event: "error", listener: (error: unknown) => void): this;
        once(event: string, listener: (...args: any[]) => void): this;
        off(event: string, listener: (...args: any[]) => void): this;
        removeListener(event: string, listener: (...args: any[]) => void): this;
        /** Stores a prompt string; nothing prints it. */
        setPrompt(prompt: string): void;
        getPrompt(): string;
        /** Always undefined: there is no terminal mode. */
        readonly terminal: undefined;
        readonly closed: boolean;
        /** The `node:readline` Interface underneath. */
        readonly base: BaseInterface;
        [Symbol.asyncIterator](): AsyncGenerator<string, void, unknown>;
    }

    export type { ReadLineOptions };

    /** Makes a promise interface; see `node:readline`'s options. */
    export function createInterface(options: ReadLineOptions): Interface;

    const readlinePromises: typeof import("node:readline/promises");
    export default readlinePromises;
}

declare module "readline/promises" {
    export * from "node:readline/promises";
    export { default } from "node:readline/promises";
}
