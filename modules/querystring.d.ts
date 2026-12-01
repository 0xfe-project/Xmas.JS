// node:querystring and querystring.

declare module "node:querystring" {
    /** What `parse` returns: a repeated key becomes an array. The object has no prototype. */
    export interface ParsedUrlQuery {
        [key: string]: string | string[] | undefined;
    }

    /** A value `stringify` writes: arrays repeat the key; any other object is written as an empty value. */
    export interface ParsedUrlQueryInput {
        [key: string]:
            | string
            | number
            | boolean
            | bigint
            | null
            | undefined
            | ReadonlyArray<string | number | boolean | bigint | null | undefined>
            | object;
    }

    export interface ParseOptions {
        /** Stop after this many keys (default 1000); 0 or less means no limit. */
        maxKeys?: number | undefined;
        /** Decodes each key and value; defaults to `+`-to-space then `decodeURIComponent` (falling back to the raw text). */
        decodeURIComponent?: ((text: string) => string) | undefined;
    }

    export interface StringifyOptions {
        /** Encodes each key and value; defaults to `encodeURIComponent`. */
        encodeURIComponent?: ((text: string) => string) | undefined;
    }

    /**
     * Parses a query string (without the leading `?`) into a null-prototype object. Input that is
     * not a non-empty string gives an empty object.
     */
    export function parse(str: string, sep?: string, eq?: string, options?: ParseOptions): ParsedUrlQuery;
    /**
     * Serializes an object's own enumerable keys. `null`/`undefined` values become empty values;
     * a non-object input gives `""`. Escapes with `encodeURIComponent` (so `'()*!` stay as they are).
     */
    export function stringify(obj?: ParsedUrlQueryInput | null, sep?: string, eq?: string, options?: StringifyOptions): string;
    /** `encodeURIComponent`. */
    export function escape(str: string): string;
    /** `decodeURIComponent`, returning the input unchanged when it is malformed. Does not map `+` to a space. */
    export function unescape(str: string): string;

    /**
     * The module object. It also has `decode` (the default decoder: `+` to space, then
     * `unescape`) and `encode` (`escape`), which are not named exports; Node's `decode`/`encode`
     * aliases of `parse`/`stringify` are not provided.
     */
    const querystring: typeof import("node:querystring") & {
        decode(str: string): string;
        encode(str: string): string;
    };
    export default querystring;
}

declare module "querystring" {
    export * from "node:querystring";
    export { default } from "node:querystring";
}
