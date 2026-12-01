// node:fs and node:fs/promises, as runtime/js/fs.js builds them.
//
// Shape of the runtime's fs:
// - node:fs/promises holds the promise API (a subset of Node's: no utimes, truncate, chown, ...).
// - node:fs has the *same* promise functions under the same names; for the names Node also has a
//   callback form for (readFile, writeFile, stat, ...), passing a function as the last argument
//   switches to the callback form. exists, cp, link and opendir are promise-only.
// - The synchronous family is a subset of Node's (see the *Sync exports).
// - Paths are a string or a file: URL (its pathname is used); Buffer paths are not supported.

declare module "node:fs/promises" {
    import type { Stats, Dirent, Dir, PathLike, BufferEncoding, FsConstants, WriteData } from "node:fs";

    /** Encoding argument accepted by the read calls: a name, or `{ encoding }`. */
    export type EncodingOption = BufferEncoding | { encoding: BufferEncoding };
    /** Options that ask for bytes back: nothing, `null`, or `{ encoding: null }`. */
    export type BufferOption = null | undefined | { encoding?: null | undefined };

    /**
     * The object `open()` resolves with. Every method runs the synchronous call underneath, so it
     * blocks the realm thread for the duration of the read or write.
     */
    export interface FileHandle {
        /** The descriptor; -1 once closed. */
        readonly fd: number;
        /**
         * Reads into `buffer` at `offset`. `length` defaults to the rest of the buffer; a `position`
         * of `null`/`-1` reads from the current file position.
         */
        read<T extends ArrayBufferView>(buffer: T, offset?: number, length?: number | null, position?: number | bigint | null): Promise<{ bytesRead: number; buffer: T }>;
        /** Writes like `fs.writeSync(fd, ...)`. */
        write<T extends ArrayBufferView>(buffer: T, offset?: number, length?: number, position?: number | null): Promise<{ bytesWritten: number; buffer: T }>;
        write(data: string, position?: number | null, encoding?: BufferEncoding): Promise<{ bytesWritten: number; buffer: string }>;
        /** Reads from the current position to the end of the file. */
        readFile(options?: BufferOption): Promise<Buffer>;
        readFile(options: EncodingOption): Promise<string>;
        /** Writes at the current position (the file is not truncated first). */
        writeFile(data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): Promise<void>;
        /** Same as `writeFile`: writes at the current position. */
        appendFile(data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): Promise<void>;
        stat(): Promise<Stats>;
        /** fsync(2). */
        sync(): Promise<void>;
        /** fdatasync(2). */
        datasync(): Promise<void>;
        truncate(length?: number): Promise<void>;
        /** Closes the descriptor; a second close does nothing. */
        close(): Promise<void>;
        [Symbol.asyncDispose](): Promise<void>;
    }

    /** Reads a whole file: a Buffer, or text when an encoding is given. */
    export function readFile(path: PathLike, options?: BufferOption): Promise<Buffer>;
    export function readFile(path: PathLike, options: EncodingOption): Promise<string>;
    export function readFile(path: PathLike, options?: BufferOption | EncodingOption): Promise<string | Buffer>;
    /**
     * Writes a whole file, creating or truncating it. A string is always written as UTF-8: the
     * `encoding` option is accepted and ignored.
     */
    export function writeFile(path: PathLike, data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): Promise<void>;
    /** Appends to a file, creating it. A string is always written as UTF-8 (`encoding` is ignored). */
    export function appendFile(path: PathLike, data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): Promise<void>;
    /** Creates a directory. Only `recursive` is read; a mode is ignored. Resolves with nothing. */
    export function mkdir(path: PathLike, options?: number | string | { recursive?: boolean; mode?: number | string }): Promise<void>;
    /** Removes a file or directory tree. `recursive` and `force` are read; retry options are ignored. */
    export function rm(path: PathLike, options?: { recursive?: boolean; force?: boolean }): Promise<void>;
    /** Removes a file. */
    export function unlink(path: PathLike): Promise<void>;
    /** Removes a directory; `recursive` removes its contents too. */
    export function rmdir(path: PathLike, options?: { recursive?: boolean }): Promise<void>;
    export function rename(oldPath: PathLike, newPath: PathLike): Promise<void>;
    /** Copies a file. Copy-mode flags are not taken: an existing target is overwritten. */
    export function copyFile(src: PathLike, dest: PathLike): Promise<void>;
    /** Resolves symlinks and `..`; options (encoding) are not taken. */
    export function realpath(path: PathLike): Promise<string>;
    /** Lists a directory. Only `withFileTypes` is read (`recursive` and `encoding` are ignored). */
    export function readdir(path: PathLike, options?: null | BufferEncoding | { withFileTypes?: false }): Promise<string[]>;
    export function readdir(path: PathLike, options: { withFileTypes: true }): Promise<Dirent[]>;
    export function stat(path: PathLike): Promise<Stats>;
    export function lstat(path: PathLike): Promise<Stats>;
    /** Not Node's: resolves `true` when `stat` succeeds, `false` otherwise. */
    export function exists(path: PathLike): Promise<boolean>;
    /** Creates a directory named `prefix` plus six random characters and resolves with its path. */
    export function mkdtemp(prefix: string): Promise<string>;
    /** chmod(2); a string mode is read as octal. */
    export function chmod(path: PathLike, mode: number | string): Promise<void>;
    /** Resolves when `path` can be stat'ed. The mode is ignored: only existence is checked. */
    export function access(path: PathLike, mode?: number): Promise<void>;
    /** Opens a file. `flags` is a Node flag string ('r', 'w', 'a', 'r+', ...). */
    export function open(path: PathLike, flags?: string, mode?: number | string): Promise<FileHandle>;
    /** Creates a symlink at `path` pointing at `target`. The `type` argument is not taken. */
    export function symlink(target: PathLike, path: PathLike): Promise<void>;
    export function readlink(path: PathLike): Promise<string>;
    /** Creates a hard link. */
    export function link(existingPath: PathLike, newPath: PathLike): Promise<void>;
    /**
     * Copies a file or a directory tree. Options are accepted and ignored: an existing target is
     * always overwritten and symlinks are copied as links, never followed.
     */
    export function cp(source: PathLike, destination: PathLike, options?: object): Promise<void>;
    /** Opens a directory for iteration. The entries are read once, on the first `read()`. */
    export function opendir(path: PathLike): Promise<Dir>;
    /** File-mode and access constants (see `fs.constants`). */
    export const constants: FsConstants;

    const promises: typeof import("node:fs/promises") & {
        /** The FileHandle constructor; not exported by name from this module. */
        readonly FileHandle: new (fd: number) => FileHandle;
    };
    export default promises;
}

declare module "fs/promises" {
    export * from "node:fs/promises";
    export { default } from "node:fs/promises";
}

declare module "node:fs" {
    import { EventEmitter } from "node:events";
    import type { Readable, Writable } from "node:stream";
    import type * as fsp from "node:fs/promises";

    /** A path: a string, or a `file:` URL whose pathname is used. */
    export type PathLike = string | URL;
    /** The encodings Buffer accepts (the global `BufferEncoding`). */
    export type BufferEncoding = globalThis.BufferEncoding;
    /** Data the write calls take. */
    export type WriteData = string | ArrayBufferView | ArrayBuffer;
    /** The error a failed call reports: the host's text, with Node's code (`'ENOENT'`, ...) copied onto `code`. */
    export interface ErrnoException extends Error {
        code?: string;
    }
    /** Node-style completion callback. */
    export type Callback<T> = (error: ErrnoException | null, value: T) => void;
    export type NoResultCallback = (error: ErrnoException | null) => void;

    /**
     * The constants Xmas.JS publishes. The `O_*` flags are libc's and exist on unix only; on
     * Windows the table holds just the access bits, the `S_IF*` bits and `COPYFILE_EXCL`.
     */
    export interface FsConstants {
        F_OK: number;
        R_OK: number;
        W_OK: number;
        X_OK: number;
        O_RDONLY: number;
        O_WRONLY: number;
        O_RDWR: number;
        O_CREAT: number;
        O_EXCL: number;
        O_TRUNC: number;
        O_APPEND: number;
        O_NOFOLLOW: number;
        O_DIRECTORY: number;
        S_IFMT: number;
        S_IFREG: number;
        S_IFDIR: number;
        S_IFLNK: number;
        COPYFILE_EXCL: number;
    }

    /** File information, as `stat`/`lstat`/`fstat` report it. Times are milliseconds and Dates. */
    export class Stats {
        private constructor();
        dev: number;
        ino: number;
        mode: number;
        nlink: number;
        uid: number;
        gid: number;
        rdev: number;
        size: number;
        blksize: number;
        blocks: number;
        atimeMs: number;
        mtimeMs: number;
        ctimeMs: number;
        birthtimeMs: number;
        atime: Date;
        mtime: Date;
        ctime: Date;
        birthtime: Date;
        isFile(): boolean;
        isDirectory(): boolean;
        isSymbolicLink(): boolean;
        isFIFO(): boolean;
        isSocket(): boolean;
        isCharacterDevice(): boolean;
        isBlockDevice(): boolean;
    }

    /**
     * A directory entry from `readdir({ withFileTypes: true })`. Only file / directory / symlink
     * are known: isFIFO, isSocket, isCharacterDevice and isBlockDevice always return false.
     */
    export class Dirent {
        private constructor();
        name: string;
        /** The directory that was read. */
        parentPath: string;
        /** Same as `parentPath`. */
        path: string;
        isFile(): boolean;
        isDirectory(): boolean;
        isSymbolicLink(): boolean;
        isFIFO(): boolean;
        isSocket(): boolean;
        isCharacterDevice(): boolean;
        isBlockDevice(): boolean;
    }

    /**
     * What `opendir` resolves with. The listing is read once, on the first `read()`, and the walk
     * is over that snapshot. Promise-only: there are no `readSync`/`closeSync` or callbacks.
     */
    export class Dir {
        private constructor();
        readonly path: string;
        /** The next entry, or `null` at the end (after which the Dir counts as closed). */
        read(): Promise<Dirent | null>;
        close(): Promise<void>;
        [Symbol.asyncIterator](): AsyncGenerator<Dirent, void, unknown>;
    }

    /**
     * The polling watcher `watch` returns. It emits `'rename'` (entry appeared or disappeared),
     * `'change'` (size or mtime changed), `'error'` (target missing or unreadable) and `'close'`.
     * Both event kinds are emitted with `(eventType, filename)`.
     */
    export interface FSWatcher extends EventEmitter {
        /** Stops polling and emits `'close'`. */
        close(): void;
        ref(): this;
        unref(): this;
    }
    export type WatchListener = (eventType: "rename" | "change", filename: string) => void;
    export interface WatchOptions {
        /** Poll interval in ms (default 100). Not Node's: there is no inotify/FSEvents behind watch. */
        interval?: number;
        /** `false` unrefs the poll timer. */
        persistent?: boolean;
        /** Ignored: only the target itself (or a directory's direct entries) is watched. */
        recursive?: boolean;
        /** Ignored: file names are always strings. */
        encoding?: BufferEncoding;
    }

    /**
     * Watches a file or a directory's entries by polling (one readdir + stat per entry each
     * interval, default 100 ms). For a file target `filename` is the path that was passed.
     */
    export function watch(filename: PathLike, listener?: WatchListener): FSWatcher;
    export function watch(filename: PathLike, options: WatchOptions | undefined | null, listener?: WatchListener): FSWatcher;

    // ---- promise API with an optional trailing callback --------------------------------------

    /** Reads a whole file. Without a callback, returns the promise (as `fs/promises.readFile`). */
    export function readFile(path: PathLike, options?: fsp.BufferOption): Promise<Buffer>;
    export function readFile(path: PathLike, options: fsp.EncodingOption): Promise<string>;
    export function readFile(path: PathLike, callback: Callback<Buffer>): void;
    export function readFile(path: PathLike, options: fsp.BufferOption, callback: Callback<Buffer>): void;
    export function readFile(path: PathLike, options: fsp.EncodingOption, callback: Callback<string>): void;
    /** Writes a whole file; strings are written as UTF-8 (`encoding` is ignored). Promise without a callback. */
    export function writeFile(path: PathLike, data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): Promise<void>;
    export function writeFile(path: PathLike, data: WriteData, callback: NoResultCallback): void;
    export function writeFile(path: PathLike, data: WriteData, options: BufferEncoding | { encoding?: BufferEncoding | null } | undefined, callback: NoResultCallback): void;
    /** Appends to a file; strings are written as UTF-8 (`encoding` is ignored). Promise without a callback. */
    export function appendFile(path: PathLike, data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): Promise<void>;
    export function appendFile(path: PathLike, data: WriteData, callback: NoResultCallback): void;
    export function appendFile(path: PathLike, data: WriteData, options: BufferEncoding | { encoding?: BufferEncoding | null } | undefined, callback: NoResultCallback): void;
    /** Creates a directory (`recursive` is read, a mode is ignored). Promise without a callback. */
    export function mkdir(path: PathLike, options?: number | string | { recursive?: boolean; mode?: number | string }): Promise<void>;
    export function mkdir(path: PathLike, callback: NoResultCallback): void;
    export function mkdir(path: PathLike, options: number | string | { recursive?: boolean; mode?: number | string } | undefined, callback: NoResultCallback): void;
    /** Removes a file or tree (`recursive`, `force`). Promise without a callback. */
    export function rm(path: PathLike, options?: { recursive?: boolean; force?: boolean }): Promise<void>;
    export function rm(path: PathLike, callback: NoResultCallback): void;
    export function rm(path: PathLike, options: { recursive?: boolean; force?: boolean } | undefined, callback: NoResultCallback): void;
    /** Removes a file. Promise without a callback. */
    export function unlink(path: PathLike): Promise<void>;
    export function unlink(path: PathLike, callback: NoResultCallback): void;
    /** Removes a directory (`recursive` is read). Promise without a callback. */
    export function rmdir(path: PathLike, options?: { recursive?: boolean }): Promise<void>;
    export function rmdir(path: PathLike, callback: NoResultCallback): void;
    export function rmdir(path: PathLike, options: { recursive?: boolean } | undefined, callback: NoResultCallback): void;
    /** Renames. Promise without a callback. */
    export function rename(oldPath: PathLike, newPath: PathLike): Promise<void>;
    export function rename(oldPath: PathLike, newPath: PathLike, callback: NoResultCallback): void;
    /** Copies a file, overwriting the target (no mode flags). Promise without a callback. */
    export function copyFile(src: PathLike, dest: PathLike): Promise<void>;
    export function copyFile(src: PathLike, dest: PathLike, callback: NoResultCallback): void;
    /** Resolves a path. Promise without a callback. */
    export function realpath(path: PathLike): Promise<string>;
    export function realpath(path: PathLike, callback: Callback<string>): void;
    /** Lists a directory (`withFileTypes` is read). Promise without a callback. */
    export function readdir(path: PathLike, options?: null | BufferEncoding | { withFileTypes?: false }): Promise<string[]>;
    export function readdir(path: PathLike, options: { withFileTypes: true }): Promise<Dirent[]>;
    export function readdir(path: PathLike, callback: Callback<string[]>): void;
    export function readdir(path: PathLike, options: null | BufferEncoding | { withFileTypes?: false } | undefined, callback: Callback<string[]>): void;
    export function readdir(path: PathLike, options: { withFileTypes: true }, callback: Callback<Dirent[]>): void;
    /** stat(2). Promise without a callback. */
    export function stat(path: PathLike): Promise<Stats>;
    export function stat(path: PathLike, callback: Callback<Stats>): void;
    /** lstat(2). Promise without a callback. */
    export function lstat(path: PathLike): Promise<Stats>;
    export function lstat(path: PathLike, callback: Callback<Stats>): void;
    /** Creates a uniquely named directory and gives its path. Promise without a callback. */
    export function mkdtemp(prefix: string): Promise<string>;
    export function mkdtemp(prefix: string, callback: Callback<string>): void;
    /** chmod(2); a string mode is octal. Promise without a callback. */
    export function chmod(path: PathLike, mode: number | string): Promise<void>;
    export function chmod(path: PathLike, mode: number | string, callback: NoResultCallback): void;
    /** Succeeds when `path` exists; the mode is ignored (use `accessSync` for a real access(2)). */
    export function access(path: PathLike, mode?: number): Promise<void>;
    export function access(path: PathLike, callback: NoResultCallback): void;
    export function access(path: PathLike, mode: number | undefined, callback: NoResultCallback): void;
    /**
     * Opens a file and gives a FileHandle -- in the callback form too, which is not Node's (Node
     * calls back with a numeric fd; use `openSync` for one).
     */
    export function open(path: PathLike, flags?: string, mode?: number | string): Promise<fsp.FileHandle>;
    export function open(path: PathLike, callback: Callback<fsp.FileHandle>): void;
    export function open(path: PathLike, flags: string | undefined, callback: Callback<fsp.FileHandle>): void;
    export function open(path: PathLike, flags: string | undefined, mode: number | string | undefined, callback: Callback<fsp.FileHandle>): void;
    /** Creates a symlink at `path` to `target` (no `type`). Promise without a callback. */
    export function symlink(target: PathLike, path: PathLike): Promise<void>;
    export function symlink(target: PathLike, path: PathLike, callback: NoResultCallback): void;
    /** Reads a symlink. Promise without a callback. */
    export function readlink(path: PathLike): Promise<string>;
    export function readlink(path: PathLike, callback: Callback<string>): void;

    /** Promise-only (not Node's callback `exists`): a callback argument is never called. */
    export function exists(path: PathLike): Promise<boolean>;
    /** Promise-only hard link. */
    export function link(existingPath: PathLike, newPath: PathLike): Promise<void>;
    /** Promise-only tree copy; options are ignored (overwrite, symlinks copied as links). */
    export function cp(source: PathLike, destination: PathLike, options?: object): Promise<void>;
    /** Promise-only: opens a directory for iteration. */
    export function opendir(path: PathLike): Promise<Dir>;

    /** The promise API (`node:fs/promises`), plus its `FileHandle` constructor. */
    export const promises: typeof import("node:fs/promises").default;
    /** File-mode and access constants. */
    export const constants: FsConstants;

    // ---- streams --------------------------------------------------------------------------------

    /**
     * A Readable over a file. The whole file is read with one synchronous call on the first pull
     * and pushed as one chunk. Options (`start`, `end`, `encoding`, `highWaterMark`) are not taken.
     */
    export function createReadStream(path: PathLike): Readable;
    /**
     * A Writable over a file. Each chunk is a synchronous write (opening the file every time); the
     * file is truncated by the first write unless `flags` is `'a'`/`'a+'`. Only `flags` and
     * `encoding` are read.
     */
    export function createWriteStream(path: PathLike, options?: BufferEncoding | { flags?: string; encoding?: BufferEncoding }): Writable;

    // ---- synchronous calls (they block the realm thread) ---------------------------------------

    /** Reads a whole file: a Buffer, or text when an encoding is given (non-UTF-8 encodings re-encode the UTF-8 text read). */
    export function readFileSync(path: PathLike, options?: null | { encoding?: null; flag?: string }): Buffer;
    export function readFileSync(path: PathLike, options: BufferEncoding | { encoding: BufferEncoding; flag?: string }): string;
    export function readFileSync(path: PathLike, options?: BufferEncoding | null | { encoding?: BufferEncoding | null; flag?: string }): string | Buffer;
    /** Writes a whole file. `flag: 'a'` appends; other flags truncate. */
    export function writeFileSync(path: PathLike, data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null; flag?: string }): void;
    export function appendFileSync(path: PathLike, data: WriteData, options?: BufferEncoding | { encoding?: BufferEncoding | null }): void;
    export function readdirSync(path: PathLike, options?: null | BufferEncoding | { withFileTypes?: false }): string[];
    export function readdirSync(path: PathLike, options: { withFileTypes: true }): Dirent[];
    /** stat(2); with `throwIfNoEntry: false` a missing path gives `undefined`. */
    export function statSync(path: PathLike, options: { throwIfNoEntry: false }): Stats | undefined;
    export function statSync(path: PathLike, options?: { throwIfNoEntry?: true }): Stats;
    /** lstat(2); with `throwIfNoEntry: false` a missing path gives `undefined`. */
    export function lstatSync(path: PathLike, options: { throwIfNoEntry: false }): Stats | undefined;
    export function lstatSync(path: PathLike, options?: { throwIfNoEntry?: true }): Stats;
    export function fstatSync(fd: number): Stats;
    export function existsSync(path: PathLike): boolean;
    /** Creates a directory (`recursive` is read). Returns nothing, also when recursive. */
    export function mkdirSync(path: PathLike, options?: number | string | { recursive?: boolean; mode?: number | string }): void;
    /** chmod(2); a string mode is octal. */
    export function chmodSync(path: PathLike, mode: number | string): void;
    /** Opens a file and returns the descriptor. `flags` is a Node flag string. */
    export function openSync(path: PathLike, flags?: string, mode?: number | string): number;
    export function closeSync(fd: number): void;
    /** Reads into `buffer`; position `null`/`-1` reads from the current position. Returns bytes read. */
    export function readSync(fd: number, buffer: ArrayBufferView, offset?: number | null, length?: number | null, position?: number | bigint | null): number;
    export function readSync(fd: number, buffer: ArrayBufferView, options: { offset?: number; length?: number; position?: number | bigint | null }): number;
    /** Writes bytes or a string to a descriptor; returns bytes written. */
    export function writeSync(fd: number, buffer: ArrayBufferView, offset?: number | null, length?: number | null, position?: number | null): number;
    export function writeSync(fd: number, data: string, position?: number | null, encoding?: BufferEncoding | null): number;
    /** Creates a symlink at `path` to `target` (no `type`). */
    export function symlinkSync(target: PathLike, path: PathLike): void;
    export function readlinkSync(path: PathLike): string;
    export function linkSync(existingPath: PathLike, newPath: PathLike): void;
    export function mkdtempSync(prefix: string): string;
    /**
     * access(2). Takes the `*_OK` bits, or (not Node's) a string of `r`/`w`/`x` letters. Throws
     * with `code` set when access is refused.
     */
    export function accessSync(path: PathLike, mode?: number | string): void;
    export function unlinkSync(path: PathLike): void;
    export function rmdirSync(path: PathLike, options?: { recursive?: boolean }): void;
    export function rmSync(path: PathLike, options?: { recursive?: boolean; force?: boolean }): void;
    /** Copies a file, overwriting the target; copy-mode flags are not taken. */
    export function copyFileSync(src: PathLike, dest: PathLike): void;
    export function truncateSync(path: PathLike, length?: number): void;
    /** Sets access/modification times: a number is seconds, a string is parsed as a date. */
    export function utimesSync(path: PathLike, atime: number | string | Date, mtime: number | string | Date): void;
    export function realpathSync(path: PathLike): string;
    export function renameSync(oldPath: PathLike, newPath: PathLike): void;

    const fs: typeof import("node:fs");
    export default fs;
}

declare module "fs" {
    export * from "node:fs";
    export { default } from "node:fs";
}
