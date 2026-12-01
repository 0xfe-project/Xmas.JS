// node:url and url.
//
// URL and URLSearchParams are the same classes as the globals. The legacy `url.parse` /
// `url.resolve` API is not provided.

declare module "node:url" {
    /** The global `URL` class (WHATWG URL, parsed natively). */
    export var URL: typeof globalThis.URL;
    export type URL = globalThis.URL;
    /** The global `URLSearchParams` class. */
    export var URLSearchParams: typeof globalThis.URLSearchParams;
    export type URLSearchParams = globalThis.URLSearchParams;

    /** What `urlToHttpOptions` returns: the request options `http.request` takes from a URL. */
    export interface UrlToHttpOptions {
        protocol: string;
        /** The host name, with the brackets of an IPv6 literal removed. */
        hostname: string;
        hash: string;
        search: string;
        pathname: string;
        /** `pathname + search`. */
        path: string;
        href: string;
        /** The port as a number; `undefined` when the URL has none. */
        port: number | undefined;
        /** `"user:password"` (percent-decoded); present only when the URL has credentials. */
        auth?: string;
    }

    /**
     * The path of a `file:` URL, percent-decoded.
     *
     * Only the pathname is used: a host (`file://server/share`) is ignored and there are no
     * Windows drive-letter rules. Node's `options` argument is not supported.
     * @throws TypeError when the URL's scheme is not `file:`.
     */
    export function fileURLToPath(url: string | URL): string;
    /**
     * A `file:` URL for `path`. A relative path is appended to `process.cwd()`; the path is
     * `encodeURI`-escaped, plus `?` and `#`. Node's `options` (`windows`) is not supported.
     */
    export function pathToFileURL(path: string): URL;
    /**
     * Serializes a URL: a string is returned unchanged, a `URL` gives its `href`. Node's legacy
     * URL objects and the `options` argument (`auth`, `fragment`, `search`, `unicode`) are not
     * supported.
     */
    export function format(url: string | URL): string;
    /** The Punycode (ASCII) form of a domain; `""` for an invalid domain (does not throw). */
    export function domainToASCII(domain: string): string;
    /** The Unicode form of a Punycode domain; `""` for an invalid domain (does not throw). */
    export function domainToUnicode(domain: string): string;
    /** Turns a URL (or a URL string) into the options object `http.request` expects. */
    export function urlToHttpOptions(url: string | URL): UrlToHttpOptions;

    /** A plain object holding the same eight exports. */
    const url: {
        URL: typeof URL;
        URLSearchParams: typeof URLSearchParams;
        fileURLToPath: typeof fileURLToPath;
        pathToFileURL: typeof pathToFileURL;
        format: typeof format;
        domainToASCII: typeof domainToASCII;
        domainToUnicode: typeof domainToUnicode;
        urlToHttpOptions: typeof urlToHttpOptions;
    };
    export default url;
}

declare module "url" {
    export * from "node:url";
    export { default } from "node:url";
}
