// node:module — builtinModules, isBuiltin, createRequire (runtime/js/module.js).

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
     * Any other specifier is resolved on disk, but loading a file this way is not available: it
     * throws `MODULE_NOT_FOUND` ("the file loader is not installed"), and an unresolvable one throws
     * `MODULE_NOT_FOUND` too. Use `import` / `await import()` for files and packages.
     */
    export interface Require {
        (id: string): any;
        /**
         * The path `id` resolves to from the file given to `createRequire`; for a built-in that is
         * not found on disk, its bare name. Throws `MODULE_NOT_FOUND` otherwise. No `options`
         * (`paths`) argument.
         */
        resolve(id: string): string;
        /** An empty object; nothing is ever cached in it. */
        cache: Record<string, unknown>;
        /** Always undefined. */
        main: undefined;
    }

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

    /** The module as an object: `{ builtinModules, isBuiltin, createRequire }`. */
    const module: {
        builtinModules: typeof builtinModules;
        isBuiltin: typeof isBuiltin;
        createRequire: typeof createRequire;
    };
    export default module;
}

declare module "module" {
    export * from "node:module";
    export { default } from "node:module";
}
