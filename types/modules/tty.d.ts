// node:tty and tty.
//
// ReadStream and WriteStream are not streams here: both extend the global EventTarget (not
// net.Socket / stream.Readable / stream.Writable, and not EventEmitter, so there is no `on`/`emit`).
// WriteStream writes through process.stdout/process.stderr; ReadStream reads nothing.

declare module "node:tty" {
    /**
     * Whether `fd` is a terminal. Only 0, 1 and 2 can answer `true` (checked natively);
     * any other descriptor is `false`.
     */
    export function isatty(fd: number): boolean;

    /**
     * A placeholder for terminal input: it reports `isTTY` and accepts Node's calls, but nothing
     * is ever read and no event is ever dispatched. `setRawMode` only records the flag; the
     * terminal mode is not changed.
     */
    export interface ReadStream extends EventTarget {
        /** The descriptor given to the constructor. */
        readonly fd: number;
        /** `isatty(fd)` at construction. */
        readonly isTTY: boolean;
        /** The flag last passed to `setRawMode`. */
        readonly isRaw: boolean;
        /** `true` until `destroy()`. */
        readable: boolean;
        /** Records `mode`; the terminal is not put into raw mode. */
        setRawMode(mode: boolean): this;
        /** Does nothing. */
        setEncoding(encoding?: string): this;
        /** Does nothing. */
        pause(): this;
        /** Does nothing. */
        resume(): this;
        /** Sets `readable` to `false`. */
        destroy(error?: unknown): this;
    }

    export var ReadStream: {
        prototype: ReadStream;
        /** @param fd Defaults to 0. `options` is stored and ignored. */
        new (fd?: number, options?: object): ReadStream;
    };

    export interface WriteStreamOptions {
        /** Overrides the colour depth `getColorDepth()` reports (1, 4, 8 or 24). Not a Node option. */
        colorDepth?: 1 | 4 | 8 | 24 | undefined;
    }

    /**
     * Terminal output over `process.stdout` (fd 1) or `process.stderr` (fd 2). Cursor methods write
     * ANSI escapes and return the stream (Node returns a boolean and takes a callback; here there
     * is no callback). No `"resize"` event is ever dispatched.
     */
    export interface WriteStream extends EventTarget {
        /** 1 or 2. */
        readonly fd: number;
        /** `isatty(fd)` at construction. */
        readonly isTTY: boolean;
        /** `COLUMNS` from the environment at startup, 0 when unset (the size is not asked of the terminal). */
        readonly columns: number;
        /** `LINES` from the environment at startup, 0 when unset. */
        readonly rows: number;
        /** `[columns, rows]`, from `COLUMNS`/`LINES`; `[0, 0]` when unknown. */
        getWindowSize(): [number, number];
        /**
         * 1, 4, 8 or 24, from the environment only: `FORCE_COLOR` wins, then `NO_COLOR`, then
         * `COLORTERM=truecolor`/`TERM_PROGRAM=iTerm.app`, then `TERM`. The `env` argument Node
         * takes is ignored; `options.colorDepth` from the constructor overrides all of it.
         */
        getColorDepth(env?: object): number;
        /** Whether at least `count` colours (default 16) are available, per `getColorDepth()`. */
        hasColors(count?: number): boolean;
        /**
         * Writes to stdout/stderr and returns `true`. A Buffer is decoded with `encoding`
         * (default utf8); any other non-string is written as `String(chunk)`.
         */
        write(chunk: string | Buffer, callback?: () => void): boolean;
        write(chunk: string | Buffer, encoding?: string, callback?: () => void): boolean;
        /** Writes `chunk` if given. The underlying stdio is not closed. */
        end(chunk?: string | Buffer): this;
        /**
         * Clears part of the current line, with the raw ANSI `EL` numbering, which is NOT Node's:
         * 0 (default) and any other value clear from the cursor to the end, 1 from the start to the
         * cursor, 2 the whole line. (Node: -1 left of cursor, 1 right of cursor, 0 whole line.)
         */
        clearLine(dir?: -1 | 0 | 1 | 2): this;
        /** Clears from the cursor down. */
        clearScreenDown(): this;
        /** Moves the cursor to column `x`, row `y`. Without `y` it moves to the first row (Node keeps the row). */
        cursorTo(x: number, y?: number): this;
        /** Moves the cursor relative to where it is. */
        moveCursor(dx: number, dy: number): this;
    }

    export var WriteStream: {
        prototype: WriteStream;
        /**
         * @param fd Defaults to 1.
         * @throws Error `tty.WriteStream supports fd 1 and 2` for any other descriptor.
         */
        new (fd?: number, options?: WriteStreamOptions): WriteStream;
    };

    /** A plain object holding the three exports. */
    const tty: Omit<typeof import("node:tty"), "default">;
    export default tty;
}

declare module "tty" {
    export * from "node:tty";
    export { default } from "node:tty";
}
