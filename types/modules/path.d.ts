// node:path, node:path/posix, node:path/win32 (and their bare aliases).
//
// In Xmas.JS `node:path` (and `node:path/posix`) is the host flavour: its algorithms are native
// (copied from LLRT), and `path.posix` is that same object. `path.win32` / `node:path/win32` is
// Node's own win32 JavaScript; its `.posix` is Node's JavaScript posix flavour, a different object
// from `node:path` with the same rules.

declare module "node:path" {
    /** What `path.parse` returns and `path.format` accepts. */
    export interface ParsedPath {
        /** The root, e.g. `"/"` or `"C:\\"`; `""` for a relative path. */
        root: string;
        /** The directory part, e.g. `"/home/user/dir"`. */
        dir: string;
        /** The file name with extension, e.g. `"file.txt"`. */
        base: string;
        /** The extension with its dot, e.g. `".txt"`; `""` if none. */
        ext: string;
        /** The file name without extension, e.g. `"file"`. */
        name: string;
    }

    /** Input to `path.format`. `dir` wins over `root`, `base` wins over `name` + `ext`. */
    export interface FormatInputPathObject {
        root?: string | undefined;
        dir?: string | undefined;
        base?: string | undefined;
        ext?: string | undefined;
        name?: string | undefined;
    }

    /**
     * The shape shared by `node:path`, `path.posix` and `path.win32`.
     *
     * In the host flavour (`node:path`) every argument is passed through `String()` first, so a
     * non-string does not throw; the win32 flavour (Node's code) throws `ERR_INVALID_ARG_TYPE`.
     */
    export interface PlatformPath {
        /** Normalizes a path: resolves `.` and `..` segments and collapses repeated separators. */
        normalize(path: string): string;
        /** Joins the segments with the separator and normalizes the result. */
        join(...paths: string[]): string;
        /** Resolves the segments right to left into an absolute path, starting from `process.cwd()`. */
        resolve(...paths: string[]): string;
        /** Whether `path` is absolute. */
        isAbsolute(path: string): boolean;
        /** The relative path from `from` to `to` (both are resolved first). */
        relative(from: string, to: string): string;
        /** The directory part of a path. */
        dirname(path: string): string;
        /** The last segment of a path, with `suffix` removed from its end if it matches. */
        basename(path: string, suffix?: string): string;
        /** The extension of the last segment, from its last `.`; `""` if none. */
        extname(path: string): string;
        /** The segment separator: `"/"` (posix) or `"\\"` (win32). */
        readonly sep: "/" | "\\";
        /** The `PATH` list delimiter: `":"` (posix) or `";"` (win32). */
        readonly delimiter: ":" | ";";
        /** Splits a path into root, dir, base, ext and name. */
        parse(path: string): ParsedPath;
        /**
         * Builds a path from an object; the opposite of `parse`.
         * @throws TypeError when `pathObject` is not an object.
         */
        format(pathObject: FormatInputPathObject): string;
        /**
         * In the host flavour this is the identity (it returns `String(path)`). In win32 it is
         * Node's: it resolves the path and turns it into a `\\?\` long path.
         */
        toNamespacedPath(path: string): string;
        /**
         * Whether `path` matches the glob `pattern`. Only `**` (any characters), `*` (anything
         * but `/`) and `?` (one character) are wildcards; `[...]`, `{a,b}` and `!` are matched
         * literally. Both flavours use the same `/`-based matcher, so in win32 a `*` does not stop
         * at `\`.
         */
        matchesGlob(path: string, pattern: string): boolean;
        /** The posix flavour. On `node:path` this is the same object. */
        readonly posix: PlatformPath;
        /** The win32 flavour: Node's own win32 path code. */
        readonly win32: PlatformPath;
    }

    /** Normalizes a path: resolves `.` and `..` segments and collapses repeated separators. */
    export function normalize(path: string): string;
    /** Joins the segments with `/` and normalizes the result. */
    export function join(...paths: string[]): string;
    /** Resolves the segments right to left into an absolute path, starting from `process.cwd()`. */
    export function resolve(...paths: string[]): string;
    /** Whether `path` is absolute. */
    export function isAbsolute(path: string): boolean;
    /** The relative path from `from` to `to` (both are resolved first). */
    export function relative(from: string, to: string): string;
    /** The directory part of a path. */
    export function dirname(path: string): string;
    /** The last segment of a path, with `suffix` removed from its end if it matches. */
    export function basename(path: string, suffix?: string): string;
    /** The extension of the last segment, from its last `.`; `""` if none. */
    export function extname(path: string): string;
    /** The host's segment separator (`"/"` on the posix hosts this runtime builds for). */
    export const sep: "/" | "\\";
    /** The host's `PATH` delimiter (`":"` on posix). */
    export const delimiter: ":" | ";";
    /** Splits a path into root, dir, base, ext and name. */
    export function parse(path: string): ParsedPath;
    /**
     * Builds a path from an object; the opposite of `parse`.
     * @throws TypeError when `pathObject` is not an object.
     */
    export function format(pathObject: FormatInputPathObject): string;
    /** Identity in this flavour: returns `String(path)` unchanged. */
    export function toNamespacedPath(path: string): string;
    /**
     * Whether `path` matches the glob `pattern`. Only `**`, `*` (no `/`) and `?` are wildcards;
     * `[...]`, `{a,b}` and `!` are matched literally.
     */
    export function matchesGlob(path: string, pattern: string): boolean;
    /** The posix flavour: on `node:path` this is the module object itself. */
    export const posix: PlatformPath;
    /** The win32 flavour: Node's own win32 path code (the same object as `node:path/win32`'s default). */
    export const win32: PlatformPath;

    const path: PlatformPath;
    export default path;
}

declare module "path" {
    export * from "node:path";
    export { default } from "node:path";
}

/** The same object as `node:path`: the host (posix) flavour. */
declare module "node:path/posix" {
    export * from "node:path";
    export { default } from "node:path";
}

declare module "path/posix" {
    export * from "node:path/posix";
    export { default } from "node:path/posix";
}

/**
 * Node's own win32 path code (from Node v22's lib/path.js): drive letters, UNC roots, device paths
 * and both separators. Arguments must be strings (`ERR_INVALID_ARG_TYPE` otherwise). Its `posix`
 * is Node's JavaScript posix flavour, not the `node:path` object.
 */
declare module "node:path/win32" {
    import type { PlatformPath } from "node:path";
    export type { ParsedPath, FormatInputPathObject, PlatformPath } from "node:path";

    /** Normalizes a win32 path. */
    export function normalize(path: string): string;
    /** Joins the segments with `\` and normalizes the result. */
    export function join(...paths: string[]): string;
    /** Resolves the segments right to left into an absolute win32 path, using `process.cwd()` last. */
    export function resolve(...paths: string[]): string;
    /** Whether `path` is absolute under win32 rules (drive root, UNC, or leading separator). */
    export function isAbsolute(path: string): boolean;
    /** The relative win32 path from `from` to `to`. */
    export function relative(from: string, to: string): string;
    /** The directory part of a win32 path. */
    export function dirname(path: string): string;
    /** The last segment of a win32 path, minus `suffix` if it matches. */
    export function basename(path: string, suffix?: string): string;
    /** The extension of the last segment. */
    export function extname(path: string): string;
    /** `"\\"`. */
    export const sep: "\\";
    /** `";"`. */
    export const delimiter: ";";
    /** Splits a win32 path into root, dir, base, ext and name. */
    export function parse(path: string): import("node:path").ParsedPath;
    /** Builds a win32 path from an object. @throws TypeError (`ERR_INVALID_ARG_TYPE`) for a non-object. */
    export function format(pathObject: import("node:path").FormatInputPathObject): string;
    /** Resolves the path and turns a drive or UNC path into a `\\?\` long path; other input is returned as is. */
    export function toNamespacedPath(path: string): string;
    /**
     * Glob match through the host matcher: only `**`, `*` and `?` are wildcards, and `*` stops at
     * `/` but not at `\`.
     */
    export function matchesGlob(path: string, pattern: string): boolean;
    /** Node's JavaScript posix flavour (not the same object as `node:path`). */
    export const posix: PlatformPath;
    /** This module object itself. */
    export const win32: PlatformPath;

    const path: PlatformPath;
    export default path;
}

declare module "path/win32" {
    export * from "node:path/win32";
    export { default } from "node:path/win32";
}
