// node:process — the global `process` object and its members as named exports
// (runtime/js/process.js, runtime/src/modules/process.rs).

declare module "node:process" {
    /**
     * `process.platform`: Rust's target OS name, with `macos` spelled `darwin` and `windows`
     * spelled `win32` as Node does.
     */
    export type Platform =
        | "linux"
        | "darwin"
        | "win32"
        | "freebsd"
        | "openbsd"
        | "netbsd"
        | "dragonfly"
        | "android"
        | "ios"
        | "solaris"
        | "illumos";

    /**
     * `process.arch`: Rust's target arch, with `x86_64` spelled `x64`, `aarch64` spelled `arm64` and
     * `x86` spelled `ia32` as Node does; any other arch keeps Rust's spelling.
     */
    export type Architecture =
        | "x64"
        | "arm64"
        | "ia32"
        | "arm"
        | "riscv64"
        | "loongarch64"
        | "powerpc64"
        | "s390x"
        | "wasm32";

    /**
     * The environment, as strings. Writes and deletes reach the native environment (so a spawned
     * child sees them); assigned values are converted with `String()`.
     */
    export interface ProcessEnv {
        [name: string]: string | undefined;
    }

    /** What `process.memoryUsage()` reports, all in bytes, all about this realm's engine heap. */
    export interface MemoryUsage {
        /** Not resident memory: the heap the engine has reserved (same as `heapUsed`). */
        rss: number;
        /** The realm's heap cap (64 MiB by default). */
        heapTotal: number;
        /** The heap in use, as of the last turn of the event loop. */
        heapUsed: number;
        /** Always 0: buffers live inside the engine heap. */
        external: number;
        /** Always 0: array buffers live inside the engine heap. */
        arrayBuffers: number;
    }

    export interface MemoryUsageFn {
        /** Reads the engine's heap report; see {@link MemoryUsage} for what each number means. */
        (): MemoryUsage;
        /** `memoryUsage().rss`. */
        rss(): number;
    }

    export interface HRTime {
        /**
         * `[seconds, nanoseconds]` of a monotonic clock, or the difference from `previous`.
         */
        (previous?: [number, number]): [number, number];
        /** The monotonic clock in nanoseconds. */
        bigint(): bigint;
    }

    /**
     * `process.stdout` / `process.stderr`: an EventEmitter with a synchronous `write`, not a
     * `stream.Writable`. There is no `pipe` target behaviour, no backpressure and no `"drain"`.
     */
    export interface WriteStream extends EventEmitter {
        /** 1 for stdout, 2 for stderr. */
        readonly fd: number;
        /** Whether the descriptor is a terminal. */
        isTTY: boolean;
        /** Always 80: the terminal size is not queried here (see `node:tty`). */
        columns: number;
        /** Always 24: the terminal size is not queried here (see `node:tty`). */
        rows: number;
        /**
         * Writes `chunk` synchronously and always returns true. A Buffer is decoded with
         * `encoding` (default utf8) first; any other non-string is written as `String(chunk)`.
         * `callback` is called synchronously.
         */
        write(chunk: string | Uint8Array, callback?: (error?: Error | null) => void): boolean;
        write(chunk: string | Uint8Array, encoding?: BufferEncoding, callback?: (error?: Error | null) => void): boolean;
        /** Writes `chunk` if given. The stream is not closed: later writes still print. */
        end(chunk?: string | Uint8Array): void;
    }

    /**
     * `process.stdin`: a placeholder EventEmitter. It never emits `"data"` or `"end"`, and `read()`
     * always returns null; the other methods are no-ops that return the stream. Read input with
     * the runtime's `stdin` / `question` globals or `node:readline` instead.
     */
    export interface ReadStream extends EventEmitter {
        /** Always 0. */
        readonly fd: number;
        /** Whether stdin is a terminal. */
        isTTY: boolean;
        /** Always null. */
        read(size?: number): null;
        /** No-op. */
        pause(): this;
        /** No-op. */
        resume(): this;
        /** No-op. */
        setEncoding(encoding?: BufferEncoding): this;
        /** No-op: the terminal mode is not changed. */
        setRawMode(mode: boolean): this;
        /** No-op. */
        ref(): this;
        /** No-op. */
        unref(): this;
        /** No-op. */
        destroy(error?: Error): this;
    }

    /** The process object (also the global `process`). An EventEmitter. */
    export interface Process extends EventEmitter {
        /** The command line: the arguments the host passed in. */
        argv: string[];
        /** `argv[0]`, or `""` when argv is empty. */
        argv0: string;
        /** The path of the running executable (`""` when it cannot be found). */
        execPath: string;
        /** Always `[]`. */
        execArgv: string[];
        /** Always `"xmas"`. Assigning it does not rename the OS process. */
        title: string;
        /** `{ name: "xmas" }`. */
        release: { name: string };
        /** The environment; see {@link ProcessEnv}. */
        env: ProcessEnv;
        /** The operating system. */
        platform: Platform;
        /** The CPU architecture. */
        arch: Architecture;
        /** The OS process id. */
        pid: number;
        /** Always 0: a realm has no parent process a script can reach. */
        ppid: number;
        /** The Xmas.JS version, `"v"`-prefixed (not a Node version). */
        version: string;
        /** `{ xmas: "<version>" }`; there is no `node`, `v8` or other entry. */
        versions: { readonly xmas: string; readonly [component: string]: string | undefined };
        /** Set by `exit()` to the code it was given. Not read when the process ends normally. */
        exitCode?: number;
        /** The current working directory. */
        cwd(): string;
        /** Changes the current working directory; throws when it cannot. */
        chdir(directory: string): void;
        /**
         * Queues `callback(...args)` before any promise callback queued after it. An exception
         * from it goes to `"uncaughtException"` listeners, or is printed to stderr when there are none.
         */
        nextTick<A extends unknown[]>(callback: (...args: A) => void, ...args: A): void;
        /** High-resolution monotonic time. */
        hrtime: HRTime;
        /** Seconds since this realm's clock started. */
        uptime(): number;
        /** Heap figures; see {@link MemoryUsage}. */
        memoryUsage: MemoryUsageFn;
        /**
         * Emits `"exit"` and ends the process with `code` (default 0).
         *
         * Under a capturing host (the test runner, benchmarks) it throws `Error("process.exit(<code>)")`
         * instead of exiting.
         */
        exit(code?: number | string): never;
        /** Always throws: `process.abort is not supported`. */
        abort(): never;
        /**
         * Sends `signal` (default `"SIGTERM"`) to the process `pid` and returns true. Signal `0` sends
         * nothing and only checks that the process exists.
         *
         * Throws an error with `code` `"ESRCH"` when there is no such process, `"EPERM"` when it exists
         * but may not be signalled, and a `TypeError` (`ERR_UNKNOWN_SIGNAL`) for a signal name this
         * platform does not have. On Windows, 0 checks, `SIGINT`/`SIGQUIT`/`SIGKILL`/`SIGTERM` end the
         * process, and any other signal throws `"ENOSYS"`.
         */
        kill(pid: number, signal?: string | number): true;
        /** Always returns 0o22. A mask argument is ignored; the process umask is not changed. */
        umask(mask?: number): number;
        /** Emits `"warning"` with `warning`, then prints `(Warning) <message>` to stderr. Only the first argument is used. */
        emitWarning(warning: string | Error): void;
        /** Writes to the host's stdout. */
        stdout: WriteStream;
        /** Writes to the host's stderr. */
        stderr: WriteStream;
        /** A placeholder that never produces input; see {@link ReadStream}. */
        stdin: ReadStream;

        /** `"exit"` is emitted by `process.exit()` only, not when the script ends on its own. */
        on(event: "exit", listener: (code: number) => void): this;
        /** Only errors thrown inside `nextTick` callbacks are reported here. */
        on(event: "uncaughtException", listener: (error: unknown) => void): this;
        on(event: "warning", listener: (warning: string | Error) => void): this;
        on(eventName: string | symbol, listener: (...args: any[]) => void): this;
        once(event: "exit", listener: (code: number) => void): this;
        once(event: "uncaughtException", listener: (error: unknown) => void): this;
        once(event: "warning", listener: (warning: string | Error) => void): this;
        once(eventName: string | symbol, listener: (...args: any[]) => void): this;
    }

    const process: Process;

    /** `process.argv`. */
    export const argv: Process["argv"];
    /** `process.argv0`. */
    export const argv0: Process["argv0"];
    /** `process.execPath`. */
    export const execPath: Process["execPath"];
    /** `process.execArgv` (always `[]`). */
    export const execArgv: Process["execArgv"];
    /** `process.title` as it was at startup (`"xmas"`). */
    export const title: Process["title"];
    /** `process.release`. */
    export const release: Process["release"];
    /** `process.env` (the same object). */
    export const env: Process["env"];
    /** `process.platform`. */
    export const platform: Process["platform"];
    /** `process.arch`. */
    export const arch: Process["arch"];
    /** `process.pid`. */
    export const pid: Process["pid"];
    /** `process.ppid` (always 0). */
    export const ppid: Process["ppid"];
    /** `process.version`. */
    export const version: Process["version"];
    /** `process.versions`. */
    export const versions: Process["versions"];
    /** `process.cwd`. */
    export const cwd: Process["cwd"];
    /** `process.chdir`. */
    export const chdir: Process["chdir"];
    /** `process.nextTick`. */
    export const nextTick: Process["nextTick"];
    /** `process.hrtime`. */
    export const hrtime: Process["hrtime"];
    /** `process.uptime`. */
    export const uptime: Process["uptime"];
    /** `process.memoryUsage`. */
    export const memoryUsage: Process["memoryUsage"];
    /** `process.exit`. */
    export const exit: Process["exit"];
    /** `process.kill`: send a signal by pid; signal 0 checks the process exists. */
    export const kill: Process["kill"];
    /** `process.umask` (always 0o22). */
    export const umask: Process["umask"];
    /** `process.emitWarning`. */
    export const emitWarning: Process["emitWarning"];
    /** `process.stdout`. */
    export const stdout: Process["stdout"];
    /** `process.stderr`. */
    export const stderr: Process["stderr"];

    /**
     * EventEmitter's `on`, exported unbound: it only works called with the process as `this`
     * (`on.call(process, ...)`); a bare `on(...)` throws. Use `process.on`.
     */
    export function on(this: Process, eventName: string | symbol, listener: (...args: any[]) => void): Process;
    /** EventEmitter's `off`, exported unbound; see {@link on}. Use `process.off`. */
    export function off(this: Process, eventName: string | symbol, listener: (...args: any[]) => void): Process;
    /** EventEmitter's `once`, exported unbound; see {@link on}. Use `process.once`. */
    export function once(this: Process, eventName: string | symbol, listener: (...args: any[]) => void): Process;
    /** EventEmitter's `emit`, exported unbound; see {@link on}. Use `process.emit`. */
    export function emit(this: Process, eventName: string | symbol, ...args: any[]): boolean;

    /** The process object itself (the global `process`). */
    export default process;
}

declare module "process" {
    export * from "node:process";
    export { default } from "node:process";
}
