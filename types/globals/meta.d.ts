// import.meta, as runtime/src/meta.rs answers it.
//
// The engine has no import.meta object: each `import.meta.<name>` use is rewritten from the source
// before the module runs. So these properties work only when written out in full —
// `const m = import.meta; m.url` gives undefined — and a property not listed here is a compile-time
// error ("import.meta.<name> is not implemented yet"), not undefined.

interface ImportMetaEnv {
    readonly [name: string]: string | boolean | undefined;
    /** `NODE_ENV`, or `"development"` when it is unset. */
    readonly MODE: string;
    /** `NODE_ENV === "production"`. */
    readonly PROD: boolean;
    /** `NODE_ENV !== "production"`. */
    readonly DEV: boolean;
}

interface ImportMetaHot {
    /** Persistent data object preserved across hot updates for this module. */
    readonly data: Record<string, any>;
    /** Accept hot updates for this module or for one or more direct dependencies. */
    accept(): void;
    accept(cb: (newModule: Record<string, any> | undefined) => void): void;
    accept(dep: string, cb?: (newDep: Record<string, any> | undefined) => void): void;
    accept(deps: readonly string[], cb?: (newDeps: Array<Record<string, any> | undefined>) => void): void;
    /** Register a cleanup callback invoked before this module is replaced or invalidated. */
    dispose(cb: (data: Record<string, any>) => void): void;
}

interface ImportMeta {
    /** The module's URL: `file://...` for a file on disk. */
    readonly url: string;
    /** The module's absolute path. Same as `filename`. */
    readonly path: string;
    /** The module's absolute path. Same as `path`. */
    readonly filename: string;
    /** The directory the module is in. Same as `dirname`. */
    readonly dir: string;
    /** The directory the module is in. Same as `dir`. */
    readonly dirname: string;
    /** The module's file name, without its directory. */
    readonly file: string;
    /** Whether this module is the entry the process started at (false in a realm running tests). */
    readonly main: boolean;
    /**
     * The environment the realm was built with, frozen, plus MODE/PROD/DEV derived from NODE_ENV.
     * Undefined when the realm was built without one.
     */
    readonly env: ImportMetaEnv;
    /**
     * Resolve `specifier` as an import written in this module would be, synchronously, to a
     * `file://` URL (or the URL of a remote module). Throws when it cannot be resolved. Node's
     * second `parent` argument is not supported: it is ignored.
     */
    resolve(specifier: string): string;
    /** Hot Module Replacement API, present when running with `--hmr`. */
    readonly hot?: ImportMetaHot;
}
