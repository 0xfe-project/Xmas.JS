// node:child_process, as runtime/js/child_process.js builds it (see runtime/docs/child-process.md).
//
// Options read: cwd, env, shell (only `true`), stdio ('pipe' | 'inherit' | 'ignore', one answer
// for all three streams), detached, windowsHide, encoding, and on the *Sync calls maxBuffer and
// failOnError. Everything else (uid, gid, timeout, signal, killSignal, argv0, input, ...) is
// ignored. No IPC: there is no `fork`, `send` or `disconnect`.

declare module "node:child_process" {
    import { EventEmitter } from "node:events";
    import type { Readable, Writable } from "node:stream";

    /** Encodings the output can be asked in. Any value other than 'buffer' decodes as UTF-8. */
    export type OutputEncoding = BufferEncoding;

    /** One stdio entry. File descriptors other than 1 and 2 (read as 'inherit'), 'ipc' and streams are not supported. */
    export type StdioOption = "pipe" | "inherit" | "ignore" | 0 | 1 | 2;

    export interface CommonOptions {
        /** Working directory of the child. */
        cwd?: string;
        /**
         * The child's whole environment, as in Node: it replaces this process's rather than adding
         * to it (`{ ...process.env, FOO: '1' }` to keep it). Leave it out for the current
         * `process.env`. `undefined` drops a key; other values become strings.
         */
        env?: Record<string, string | number | boolean | undefined>;
    }

    export interface SpawnOptions extends CommonOptions {
        /** `true` runs the command line through the platform shell. A shell path is NOT honoured (treated as no shell). */
        shell?: boolean;
        /**
         * One answer for all three streams. An array is honoured only when all entries agree;
         * a mix falls back to 'pipe'. With 'inherit', `stdout`/`stderr` are empty Readables.
         */
        stdio?: StdioOption | StdioOption[];
        /** Start the child in its own session / process group (`setsid` on Unix; detached/new group on Windows). */
        detached?: boolean;
        /** Hide the child process's console window on Windows (`CREATE_NO_WINDOW`). */
        windowsHide?: boolean;
    }

    export interface ExecOptions extends CommonOptions {
        /** Omitted or 'buffer': Buffers (unlike Node, whose default is 'utf8'); any other value: UTF-8 strings. */
        encoding?: OutputEncoding | "buffer" | null;
        stdio?: StdioOption | StdioOption[];
    }

    export interface ExecFileOptions extends ExecOptions {
        shell?: boolean;
    }

    export interface SyncOptions extends CommonOptions {
        /** Omitted or 'buffer': Buffers; any other value: UTF-8 strings. */
        encoding?: OutputEncoding | "buffer" | null;
        /** Largest stdout or stderr, in bytes (default 1 MiB); past it the call throws `ERR_CHILD_PROCESS_STDIO_MAXBUFFER`. */
        maxBuffer?: number;
        /** Not Node's: `false` returns the output of a failed command instead of throwing (execSync / execFileSync). */
        failOnError?: boolean;
    }

    export interface SpawnSyncOptions extends SyncOptions {
        shell?: boolean;
    }

    /** The error `exec`/`execFile` report: a failed spawn (`code` a string like 'ENOENT'), or a non-zero exit (`code` the exit status). */
    export interface ExecException extends Error {
        code?: number | string | null;
        signal?: string | null;
        stdout?: string | Buffer;
        stderr?: string | Buffer;
        syscall?: string;
        path?: string;
        spawnargs?: string[];
    }

    /** The error the *Sync calls throw on a non-zero exit. stderr is captured, not forwarded. */
    export interface SyncException extends Error {
        status: number | null;
        /** The signal number (not a name) when the child was killed by one. */
        signal: number | null;
        stdout: string | Buffer;
        stderr: string | Buffer;
    }

    /**
     * A running (or finished) child. Events: `'spawn'` (emitted synchronously inside `spawn()`,
     * before a listener can be attached), `'exit'` (code, signal), `'close'` (code, signal; after
     * stdout and stderr ended), `'error'` (failed spawn or wait).
     */
    export class ChildProcess extends EventEmitter {
        constructor();
        /** The operating system's pid, set by the time spawn() returns; undefined when the spawn failed. */
        pid: number | undefined;
        exitCode: number | null;
        /** The signal's name (e.g. 'SIGTERM') when the child was killed by one. */
        signalCode: string | null;
        /** Set by `kill()`. */
        killed: boolean;
        spawnfile: string;
        spawnargs: string[];
        stdin: Writable | null;
        stdout: Readable | null;
        stderr: Readable | null;
        /**
         * Sends a signal (name or number; default SIGTERM) with kill(2). On Windows any signal
         * ends the process. Throws for an unknown signal name; false if the child never started.
         */
        kill(signal?: string | number): boolean;
        /** Lets the event loop exit while the child process is still running. */
        unref(): this;
        /** Keeps the event loop alive while the child process is running. */
        ref(): this;
    }

    /** What `spawn` returns: the three streams are always there (empty ones when not piped). */
    export interface ChildProcessWithStreams extends ChildProcess {
        stdin: Writable;
        stdout: Readable;
        stderr: Readable;
    }

    /**
     * Starts `command` with `args` (an argv; no shell unless `shell: true`, which joins them with
     * spaces). A command that cannot be started does not throw: `'error'` then `'close'(-2, null)`
     * are emitted on the next microtask.
     */
    export function spawn(command: string, options?: SpawnOptions): ChildProcessWithStreams;
    export function spawn(command: string, args?: readonly unknown[] | null, options?: SpawnOptions): ChildProcessWithStreams;

    export type ExecCallback<T> = (error: ExecException | null, stdout: T, stderr: T) => void;

    /**
     * Runs a command line through the shell and calls back with everything it printed. The
     * callback is required (TypeError otherwise). Without `encoding` the output is Buffers.
     * `maxBuffer` and `timeout` are not honoured here. A failed spawn calls back with
     * `(error, null, null)`.
     */
    export function exec(command: string, callback: ExecCallback<Buffer>): ChildProcessWithStreams;
    export function exec(command: string, options: ExecOptions & { encoding: OutputEncoding }, callback: ExecCallback<string>): ChildProcessWithStreams;
    export function exec(command: string, options: (ExecOptions & { encoding?: "buffer" | null }) | null | undefined, callback: ExecCallback<Buffer>): ChildProcessWithStreams;
    export function exec(command: string, options: ExecOptions | null | undefined, callback: ExecCallback<string | Buffer>): ChildProcessWithStreams;

    /** Like `exec` but with an argv and no shell (unless `shell: true`). The callback is required. */
    export function execFile(file: string, callback: ExecCallback<Buffer>): ChildProcessWithStreams;
    export function execFile(file: string, args: readonly unknown[] | null | undefined, callback: ExecCallback<Buffer>): ChildProcessWithStreams;
    export function execFile(file: string, args: readonly unknown[] | null | undefined, options: ExecFileOptions & { encoding: OutputEncoding }, callback: ExecCallback<string>): ChildProcessWithStreams;
    export function execFile(file: string, args: readonly unknown[] | null | undefined, options: (ExecFileOptions & { encoding?: "buffer" | null }) | null | undefined, callback: ExecCallback<Buffer>): ChildProcessWithStreams;
    export function execFile(file: string, args: readonly unknown[] | null | undefined, options: ExecFileOptions | null | undefined, callback: ExecCallback<string | Buffer>): ChildProcessWithStreams;

    /**
     * Runs a command line through the shell, blocking the realm thread, and returns its stdout.
     * Throws a SyncException on a non-zero exit (unless `failOnError: false`) or a failed spawn.
     * stdio, input and timeout are not taken.
     */
    export function execSync(command: string, options: SyncOptions & { encoding: OutputEncoding }): string;
    export function execSync(command: string, options?: SyncOptions & { encoding?: "buffer" | null }): Buffer;
    export function execSync(command: string, options?: SyncOptions): string | Buffer;

    /** Like `execSync` with an argv and no shell. */
    export function execFileSync(file: string, options: SyncOptions & { encoding: OutputEncoding }): string;
    export function execFileSync(file: string, options?: SyncOptions & { encoding?: "buffer" | null }): Buffer;
    export function execFileSync(file: string, args: readonly unknown[] | null | undefined, options: SyncOptions & { encoding: OutputEncoding }): string;
    export function execFileSync(file: string, args?: readonly unknown[] | null, options?: SyncOptions & { encoding?: "buffer" | null }): Buffer;
    export function execFileSync(file: string, args?: readonly unknown[] | null, options?: SyncOptions): string | Buffer;

    export interface SpawnSyncReturns<T> {
        /** The operating system's pid the child ran as. */
        pid: number;
        status: number | null;
        /** The signal number (not a name) when the child was killed by one. */
        signal: number | null;
        stdout: T;
        stderr: T;
        output: [null, T, T];
    }

    /**
     * Runs a command to its end, blocking the realm thread. A non-zero exit does not throw; a
     * command that cannot be started, or output over `maxBuffer`, does.
     */
    export function spawnSync(command: string, options: SpawnSyncOptions & { encoding: OutputEncoding }): SpawnSyncReturns<string>;
    export function spawnSync(command: string, options?: SpawnSyncOptions & { encoding?: "buffer" | null }): SpawnSyncReturns<Buffer>;
    export function spawnSync(command: string, args: readonly unknown[] | null | undefined, options: SpawnSyncOptions & { encoding: OutputEncoding }): SpawnSyncReturns<string>;
    export function spawnSync(command: string, args?: readonly unknown[] | null, options?: SpawnSyncOptions & { encoding?: "buffer" | null }): SpawnSyncReturns<Buffer>;
    export function spawnSync(command: string, args?: readonly unknown[] | null, options?: SpawnSyncOptions): SpawnSyncReturns<string | Buffer>;

    const child_process: typeof import("node:child_process");
    export default child_process;
}

declare module "child_process" {
    export * from "node:child_process";
    export { default } from "node:child_process";
}
