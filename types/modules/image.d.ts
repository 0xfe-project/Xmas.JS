// xmas:image — runtime/js/image.js over the `image` crate (src/modules/image.rs).

/**
 * Decode, resize and re-encode images, in the shape of Bun's `Image`:
 * `new Image(bytes).resize(w, h).jpeg({ quality }).buffer()`.
 *
 * Exists only in builds with the `image-module` cargo feature, which is on by default.
 *
 * Every step is in memory and runs synchronously on the realm thread (the promises it answers are
 * already settled work, not background work). Input formats: PNG, JPEG, WebP and GIF (the only
 * decoders compiled in; BMP, TIFF, ... fail with "decode: ..."). Output: JPEG, WebP or PNG.
 */
declare module "xmas:image" {
    /** Image dimensions. */
    export interface ImageMetadata {
        width: number;
        height: number;
    }

    /** Options for lossy encoders. */
    export interface EncodeOptions {
        /** 1–100, default 80. */
        quality?: number;
    }

    /** An encoding not yet produced. */
    export interface ImageEncoder {
        /**
         * The encoded bytes. Rejects with the encoder's error ("jpeg encode: ...") or, for bytes that
         * do not decode, "decode: ...". Answers a plain Uint8Array, not a Buffer.
         */
        buffer(): Promise<Uint8Array>;
    }

    /** An encoded image held in memory. */
    export class Image {
        /**
         * @param bytes the encoded file (PNG, JPEG, WebP or GIF). Not decoded here: a bad file fails at
         * `metadata()`, `resize()` or `buffer()`. Throws TypeError when nothing is given.
         */
        constructor(bytes: Uint8Array | ArrayBuffer);
        /** Width and height (of the resized pixels for an image made by `resize`). Rejects when the bytes do not decode. */
        metadata(): Promise<ImageMetadata>;
        /**
         * A new image scaled to exactly `width` × `height` (Lanczos3; aspect ratio not kept). Throws
         * synchronously when the bytes do not decode.
         *
         * Always resizes the original bytes: resizing an image that is itself the result of
         * `resize()` ignores the first resize.
         */
        resize(width: number, height: number): Image;
        /** Encode as JPEG. */
        jpeg(options?: EncodeOptions): ImageEncoder;
        /** Encode as WebP. Always lossless: `quality` is accepted and ignored. */
        webp(options?: EncodeOptions): ImageEncoder;
        /** Encode as PNG. */
        png(): ImageEncoder;
    }

    /** The Image class. */
    export default Image;
}
