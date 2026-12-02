// node:string_decoder and string_decoder.

declare module "node:string_decoder" {
    /**
     * The encodings a `StringDecoder` accepts (case-insensitive), with the WHATWG labels the
     * runtime also takes for them (`"utf-8"`, `"iso-8859-1"`, `"us-ascii"`, `"unicode"`, ...).
     * `decoder.encoding` reports the canonical spelling: `utf8`, `utf16le`, `latin1`, `ascii`,
     * `hex`, `base64` or `base64url`.
     */
    export type StringDecoderEncoding =
        | "utf8" | "utf-8"
        | "utf16le" | "utf-16le" | "ucs2" | "ucs-2"
        | "latin1" | "binary"
        | "ascii"
        | "hex"
        | "base64"
        | "base64url"
        | (string & {});

    /** Bytes a decoder takes: a typed array (Buffer included) or an ArrayBuffer. A string is taken as its UTF-8 bytes. */
    export type StringDecoderInput = ArrayBuffer | ArrayBufferView | string;

    /**
     * Decodes a byte stream into strings, holding back a character split across two writes
     * (Node's chunk-boundary algorithm, run natively).
     */
    export interface StringDecoder {
        /** The canonical encoding name (`"utf8"`, `"utf16le"`, `"latin1"`, `"ascii"`, `"hex"`, `"base64"`, `"base64url"`). */
        readonly encoding: string;
        /** Decodes `buffer`, returning everything complete and keeping an incomplete trailing character. */
        write(buffer: StringDecoderInput): string;
        /**
         * Decodes `buffer` if given, then flushes what was held back. The decoder is not destroyed:
         * `write` after `end` works, as in Node.
         */
        end(buffer?: StringDecoderInput): string;
        /** Does nothing. */
        [Symbol.dispose](): void;
    }

    export var StringDecoder: {
        prototype: StringDecoder;
        /**
         * @param encoding Defaults to `"utf8"`.
         * @throws Error `Unknown encoding: <label>` for any other encoding.
         */
        new (encoding?: StringDecoderEncoding): StringDecoder;
    };

    /** A plain object holding `StringDecoder`. */
    const string_decoder: { StringDecoder: typeof StringDecoder };
    export default string_decoder;
}

declare module "string_decoder" {
    export * from "node:string_decoder";
    export { default } from "node:string_decoder";
}
