// xmas:sqlite — runtime/js/sqlite.js over rusqlite (src/modules/sqlite.rs).

/**
 * A synchronous SQLite interface modelled on `bun:sqlite`: Database, Statement, transactions and
 * parameter binding. SQLite itself is compiled in (no system library).
 *
 * Exists only in builds with the `sqlite` cargo feature, which is on by default.
 *
 * Values come back as: `null`, `number` (integers within ±2^53 and reals), `string`, `Uint8Array`
 * (blobs), and integers beyond 2^53 as `number` (precision lost) or, with `safeIntegers`, `bigint`.
 */
declare module "xmas:sqlite" {
    /** A value a parameter may be bound to. Booleans bind as 1/0, `undefined` and non-finite numbers as NULL. */
    export type SQLQueryBinding = string | number | bigint | boolean | null | undefined | ArrayBuffer | ArrayBufferView;

    /**
     * Parameters: positional values, one array of them, or one object of named values. A named key
     * may be written with or without its `:`/`@`/`$` prefix.
     */
    export type SQLQueryBindings =
        | SQLQueryBinding[]
        | [readonly SQLQueryBinding[]]
        | [Record<string, SQLQueryBinding>];

    /** A value as it comes out of a row. */
    export type SQLValue = string | number | bigint | Uint8Array | null;

    /** What `run()` answers. */
    export interface Changes {
        /** Rows changed by the statement (SQLite's `changes()`). */
        changes: number;
        /** `last_insert_rowid()`: a number, or a bigint when it is beyond 2^53 and `safeIntegers` is on. */
        lastInsertRowid: number | bigint;
    }

    /** Options of `new Database()`. */
    export interface DatabaseOptions {
        /** Open read-only. */
        readonly?: boolean;
        /** `false` opens read-write without creating the file; any other value creates it if missing. */
        create?: boolean;
        /** Accepted; read-write is the default anyway when not `readonly`. */
        readwrite?: boolean;
        /** Integers beyond 2^53 come back as `bigint` instead of a rounded `number`. Smaller integers are always numbers. */
        safeIntegers?: boolean;
        /** Accepted and ignored (bun:sqlite compatibility). */
        strict?: boolean;
    }

    /** The open flags `new Database(name, flags)` understands. */
    export var constants: {
        readonly SQLITE_OPEN_READONLY: 1;
        readonly SQLITE_OPEN_READWRITE: 2;
        readonly SQLITE_OPEN_CREATE: 4;
    };

    /** An error from SQLite or from this module (closed database, finalized statement, bad binding). */
    export class SQLiteError extends Error {
        constructor(message: string, code?: string);
        name: "SQLiteError";
        /** `SQLITE_BUSY`, `SQLITE_CONSTRAINT`, ... when the message names one; otherwise `undefined`. */
        code: string | undefined;
    }

    /** A transaction function made by `db.transaction(fn)`. */
    export interface Transaction<A extends unknown[], R> {
        /** Run `fn` inside `BEGIN`/`COMMIT` (a SAVEPOINT when already inside one); `ROLLBACK` when it throws. */
        (...args: A): R;
        deferred(...args: A): R;
        immediate(...args: A): R;
        exclusive(...args: A): R;
    }

    /**
     * A database connection. Every call is synchronous and runs on the realm thread.
     */
    export class Database implements Disposable {
        /**
         * @param filename a path, or `":memory:"` (the default).
         * @param options an option bag, or a bit mask of {@link constants}.
         */
        constructor(filename?: string, options?: DatabaseOptions | number);
        /** The name it was opened with. */
        filename: string;
        /** Whether a `transaction()` function is running (statements written as `BEGIN` by hand are not seen). */
        readonly inTransaction: boolean;
        /** The connection's internal id; 0 once closed. */
        readonly handle: number;
        /** A prepared statement, cached by its SQL text: the same text answers the same Statement. */
        query<T = Record<string, SQLValue>, P extends SQLQueryBindings = SQLQueryBindings>(sql: string): Statement<T, P>;
        /**
         * A new, uncached prepared statement. Extra arguments are accepted and ignored: nothing is
         * bound until the statement is run.
         */
        prepare<T = Record<string, SQLValue>, P extends SQLQueryBindings = SQLQueryBindings>(
            sql: string,
            ...ignored: unknown[]
        ): Statement<T, P>;
        /** Run one statement with these parameters. */
        run(sql: string, ...bindings: SQLQueryBindings): Changes;
        /** With no parameters, run any number of `;`-separated statements and answer `undefined`; with parameters, same as `run`. */
        exec(sql: string): void;
        exec(sql: string, ...bindings: SQLQueryBindings): Changes;
        /** Wrap `fn` in a transaction. */
        transaction<A extends unknown[], R>(fn: (this: Database, ...args: A) => R): Transaction<A, R>;
        /** Close the connection and drop the statement cache. Closing twice is fine; later calls throw SQLiteError. */
        close(): void;
        [Symbol.dispose](): void;
    }

    /**
     * A prepared statement. Every run prepares again through the connection's statement cache, so a
     * statement is cheap to keep but carries no cursor: `iterate()` reads all rows first.
     */
    export class Statement<T = Record<string, SQLValue>, P extends SQLQueryBindings = SQLQueryBindings>
        implements Iterable<T>
    {
        private constructor();
        /** The statement itself (bun:sqlite compatibility). */
        readonly native: this;
        /** The result column names. */
        readonly columnNames: string[];
        /** The number of `?`, `:name`, `@name` and `$name` placeholders, counted in the SQL text. */
        readonly paramsCount: number;
        /** Every row, as objects keyed by column name. */
        all(...bindings: P): T[];
        /** The first row, or `null`. */
        get(...bindings: P): T | null;
        /** Every row, as arrays of values. */
        values(...bindings: P): SQLValue[][];
        /** Run it for its effect. */
        run(...bindings: P): Changes;
        /** The rows one by one (all are read before the first is yielded). */
        iterate(...bindings: P): Generator<T, void, undefined>;
        [Symbol.iterator](): Generator<T, void, undefined>;
        /** Make rows instances of `Class` (their prototype is set; the constructor is not called). */
        as<C>(Class: abstract new (...args: never[]) => C): Statement<C, P>;
        /** Mark it finished: later runs throw SQLiteError. */
        finalize(): void;
        /** The SQL text. */
        toString(): string;
    }

    /** The Database class. */
    export default Database;
}
