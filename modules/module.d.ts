// node:module — Module, builtinModules, isBuiltin, createRequire, _cache (runtime/js/module.js).

declare module "node:module" {
    /**
     * The `require` that `createRequire` returns.
     *
     * Built-in names (with or without `node:`) give the runtime's own module objects, looked up at
     * call time: `assert`, `buffer`, `child_process`, `crypto`, `diagnostics_channel`, `events`,
     * `fs`, `fs/promises`, `os`, `path`, `path/posix`, `path/win32`, `perf_hooks`, `process`,
     * `stream`, `stream/web`, `string_decoder`, `timers`, `timers/promises`, `tty`, `url`, `util`,
     * `zlib`. Note these are the module objects, e.g. `require("events")` gives the namespace-like
     * object with `EventEmitter` on it, not the class.
     *
     * Any other specifier is resolved on disk and served from `require.cache`, or from the files the
     * compiler loaded ahead of time: a string-literal call on the name `createRequire`'s result was
     * bound to. A file neither has, or one that does not resolve, throws `MODULE_NOT_FOUND`.
     */
    export interface Require {
        (id: string): any;
        /**
         * The path `id` resolves to from the file given to `createRequire`; for a built-in that is
         * not found on disk, its bare name. Throws `MODULE_NOT_FOUND` otherwise. No `options`
         * (`paths`) argument.
         */
        resolve(id: string): string;
        /**
         * The CommonJS module table, shared by every require and by `Module._cache`: absolute path to
         * `Module`. A require looks here first; delete an entry and the file runs again when it is
         * next required. Builtins are never in it.
         */
        cache: Record<string, Module | { exports: any }>;
        /** The entry module when the program started at a CommonJS file; undefined otherwise. */
        main: Module | undefined;
    }

    /** A CommonJS module, as `module` inside the file and as the values of `require.cache`. */
    export class Module {
        constructor(id?: string, parent?: Module | null);
        /** The resolved path, or `.` for the entry. */
        id: string;
        /** The directory the file is in. */
        path: string;
        exports: any;
        filename: string | null;
        /** Whether the file's body has finished running. */
        loaded: boolean;
        /** The modules this one required, in order. */
        children: Module[];
        /** The node_modules directories a package is looked for in, deepest first. */
        paths: string[];
        /** The module that first required this one; null for the entry. */
        parent: Module | null | undefined;
        require(id: string): any;
        /** The module table `require.cache` is. */
        static _cache: Record<string, Module | { exports: any }>;
        static builtinModules: string[];
        static isBuiltin(name: string): boolean;
        static createRequire(filename: string | URL): Require;
        static Module: typeof Module;
    }

    /** The module table `require.cache` is. */
    export const _cache: Record<string, Module | { exports: any }>;

    /**
     * Makes a `require` relative to `filename` (a path or `file:` URL string; `import.meta.url` is
     * typical). A URL object is not accepted: it falls back to the main module.
     */
    export function createRequire(filename: string): Require;

    /**
     * Node built-in names Xmas.JS answers to without the `node:` prefix (a fixed list; it does not
     * include every module the runtime ships, and lists `v8`, which it does not ship).
     */
    export const builtinModules: string[];

    /** Whether `name` (with or without `node:`) is in `builtinModules`. */
    export function isBuiltin(name: string): boolean;

    /** The `Module` class, with `builtinModules`, `isBuiltin`, `createRequire` and `_cache` on it. */
    export default Module;
}

declare module "module" {
    export * from "node:module";
    export { default } from "node:module";
}
