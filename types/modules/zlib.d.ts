// node:zlib, as runtime/js/zlib.js builds it over src/modules/zlib.rs and zstd.rs.
//
// One-shot calls (callback off the realm thread + *Sync) and true incremental streaming Transform
// factories (`createGzip`, `createGunzip`, `createDeflate`, `createInflate`, `createDeflateRaw`,
// `createInflateRaw`, `createUnzip`, `createBrotliCompress`, `createBrotliDecompress`), plus
// `createZstdDecompress` (flush-time). Options read are `level`, `maxOutputLength`, `highWaterMark`
// and `chunkSize` (used as fallback `highWaterMark` for streams). Failures are an Error with
// `code: 'Z_DATA_ERROR'` (errno Z_DATA_ERROR), `code: 'Z_BUF_ERROR'` (errno Z_BUF_ERROR) on
// truncated streams, or a RangeError with `code: 'ERR_BUFFER_TOO_LARGE'` when `maxOutputLength` is
// exceeded.

declare module "node:zlib" {
    import type { Transform } from "node:stream";

    /** Input to every call: a string is taken as UTF-8. */
    export type InputType = string | ArrayBuffer | ArrayBufferView;
    export type CompressCallback = (error: Error | null, result: Buffer) => void;

    export interface ZlibOptions {
        /** Compression level 0-9; -1 (the default) lets the library choose. */
        level?: number;
        /** Fail with a RangeError rather than produce more than this many bytes. */
        maxOutputLength?: number;
        /** Stream buffer high-water mark (bytes) for `create*` Transforms. */
        highWaterMark?: number;
        /** Accepted, ignored. */
        windowBits?: number;
        /** Accepted, ignored. */
        memLevel?: number;
        /** Accepted, ignored. */
        strategy?: number;
        /** Accepted, ignored. */
        dictionary?: ArrayBuffer | ArrayBufferView;
        /** Accepted, ignored. */
        flush?: number;
        /** Accepted, ignored. */
        finishFlush?: number;
        /** Fallback `highWaterMark` for `create*` Transforms; ignored by one-shot calls. */
        chunkSize?: number;
    }

    export interface BrotliOptions {
        /** Not Node's: brotli's quality (0-11) is taken from `level`; -1 is the default (11). */
        level?: number;
        maxOutputLength?: number;
        /** Stream buffer high-water mark (bytes) for `createBrotli*` Transforms. */
        highWaterMark?: number;
        /** Accepted, ignored (BROTLI_PARAM_QUALITY included -- use `level`). */
        params?: { [key: number]: number | boolean };
        /** Fallback `highWaterMark` for `createBrotli*` Transforms; ignored by one-shot calls. */
        chunkSize?: number;
    }

    export interface ZstdOptions {
        maxOutputLength?: number;
        /** Stream buffer high-water mark (bytes). */
        highWaterMark?: number;
        /** Accepted, ignored. */
        params?: { [key: number]: number | boolean };
        /** Accepted, ignored. */
        chunkSize?: number;
    }

    /** zlib-wrapped deflate. */
    export function deflate(buffer: InputType, callback: CompressCallback): void;
    export function deflate(buffer: InputType, options: ZlibOptions | undefined, callback: CompressCallback): void;
    export function deflateSync(buffer: InputType, options?: ZlibOptions): Buffer;
    /** Raw deflate (no header). */
    export function deflateRaw(buffer: InputType, callback: CompressCallback): void;
    export function deflateRaw(buffer: InputType, options: ZlibOptions | undefined, callback: CompressCallback): void;
    export function deflateRawSync(buffer: InputType, options?: ZlibOptions): Buffer;
    /** gzip. */
    export function gzip(buffer: InputType, callback: CompressCallback): void;
    export function gzip(buffer: InputType, options: ZlibOptions | undefined, callback: CompressCallback): void;
    export function gzipSync(buffer: InputType, options?: ZlibOptions): Buffer;
    /** Inflates zlib-wrapped deflate. */
    export function inflate(buffer: InputType, callback: CompressCallback): void;
    export function inflate(buffer: InputType, options: ZlibOptions | undefined, callback: CompressCallback): void;
    export function inflateSync(buffer: InputType, options?: ZlibOptions): Buffer;
    /** Inflates raw deflate. */
    export function inflateRaw(buffer: InputType, callback: CompressCallback): void;
    export function inflateRaw(buffer: InputType, options: ZlibOptions | undefined, callback: CompressCallback): void;
    export function inflateRawSync(buffer: InputType, options?: ZlibOptions): Buffer;
    /** Decompresses gzip. */
    export function gunzip(buffer: InputType, callback: CompressCallback): void;
    export function gunzip(buffer: InputType, options: ZlibOptions | undefined, callback: CompressCallback): void;
    export function gunzipSync(buffer: InputType, options?: ZlibOptions): Buffer;
    /** Brotli compression (quality from `level`). */
    export function brotliCompress(buffer: InputType, callback: CompressCallback): void;
    export function brotliCompress(buffer: InputType, options: BrotliOptions | undefined, callback: CompressCallback): void;
    export function brotliCompressSync(buffer: InputType, options?: BrotliOptions): Buffer;
    export function brotliDecompress(buffer: InputType, callback: CompressCallback): void;
    export function brotliDecompress(buffer: InputType, options: BrotliOptions | undefined, callback: CompressCallback): void;
    export function brotliDecompressSync(buffer: InputType, options?: BrotliOptions): Buffer;
    /**
     * Writes a valid zstd frame made of *stored* blocks: readable by any zstd decoder, but not
     * smaller than the input (the runtime has no zstd encoder). The callback form runs on the
     * realm thread and calls back asynchronously.
     */
    export function zstdCompress(buffer: InputType, callback: CompressCallback): void;
    export function zstdCompress(buffer: InputType, options: ZstdOptions | undefined, callback: CompressCallback): void;
    /** Stored-block zstd frame; see `zstdCompress`. */
    export function zstdCompressSync(buffer: InputType, options?: ZstdOptions): Buffer;
    /** Decompresses any zstd frame. */
    export function zstdDecompress(buffer: InputType, callback: CompressCallback): void;
    export function zstdDecompress(buffer: InputType, options: ZstdOptions | undefined, callback: CompressCallback): void;
    export function zstdDecompressSync(buffer: InputType, options?: ZstdOptions): Buffer;
    /** Incremental streaming gzip compressor. */
    export function createGzip(options?: ZlibOptions): Transform;
    /** Incremental streaming gzip decompressor (multi-member aware). */
    export function createGunzip(options?: ZlibOptions): Transform;
    /** Incremental streaming zlib-wrapped deflate compressor. */
    export function createDeflate(options?: ZlibOptions): Transform;
    /** Incremental streaming zlib-wrapped deflate decompressor. */
    export function createInflate(options?: ZlibOptions): Transform;
    /** Incremental streaming raw deflate compressor. */
    export function createDeflateRaw(options?: ZlibOptions): Transform;
    /** Incremental streaming raw deflate decompressor. */
    export function createInflateRaw(options?: ZlibOptions): Transform;
    /** Incremental streaming decompressor that auto-detects gzip vs zlib from the first 2 bytes. */
    export function createUnzip(options?: ZlibOptions): Transform;
    /** Incremental streaming brotli compressor (quality from `level`). */
    export function createBrotliCompress(options?: BrotliOptions): Transform;
    /** Incremental streaming brotli decompressor. */
    export function createBrotliDecompress(options?: BrotliOptions): Transform;
    /**
     * Streaming Transform for zstd decompression: collects every written chunk and decompresses
     * them in one go when the input ends (so nothing comes out before then).
     */
    export function createZstdDecompress(options?: ZstdOptions): Transform;
    /** CRC-32 of `data`, continuing from `value` (default 0). */
    export function crc32(data: string | ArrayBuffer | ArrayBufferView, value?: number): number;

    /** zlib.h and brotli constants (a fixed subset of Node's table). */
    export const constants: {
        readonly Z_NO_COMPRESSION: 0;
        readonly Z_BEST_SPEED: 1;
        readonly Z_BEST_COMPRESSION: 9;
        readonly Z_DEFAULT_COMPRESSION: -1;
        readonly Z_NO_FLUSH: 0;
        readonly Z_PARTIAL_FLUSH: 1;
        readonly Z_SYNC_FLUSH: 2;
        readonly Z_FULL_FLUSH: 3;
        readonly Z_FINISH: 4;
        readonly Z_BLOCK: 5;
        readonly Z_TREES: 6;
        readonly Z_OK: 0;
        readonly Z_STREAM_END: 1;
        readonly Z_NEED_DICT: 2;
        readonly Z_ERRNO: -1;
        readonly Z_STREAM_ERROR: -2;
        readonly Z_DATA_ERROR: -3;
        readonly Z_MEM_ERROR: -4;
        readonly Z_BUF_ERROR: -5;
        readonly Z_VERSION_ERROR: -6;
        readonly Z_NO_COMPRESSION_LEVEL: 0;
        readonly Z_DEFAULT_STRATEGY: 0;
        readonly Z_FILTERED: 1;
        readonly Z_HUFFMAN_ONLY: 2;
        readonly Z_RLE: 3;
        readonly Z_FIXED: 4;
        readonly Z_MIN_WINDOWBITS: 8;
        readonly Z_MAX_WINDOWBITS: 15;
        readonly Z_DEFAULT_WINDOWBITS: 15;
        readonly Z_MIN_CHUNK: 64;
        readonly Z_MAX_CHUNK: number;
        readonly Z_DEFAULT_CHUNK: 16384;
        readonly Z_MIN_MEMLEVEL: 1;
        readonly Z_MAX_MEMLEVEL: 9;
        readonly Z_DEFAULT_MEMLEVEL: 8;
        readonly Z_MIN_LEVEL: -1;
        readonly Z_MAX_LEVEL: 9;
        readonly Z_DEFAULT_LEVEL: -1;
        readonly BROTLI_OPERATION_PROCESS: 0;
        readonly BROTLI_OPERATION_FLUSH: 1;
        readonly BROTLI_OPERATION_FINISH: 2;
        readonly BROTLI_OPERATION_EMIT_METADATA: 3;
        readonly BROTLI_PARAM_MODE: 0;
        readonly BROTLI_PARAM_QUALITY: 1;
        readonly BROTLI_PARAM_SIZE_HINT: 5;
        readonly BROTLI_MIN_QUALITY: 0;
        readonly BROTLI_MAX_QUALITY: 11;
        readonly BROTLI_DEFAULT_QUALITY: 11;
        readonly BROTLI_MIN_WINDOW_BITS: 10;
        readonly BROTLI_MAX_WINDOW_BITS: 24;
        readonly BROTLI_DEFAULT_WINDOW: 22;
    };

    const zlib: typeof import("node:zlib");
    export default zlib;
}

declare module "zlib" {
    export * from "node:zlib";
    export { default } from "node:zlib";
}
