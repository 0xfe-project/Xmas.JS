// The global console (runtime/js/console.js), and InternalError, a QuickJS engine global.

/**
 * The console object Xmas.JS installs. It has exactly these eleven methods: no `table`, `group`,
 * `count`, `timeLog` or `Console` class.
 *
 * Arguments are formatted with `util.format` (so `%s`, `%d`, `%o` work and objects are
 * inspected). As in Node, each call writes exactly the formatted text and a newline, with no
 * level prefix: `console.log('x')` writes `x\n`. `log`, `info`, `debug`, `dir` and `timeEnd` go
 * to stdout; `warn`, `error`, `trace` and failed `assert`s go to stderr.
 */
interface Console {
    /** Prints the formatted arguments on stdout. */
    log(...data: unknown[]): void;
    /** Prints the formatted arguments on stdout; same output as `log`. */
    info(...data: unknown[]): void;
    /** Prints the formatted arguments; same output as `log`. */
    debug(...data: unknown[]): void;
    /** Prints the formatted arguments on stderr. */
    warn(...data: unknown[]): void;
    /** Prints the formatted arguments on stderr. */
    error(...data: unknown[]): void;
    /** Prints `Trace: <message>` and the current stack on stderr. */
    trace(...data: unknown[]): void;
    /** Prints `util.inspect(item, options)` on stdout. */
    dir(item?: unknown, options?: ConsoleDirOptions): void;
    /** Prints `Assertion failed[: message]` on stderr when `condition` is falsy. Never throws. */
    assert(condition?: unknown, ...data: unknown[]): void;
    /** Does nothing in Xmas.JS. */
    clear(): void;
    /** Starts a timer under `label` (default `"undefined"`, as `String(label)`). */
    time(label?: string): void;
    /** Prints `<label>: <ms>ms` for a timer started with `time` and removes it; warns if unknown. */
    timeEnd(label?: string): void;
}

/** Options `console.dir` hands to `util.inspect`. */
interface ConsoleDirOptions {
    depth?: number | null;
    colors?: boolean;
    showHidden?: boolean;
    [option: string]: unknown;
}

declare var console: Console;

/**
 * QuickJS's own error class, thrown by the engine for internal limits such as
 * "stack overflow" or "out of memory". A subclass of `Error`.
 */
interface InternalError extends Error {}

interface InternalErrorConstructor extends ErrorConstructor {
    new (message?: string, options?: ErrorOptions): InternalError;
    (message?: string, options?: ErrorOptions): InternalError;
    readonly prototype: InternalError;
}

declare var InternalError: InternalErrorConstructor;
