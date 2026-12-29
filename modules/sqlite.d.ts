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

/**
 * Node 24-compatible `node:sqlite` module (`DatabaseSync`, `StatementSync`, `constants`).
 *
 * Prefix-only (never exposed as bare `"sqlite"` or `"bun:sqlite"`), and exists only in builds
 * with the `sqlite` cargo feature (on by default; omitted in `small-embed`).
 */
declare module "node:sqlite" {
    /** A value that may be bound to a SQLite parameter. */
    export type SQLInputValue =
        | null
        | number
        | bigint
        | string
        | boolean
        | undefined
        | ArrayBuffer
        | ArrayBufferView;

    /** A value returned from a SQLite column. */
    export type SQLOutputValue = null | number | bigint | string | Uint8Array;

    /** Alias for supported bound values. */
    export type SupportedValueType = SQLInputValue;

    /** What `StatementSync.run()` returns. */
    export interface StatementResultingChanges {
        /** Number of rows modified, inserted, or deleted. */
        changes: number | bigint;
        /** Rowid of the most recent successful INSERT. */
        lastInsertRowid: number | bigint;
    }

    /** Options accepted by `new DatabaseSync(location, options?)`. */
    export interface DatabaseSyncOptions {
        /** Whether to open the database immediately in the constructor (default `true`). */
        open?: boolean;
        /** Open the database in read-only mode (default `false`). */
        readOnly?: boolean;
        /** Return SQLite integers, `changes`, and `lastInsertRowid` as `bigint` (default `false`). */
        readBigInts?: boolean;
        /** Enable foreign key constraints via `PRAGMA foreign_keys` (default `true`). */
        enableForeignKeyConstraints?: boolean;
        /** Allow binding named parameters without their `:`, `$`, or `@` prefix (default `true`). */
        allowBareNamedParameters?: boolean;
        /** Ignore unknown named parameter keys instead of throwing (default `false`). */
        allowUnknownNamedParameters?: boolean;
        /** Return rows as arrays instead of null-prototype objects (default `false`). */
        returnArrays?: boolean;
        /** Busy timeout in milliseconds (`PRAGMA busy_timeout`). */
        timeout?: number;
    }

    /** Constants exported by `node:sqlite` (aligned with Node 24). */
    export const constants: {
        readonly SQLITE_CHANGESET_OMIT: 0;
        readonly SQLITE_CHANGESET_REPLACE: 1;
        readonly SQLITE_CHANGESET_ABORT: 2;
        readonly SQLITE_CHANGESET_DATA: 1;
        readonly SQLITE_CHANGESET_NOTFOUND: 2;
        readonly SQLITE_CHANGESET_CONFLICT: 3;
        readonly SQLITE_CHANGESET_CONSTRAINT: 4;
        readonly SQLITE_CHANGESET_FOREIGN_KEY: 5;
        readonly SQLITE_OK: 0;
        readonly SQLITE_DENY: 1;
        readonly SQLITE_IGNORE: 2;
        readonly SQLITE_CREATE_INDEX: 1;
        readonly SQLITE_CREATE_TABLE: 2;
        readonly SQLITE_CREATE_TEMP_INDEX: 3;
        readonly SQLITE_CREATE_TEMP_TABLE: 4;
        readonly SQLITE_CREATE_TEMP_TRIGGER: 5;
        readonly SQLITE_CREATE_TEMP_VIEW: 6;
        readonly SQLITE_CREATE_TRIGGER: 7;
        readonly SQLITE_CREATE_VIEW: 8;
        readonly SQLITE_DELETE: 9;
        readonly SQLITE_DROP_INDEX: 10;
        readonly SQLITE_DROP_TABLE: 11;
        readonly SQLITE_DROP_TEMP_INDEX: 12;
        readonly SQLITE_DROP_TEMP_TABLE: 13;
        readonly SQLITE_DROP_TEMP_TRIGGER: 14;
        readonly SQLITE_DROP_TEMP_VIEW: 15;
        readonly SQLITE_DROP_TRIGGER: 16;
        readonly SQLITE_DROP_VIEW: 17;
        readonly SQLITE_INSERT: 18;
        readonly SQLITE_PRAGMA: 19;
        readonly SQLITE_READ: 20;
        readonly SQLITE_SELECT: 21;
        readonly SQLITE_TRANSACTION: 22;
        readonly SQLITE_UPDATE: 23;
        readonly SQLITE_ATTACH: 24;
        readonly SQLITE_DETACH: 25;
        readonly SQLITE_ALTER_TABLE: 26;
        readonly SQLITE_REINDEX: 27;
        readonly SQLITE_ANALYZE: 28;
        readonly SQLITE_CREATE_VTABLE: 29;
        readonly SQLITE_DROP_VTABLE: 30;
        readonly SQLITE_FUNCTION: 31;
        readonly SQLITE_SAVEPOINT: 32;
        readonly SQLITE_COPY: 0;
        readonly SQLITE_RECURSIVE: 33;
    };

    /** A synchronous SQLite prepared statement. Cannot be constructed directly. */
    export class StatementSync {
        private constructor();
        /** The SQL text passed to `db.prepare()`. */
        readonly sourceSQL: string;
        /** Return all matching rows (null-prototype objects by default, or arrays if `setReturnArrays(true)`). */
        all(...parameters: SQLInputValue[] | [Record<string, SQLInputValue>, ...SQLInputValue[]]): Record<string, SQLOutputValue>[] | SQLOutputValue[][];
        /** Return the first matching row, or `undefined` if no row matched. */
        get(...parameters: SQLInputValue[] | [Record<string, SQLInputValue>, ...SQLInputValue[]]): Record<string, SQLOutputValue> | SQLOutputValue[] | undefined;
        /** Execute the statement and return `{ changes, lastInsertRowid }`. */
        run(...parameters: SQLInputValue[] | [Record<string, SQLInputValue>, ...SQLInputValue[]]): StatementResultingChanges;
        /** Iterate over matching rows. */
        iterate(...parameters: SQLInputValue[] | [Record<string, SQLInputValue>, ...SQLInputValue[]]): IterableIterator<Record<string, SQLOutputValue> | SQLOutputValue[]>;
        /** Toggle reading SQLite integers, `changes`, and `lastInsertRowid` as `bigint`. */
        setReadBigInts(enabled: boolean): void;
        /** Toggle matching bare named parameter keys against `:name`, `$name`, or `@name`. */
        setAllowBareNamedParameters(enabled: boolean): void;
        /** Toggle ignoring unknown named parameter keys. */
        setAllowUnknownNamedParameters(enabled: boolean): void;
        /** Toggle returning rows as arrays instead of null-prototype objects. */
        setReturnArrays(enabled: boolean): void;
    }

    /** A synchronous SQLite database connection (Node 24 `DatabaseSync`). */
    export class DatabaseSync implements Disposable {
        /**
         * @param location `":memory:"`, a file path, a `file:` URI string, a `file:` `URL`, or a `Buffer`/`Uint8Array`.
         */
        constructor(location: string | URL | ArrayBufferView, options?: DatabaseSyncOptions);
        /** Whether the connection is currently open. */
        readonly isOpen: boolean;
        /** Open the connection (throws `ERR_INVALID_STATE` if already open). */
        open(): void;
        /** Close the connection (throws `ERR_INVALID_STATE` if not open). */
        close(): void;
        /** Execute one or more SQL statements without returning rows. */
        exec(sql: string): void;
        /** Compile a SQL statement into a reusable `StatementSync`. */
        prepare(sql: string): StatementSync;
        /** Path of the database file for `dbName` (default `"main"`), or `null` for in-memory databases. */
        location(dbName?: string): string | null;
        /** Close the connection if open. */
        [Symbol.dispose](): void;
    }

    /** A plain object holding `DatabaseSync`, `StatementSync`, and `constants`. */
    const sqlite: Omit<typeof import("node:sqlite"), "default">;
    export default sqlite;
}
