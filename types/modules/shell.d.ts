// xmas:shell — zx's scripting API, as Xmas.JS provides it (runtime/js/exec.js, docs/exec.md).
//
// Every export here is also a global (see globals/shell.d.ts): a one-file script needs no import.

/**
 * `$` and the helpers zx gives a script: run a shell line with `` $`...` ``, plus cd, within, sleep,
 * echo, question, retry, spinner, glob, which, tmpdir/tmpfile, minimist/argv, dotenv, chalk, ps,
 * kill and the merged `fs`.
 *
 * Differences from zx that matter: a template is one line handed to the platform shell
 * (`/bin/sh -c`, or `cmd /C` on Windows) whatever `$.shell` says; `.pipe()` buffers the left side
 * instead of streaming; `within` restores its defaults when its callback's promise settles (there is
 * no AsyncLocalStorage); no `YAML`, no `fetch` export (fetch is a plain global).
 */
declare module "xmas:shell" {
    /**
     * zx's Duration: milliseconds as a number, or a string such as `"500ms"`, `"1.5s"`, `"2m"`, `"1h"`.
     * A string without a unit is milliseconds.
     */
    export type Duration = number | `${number}` | `${number}${"ms" | "s" | "m" | "h"}`;

    /**
     * What a command may be given as its standard input. A string or `ProcessOutput` (its stdout) is
     * written as UTF-8, bytes as they are; any other value is `String()`ed. A `ProcessPromise` throws
     * a TypeError ("await the command first").
     */
    export type ProcessInput = string | Uint8Array | ProcessOutput;

    /** The settings a `$` preset carries; `$({...})` makes a new `$` with these merged over its own. */
    export interface Options {
        /** Directory the command runs in; `null` (the default) is the process's own working directory. */
        cwd?: string | null;
        /**
         * The command's whole environment: it replaces `process.env` rather than adding to it, so
         * spread `process.env` in to keep it (`{ ...process.env, FOO: '1' }`). Defaults to
         * `process.env` itself. `undefined` drops a key; other values become strings.
         */
        env?: Record<string, string | undefined>;
        /** Print each line before it runs and its output after it finishes. Default `true`. */
        verbose?: boolean;
        /** Print nothing, whatever `verbose` says. Default `false`. */
        quiet?: boolean;
        /** A non-zero exit resolves with the output instead of rejecting. Default `false`. */
        nothrow?: boolean;
        /**
         * Kill the command after this many milliseconds and reject with a ProcessError.
         *
         * Only a number works here: a string duration in a preset is not converted and is silently
         * ignored (`ProcessPromise.timeout()` does accept strings).
         */
        timeout?: number;
        /** Text put before every line (e.g. `'set -e; '`). Default `""`. */
        prefix?: string;
        /** Text put after every line. Default `""`. */
        postfix?: string;
        /** Put `<cwd>/node_modules/.bin` first on PATH. Default `true`. */
        preferLocal?: boolean;
        /** Default standard input for every command of this preset. */
        input?: ProcessInput;
        /** Abort signal that terminates the running command when aborted. */
        signal?: AbortSignal;
        /** How interpolated values are quoted. Default: {@link quote}. */
        quote?: (value: unknown) => string;
        /**
         * Recorded and readable back, but changes nothing: the host always runs `sh -c` (or `cmd /C`
         * on Windows).
         */
        shell?: string;
        /** Accepted and ignored. */
        halt?: boolean;
    }

    /** A piece `$.raw()` made: put into the line as written, without quoting. */
    export interface RawValue {
        readonly text: string;
    }

        /**
         * `$`: a tagged template that runs one shell line, and a preset at the same time.
         *
         * Interpolated values are quoted for the shell (each array item is quoted individually and
         * joined with spaces); a `ProcessOutput` contributes its stdout minus the trailing newline.
         */
        export interface Shell {
            /** Run the line. Nothing starts until the returned ProcessPromise is awaited or `.then`ed. */
            (pieces: TemplateStringsArray, ...values: unknown[]): ProcessPromise;
            /** A new `$` with these settings over this one's; this one is unchanged. */
            (options: Options): Shell;
            /**
             * The same line, run to its end before this returns. Blocks the realm thread (timers, servers
             * and other tasks stop for the length of the command). `timeout` is not applied.
             */
            sync(pieces: TemplateStringsArray, ...values: unknown[]): ProcessOutput;
            /** Put `value` into the line unquoted. */
            raw(value: unknown): RawValue;

            cwd: string | null;
            env: Record<string, string | undefined>;
            verbose: boolean;
            quiet: boolean;
            nothrow: boolean;
            /** Milliseconds; see {@link Options.timeout}. */
            timeout: number | undefined;
            prefix: string;
            postfix: string;
            preferLocal: boolean;
            /** Accepted and ignored. */
            halt: boolean;
            input: ProcessInput | undefined;
            signal: AbortSignal | undefined;
            quote: (value: unknown) => string;
        /** Recorded only: the platform shell runs every line regardless. */
        shell: string;

        ProcessOutput: typeof ProcessOutput;
        ProcessError: typeof ProcessError;
        ProcessPromise: typeof ProcessPromise;
        versions: { xmas: string };
    }

    /** Run a shell line: `` await $`git status` ``. See {@link Shell}. */
    export var $: Shell;

    /** What a finished command answered. */
    export class ProcessOutput {
        constructor(stdout: string, stderr: string, exitCode: number | null, signal: number | null);
        /** Everything the command wrote to stdout, decoded as UTF-8. */
        stdout: string;
        /** Everything the command wrote to stderr, decoded as UTF-8. */
        stderr: string;
        /** The exit code; `null` when the command was ended by a signal. */
        exitCode: number | null;
        /** The number of the signal that ended the command (not its name, unlike zx); `null` otherwise. Always `null` on Windows. */
        signal: number | null;
        /** `exitCode === 0`. */
        readonly ok: boolean;
        /** stderr, or stdout when stderr is empty. */
        readonly message: string;
        /** stdout. */
        toString(): string;
        /** Split stdout into lines (dropping a trailing empty line after a final delimiter). */
        lines(delimiter?: string | RegExp): string[];
        /** Parse stdout as JSON. */
        json<T = unknown>(): T;
        /** Decode stdout using the given encoding (defaults to stdout as UTF-8). */
        text(encoding?: BufferEncoding): string;
    }

    /** Thrown (rejected with) when a command exits non-zero, is killed, or times out. */
    export class ProcessError extends Error {
        /**
         * @param reason replaces "exited with N" / "was killed by signal N" in the message.
         */
        constructor(
            command: string,
            output: { stdout: string; stderr: string; exitCode: number | null; signal: number | null },
            reason?: string,
        );
        name: "ProcessError";
        /** The line as it was given to the shell. */
        command: string;
        stdout: string;
        stderr: string;
        exitCode: number | null;
        signal: number | null;
        ok: false;
    }

    /**
     * A command not yet run: awaitable, and configurable until it is awaited. Each setter returns
     * the same object. The command starts on the first `then`/`catch`/`finally`.
     *
     * Not a real Promise subclass (`instanceof Promise` is false). Made by `$`; constructing one
     * directly is not supported.
     */
    export class ProcessPromise implements PromiseLike<ProcessOutput> {
        private constructor();
        /** Operating-system process id; reading it starts the command if it has not started yet. */
        readonly pid: number | undefined;
        /** Kill the running command (and its process group on Unix / tree on Windows). */
        kill(): boolean;
        /** Resolve with the output even on a non-zero exit. */
        nothrow(): this;
        /** Print nothing for this command. */
        quiet(): this;
        /** Kill it after this long and reject with a ProcessError ("timed out after Nms"). */
        timeout(ms: Duration): this;
        /** Run it in this directory. */
        cwd(directory: string): this;
        /** Run with exactly this environment, replacing `$.env` and `process.env`. */
        env(environment: Record<string, string | undefined>): this;
        /** Give it this standard input. */
        stdin(input: ProcessInput): this;
        /**
         * Feed this command's whole stdout to the next one as its input: `` $`a`.pipe`b` `` or
         * `` $`a`.pipe($`b`) ``. The left side runs to its end first; nothing streams.
         */
        pipe(destination: ProcessPromise): ProcessPromise;
        pipe(pieces: TemplateStringsArray, ...values: unknown[]): ProcessPromise;
        then<TResult1 = ProcessOutput, TResult2 = never>(
            onfulfilled?: ((value: ProcessOutput) => TResult1 | PromiseLike<TResult1>) | null,
            onrejected?: ((reason: unknown) => TResult2 | PromiseLike<TResult2>) | null,
        ): Promise<TResult1 | TResult2>;
        catch<TResult = never>(
            onrejected?: ((reason: unknown) => TResult | PromiseLike<TResult>) | null,
        ): Promise<ProcessOutput | TResult>;
        finally(onfinally?: (() => void) | null): Promise<ProcessOutput>;
    }

    /**
     * Change where the next commands run (sets `$.cwd`). A ProcessOutput is accepted, its trailing
     * newline trimmed. Calls `process.chdir` too only after {@link syncProcessCwd}.
     */
    export function cd(directory: string | ProcessOutput): void;

    /**
     * Run `callback`, then restore `$.cwd`, `$.env`, `$.verbose` and `$.quiet`. For an async callback
     * the restore happens when its promise settles; there is no async context, so other tasks running
     * meanwhile see the changed settings too.
     */
    export function within<T>(callback: () => T): T;

    /** Make `cd()` also call `process.chdir` (`false` turns it off again). */
    export function syncProcessCwd(enabled?: boolean): void;

    /** Wait this long. */
    export function sleep(ms: Duration): Promise<void>;

    /** Print with `console.log`, unwrapping ProcessOutput (stdout) and Error (message); a trailing newline is dropped. */
    export function echo(pieces: TemplateStringsArray, ...values: unknown[]): void;
    export function echo(...values: unknown[]): void;

    /** Everything on this process's standard input, read to its end, as text. */
    export function stdin(): Promise<string>;

    /** Options for {@link question}. */
    export interface QuestionOptions {
        /** Printed as a numbered list; the answer must be one of them or its number, and is asked again otherwise. */
        choices?: readonly unknown[];
    }

    /**
     * Print `query` and read one line from standard input. No raw mode, no key handling, no hidden
     * input: the terminal does the line editing. Resolves `null` at end of input.
     */
    export function question(query?: string, options?: QuestionOptions): Promise<string | null>;

    /**
     * Call `callback` up to `attempts` times until it does not throw; rejects with the last error.
     * `delay` is milliseconds between attempts (a number only).
     *
     * A function `delay` (such as `expBackoff()`) does not work: it is taken for the callback.
     */
    export function retry<T>(attempts: number, callback: () => T | PromiseLike<T>): Promise<T>;
    export function retry<T>(attempts: number, delay: number, callback: () => T | PromiseLike<T>): Promise<T>;

    /**
     * A delay generator: each call answers the next of 1000, 2000, 4000, ... ms, capped at 30000.
     * Takes no options (zx's max/rand are not supported). Note {@link retry} cannot take it as its delay.
     */
    export function expBackoff(): () => number;

    /**
     * Run `callback` while a spinner is meant to show on stderr; resolves with what the callback returns.
     *
     * In this build the spinner is never drawn: its terminal check calls a host function
     * (`__is_tty`) the runtime does not define, so the callback just runs.
     */
    export function spinner<T>(callback: () => T | PromiseLike<T>): Promise<T>;
    export function spinner<T>(message: string, callback: () => T | PromiseLike<T>): Promise<T>;

    /** Options for {@link glob}. */
    export interface GlobOptions {
        /** Where to match from; default `$.cwd`, else the process working directory. */
        cwd?: string;
        /** Answer absolute paths instead of paths relative to `cwd`. */
        absolute?: boolean;
    }

    /**
     * Paths matching the patterns: `*`, `**`, `?`, `[abc]` and `{a,b}`. A subset of globby: no
     * `!negation`, no `ignore`, no `dot` option. `node_modules` and `.git` are never entered, and the
     * walk stops after 20000 entries. Results are sorted.
     */
    export interface Glob {
        (patterns: string | readonly string[], options?: GlobOptions): Promise<string[]>;
        sync(patterns: string | readonly string[], options?: GlobOptions): string[];
    }

    /** See {@link Glob}. */
    export var glob: Glob;

    /** Options for {@link which}. */
    export interface WhichOptions {
        /** Answer `null` instead of throwing when not found. */
        nothrow?: boolean;
        /** `false` skips `node_modules/.bin` of `$.cwd`. */
        preferLocal?: boolean;
    }

    /** The full path of a program on PATH (with `node_modules/.bin` first); throws "not found: name". */
    export interface Which {
        (program: string, options: WhichOptions & { nothrow: true }): Promise<string | null>;
        (program: string, options?: WhichOptions): Promise<string>;
        sync(program: string, options: WhichOptions & { nothrow: true }): string | null;
        sync(program: string, options?: WhichOptions): string;
    }

    /** See {@link Which}. */
    export var which: Which;

    /**
     * This run's temporary directory (made on first use under `os.tmpdir()`), or a subdirectory of it
     * made from `names`. The answer ends with a `/`.
     */
    export function tmpdir(...names: string[]): string;

    /** Write a file (random name by default, empty by default) in the temporary directory; answers its path. */
    export function tmpfile(name?: string, data?: string | Uint8Array): string;

    /** Options for {@link minimist}: `default`, `unknown` and `stopEarly` are not supported. */
    export interface MinimistOptions {
        /** Names that are always flags. */
        boolean?: string | readonly string[];
        /** Names that always take a string value. */
        string?: string | readonly string[];
        /** Other names for an option; values are written under every alias. */
        alias?: Record<string, string | readonly string[]>;
    }

    /** What {@link minimist} answers: values are coerced to numbers and booleans where they look like them. */
    export interface ParsedArgs {
        /** Positional arguments, then everything after `--` (that part uncoerced). */
        _: unknown[];
        [name: string]: unknown;
    }

    /** minimist's rules: `--a b`, `--a=b`, `--flag`, `--no-flag`, `-abc`, `-n 5`, `--`. */
    export function minimist(args: readonly string[], options?: MinimistOptions): ParsedArgs;

    /** `process.argv.slice(2)` through {@link minimist}, parsed once at startup. */
    export var argv: ParsedArgs;

    /** dotenv text: `NAME=value` lines, `#` comments, `export ` prefixes and one pair of surrounding quotes. No `${}` expansion. */
    export interface Dotenv {
        parse(source: string | Buffer): Record<string, string>;
        /** Parse a file (default `.env`). */
        load(path?: string): Record<string, string>;
        /** Parse a file (default `.env`) and assign it into `process.env`. */
        config(path?: string): Record<string, string>;
    }

    export var dotenv: Dotenv;

    /**
     * A cut-down chalk: call it on a value to colour it, chain style names. Colour is on when
     * FORCE_COLOR is set (and not `0`), or NO_COLOR is unset and stdout is a TTY; decided once at
     * startup. No `ansi256`, no `bgHex`, no template tag, no `level` beyond 0/1.
     */
    export interface ChalkInstance {
        /** One value only (further arguments are ignored), `String()`ed and wrapped in the styles chosen. */
        (value: unknown): string;
        readonly reset: ChalkInstance;
        readonly bold: ChalkInstance;
        readonly dim: ChalkInstance;
        readonly italic: ChalkInstance;
        readonly underline: ChalkInstance;
        readonly inverse: ChalkInstance;
        readonly hidden: ChalkInstance;
        readonly strikethrough: ChalkInstance;
        readonly black: ChalkInstance;
        readonly red: ChalkInstance;
        readonly green: ChalkInstance;
        readonly yellow: ChalkInstance;
        readonly blue: ChalkInstance;
        readonly magenta: ChalkInstance;
        readonly cyan: ChalkInstance;
        readonly white: ChalkInstance;
        readonly gray: ChalkInstance;
        readonly grey: ChalkInstance;
        readonly blackBright: ChalkInstance;
        readonly redBright: ChalkInstance;
        readonly greenBright: ChalkInstance;
        readonly yellowBright: ChalkInstance;
        readonly blueBright: ChalkInstance;
        readonly magentaBright: ChalkInstance;
        readonly cyanBright: ChalkInstance;
        readonly whiteBright: ChalkInstance;
        readonly bgBlack: ChalkInstance;
        readonly bgRed: ChalkInstance;
        readonly bgGreen: ChalkInstance;
        readonly bgYellow: ChalkInstance;
        readonly bgBlue: ChalkInstance;
        readonly bgMagenta: ChalkInstance;
        readonly bgCyan: ChalkInstance;
        readonly bgWhite: ChalkInstance;
        /** 24-bit foreground. */
        readonly rgb: (red: number, green: number, blue: number) => ChalkInstance;
        /** 24-bit background. */
        readonly bgRgb: (red: number, green: number, blue: number) => ChalkInstance;
        /** 24-bit foreground from `#rgb` or `#rrggbb`. */
        readonly hex: (color: string) => ChalkInstance;
        /** 0 (no colour) or 1 (colour). */
        readonly level: 0 | 1;
    }

    export var chalk: ChalkInstance;

    /** One process, as `ps -Ao pid,ppid,comm` lists it. */
    export interface PsEntry {
        pid: number;
        ppid: number;
        command: string;
    }

    /** Process listing through the platform's own `ps` (so not on Windows, where both answer `[]`). */
    export interface Ps {
        /** Every process, or those whose command contains `command`. */
        lookup(options?: { command?: string }): Promise<PsEntry[]>;
        /** The children of `pid` (all descendants with `recursive: true`). */
        tree(options: { pid: number | string; recursive?: boolean }): Promise<PsEntry[]>;
    }

    export var ps: Ps;

    /**
     * Signal a process by running `kill -SIGNAL pid` (default `KILL`), or `taskkill /F /PID` on
     * Windows, where `signal` is ignored. Rejects with a ProcessError if that command fails.
     */
    export function kill(pid: number | string, signal?: string): Promise<void>;

    type FsModule = typeof import("node:fs");
    type FsPromisesModule = typeof import("node:fs/promises");

    /**
     * The shell's `fs`: the synchronous half of node:fs and the whole of node:fs/promises merged into
     * one object, so `fs.readFile` is the promise one and `fs.readFileSync` the sync one, plus fs-extra's
     * JSON and ensureDir helpers. Not the node:fs module object: there is no `promises`, `watch`,
     * `Stats`, `Dirent`, `Dir`, and no callback forms.
     */
    export interface ShellFs
        extends Pick<
                FsModule,
                | "accessSync"
                | "appendFileSync"
                | "chmodSync"
                | "closeSync"
                | "copyFileSync"
                | "createReadStream"
                | "createWriteStream"
                | "existsSync"
                | "fstatSync"
                | "linkSync"
                | "lstatSync"
                | "mkdirSync"
                | "mkdtempSync"
                | "openSync"
                | "readFileSync"
                | "readSync"
                | "readdirSync"
                | "readlinkSync"
                | "realpathSync"
                | "renameSync"
                | "rmSync"
                | "rmdirSync"
                | "statSync"
                | "symlinkSync"
                | "truncateSync"
                | "unlinkSync"
                | "utimesSync"
                | "writeFileSync"
                | "writeSync"
            >,
            Omit<FsPromisesModule, "default"> {
        /** Flush a descriptor's data and metadata to disk. */
        fsyncSync(fd: number): void;
        /** Flush a descriptor's data to disk. */
        fdatasyncSync(fd: number): void;
        /** Cut or extend the file behind a descriptor to `length` bytes (default 0). */
        ftruncateSync(fd: number, length?: number): void;
        /** The FileHandle class `fs.open()` answers with. */
        FileHandle: abstract new (...args: never[]) => import("node:fs/promises").FileHandle;
        /** Read and `JSON.parse` a file. */
        readJson(path: string): Promise<unknown>;
        readJsonSync(path: string): unknown;
        /** `JSON.stringify(value, null, spaces ?? 2)` plus a newline, written to `path`. */
        writeJson(path: string, value: unknown, options?: { spaces?: number }): Promise<void>;
        writeJsonSync(path: string, value: unknown, options?: { spaces?: number }): void;
        /** `mkdir -p`. */
        ensureDir(path: string): Promise<void>;
        ensureDirSync(path: string): void;
    }

    /** See {@link ShellFs}. */
    export var fs: ShellFs;

    /** The node:os object (the same one the `os` global was before this module replaced it), which also carries `devNull`. */
    export var os: typeof import("node:os") & { readonly devNull: string };

    /** The node:path module object. */
    export var path: typeof import("node:path");

    /** Quote a value as one word for the platform shell: single quotes on unix, `"..."` for cmd on Windows. */
    export function quote(value: unknown): string;

    /** Quote a value as one PowerShell word (`'...'`, `'` doubled). */
    export function quotePowerShell(value: unknown): string;

    /**
     * Set `$.shell = 'bash'` and `$.quote = quote`. The line is still run by `sh -c` (cmd on
     * Windows): the shell setting is recorded, not used.
     */
    export function useBash(): void;

    /**
     * Set `$.shell` to `'powershell'` (Windows) or `'pwsh'` and `$.quote = quotePowerShell`. The line is
     * still run by `sh -c` / `cmd /C`, so only the quoting changes — which then does not match the
     * shell that actually runs it.
     */
    export function usePowerShell(): void;

    /** Set `$.shell = 'pwsh'` and `$.quote = quotePowerShell`; same caveat as {@link usePowerShell}. */
    export function usePwsh(): void;

    /** `{ xmas: "<runtime version>" }`. */
    export var versions: { xmas: string };
}
