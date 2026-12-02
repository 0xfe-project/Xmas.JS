// node:buffer — Buffer, Blob, atob/btoa, isAscii/isUtf8 (runtime/js/buffer.js).

declare module "node:buffer" {
    /** Node's Buffer (the global `Buffer`): a Uint8Array subclass with encoding helpers. */
    export var Buffer: typeof globalThis.Buffer;
    export type Buffer = globalThis.Buffer;

    /** The global `Blob`. */
    export var Blob: typeof globalThis.Blob;
    export type Blob = globalThis.Blob;

    /** The global `atob`: decodes base64 to a latin1 string. Invalid characters are skipped, not rejected. */
    export var atob: typeof globalThis.atob;
    /** The global `btoa`: encodes a latin1 string as base64; throws on a character above U+00FF. */
    export var btoa: typeof globalThis.btoa;

    /**
     * True when every byte of `input` is below 0x80.
     *
     * A string is accepted too (checked as its UTF-8 bytes); anything else throws TypeError.
     */
    export function isAscii(input: ArrayBuffer | ArrayBufferView | string): boolean;
    /**
     * True when `input` is well-formed UTF-8: no overlong form, no surrogate, nothing above U+10FFFF.
     *
     * A string is accepted too (always true); anything else throws TypeError.
     */
    export function isUtf8(input: ArrayBuffer | ArrayBufferView | string): boolean;

    /** The encodings Buffer accepts (the global `BufferEncoding`). */
    export type BufferEncoding = globalThis.BufferEncoding;

    /** The module as an object: `{ Buffer, Blob, atob, btoa, isAscii, isUtf8 }`. */
    const buffer: {
        Buffer: typeof Buffer;
        Blob: typeof Blob;
        atob: typeof atob;
        btoa: typeof btoa;
        isAscii: typeof isAscii;
        isUtf8: typeof isUtf8;
    };
    export default buffer;
}

declare module "buffer" {
    export * from "node:buffer";
    export { default } from "node:buffer";
}
