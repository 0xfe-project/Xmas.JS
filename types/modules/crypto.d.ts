// node:crypto (runtime/js/crypto.js, runtime/src/modules/crypto.rs).
//
// A small, honest subset of Node's crypto: hashes and HMACs (md5, sha1, sha256, sha384, sha512),
// AES-256-GCM only for ciphers, random numbers, and `webcrypto.subtle` with digest and HMAC (see
// globals/crypto.d.ts). No KeyObject, sign/verify, pbkdf2, scrypt, Diffie-Hellman or X509.

declare module "node:crypto" {
    /** The digest names `createHash`, `createHmac` and `hash` accept (case-insensitive). */
    export type HashAlgorithm =
        | "md5"
        | "sha1"
        | "sha-1"
        | "sha256"
        | "sha-256"
        | "sha384"
        | "sha-384"
        | "sha512"
        | "sha-512";

    /** The one cipher Xmas.JS implements. */
    export type CipherGCMTypes = "aes-256-gcm";

    /** Encodings Buffer understands, used for string input and string output. */
    export type Encoding =
        | "utf8"
        | "utf-8"
        | "hex"
        | "base64"
        | "base64url"
        | "latin1"
        | "binary"
        | "ascii"
        | "utf16le"
        | "utf-16le"
        | "ucs2"
        | "ucs-2";

    /** Encodings a digest can be rendered in. */
    export type BinaryToTextEncoding = "hex" | "base64" | "base64url" | "latin1" | "binary";

    /** Bytes accepted as input: a string (utf8 unless an encoding is given) or binary data. */
    export type BinaryLike = string | ArrayBuffer | ArrayBufferView;

    /** Typed arrays `getRandomValues` fills. */
    export type RandomValuesArray =
        | Int8Array
        | Uint8Array
        | Uint8ClampedArray
        | Int16Array
        | Uint16Array
        | Int32Array
        | Uint32Array
        | BigInt64Array
        | BigUint64Array;

    /** A running hash, from `createHash`. */
    export interface Hash {
        /** The algorithm name, lower-cased. */
        readonly algorithm: string;
        /** Feeds data in; a string is decoded with `inputEncoding` (default utf8). Throws after `digest`. */
        update(data: BinaryLike, inputEncoding?: Encoding): this;
        /** Finishes the hash. Without an encoding the digest is a Buffer. Throws if called twice. */
        digest(): Buffer;
        digest(encoding: BinaryToTextEncoding): string;
        /** A copy of the current state that can be continued independently. */
        copy(): Hash;
    }

    /** A running HMAC, from `createHmac`. */
    export interface Hmac {
        /** The algorithm name, lower-cased. */
        readonly algorithm: string;
        /** Feeds data in; a string is decoded with `inputEncoding` (default utf8). Throws after `digest`. */
        update(data: BinaryLike, inputEncoding?: Encoding): this;
        /** Finishes the HMAC. Without an encoding the digest is a Buffer. Throws if called twice. */
        digest(): Buffer;
        digest(encoding: BinaryToTextEncoding): string;
    }

    /**
     * An AES-256-GCM encryptor, from `createCipheriv`. Not a stream: `update` only collects the
     * input and always returns an empty Buffer; `final` encrypts everything at once and returns the
     * whole ciphertext.
     */
    export interface CipherGCM {
        readonly algorithm: CipherGCMTypes;
        /** Collects plaintext. Always returns an empty Buffer. Throws after `final`. */
        update(data: BinaryLike, inputEncoding?: Encoding): Buffer;
        /** Encrypts all collected plaintext; returns the ciphertext (without the tag). Throws if called twice. */
        final(): Buffer;
        final(outputEncoding: Encoding): string;
        /** The 16-byte authentication tag. Throws before `final`. */
        getAuthTag(): Buffer;
        /** Not implemented: always throws an Error with code `ENOTSUP` (no additional authenticated data). */
        setAAD(buffer: ArrayBufferView, options?: unknown): never;
        /** A no-op (GCM has no padding); returns this. */
        setAutoPadding(autoPadding?: boolean): this;
    }

    /**
     * An AES-256-GCM decryptor, from `createDecipheriv`. `update` only collects the input and
     * returns an empty Buffer; `final` checks the tag and returns the whole plaintext.
     */
    export interface DecipherGCM {
        readonly algorithm: CipherGCMTypes;
        /** Sets the expected 16-byte tag; must be called before `final`. */
        setAuthTag(buffer: ArrayBuffer | ArrayBufferView): this;
        /** Collects ciphertext. Always returns an empty Buffer. Throws after `final`. */
        update(data: BinaryLike, inputEncoding?: Encoding): Buffer;
        /**
         * Decrypts and verifies everything collected. Throws if `setAuthTag` was never called, or
         * "aes-256-gcm: the auth tag did not verify" for a wrong key, iv or tampered input.
         */
        final(): Buffer;
        final(outputEncoding: Encoding): string;
        /** Not implemented: always throws an Error with code `ENOTSUP`. */
        setAAD(buffer: ArrayBufferView, options?: unknown): never;
        /** A no-op (GCM has no padding); returns this. */
        setAutoPadding(autoPadding?: boolean): this;
    }

    /** The type of `webcrypto`: the global Web Crypto interface. */
    export type Webcrypto = globalThis.Crypto;

    /**
     * Starts a hash. Supports md5, sha1, sha256, sha384, sha512 (also `sha-256` style names);
     * anything else throws `TypeError: Digest method not supported`.
     */
    export function createHash(algorithm: HashAlgorithm | (string & {})): Hash;

    /**
     * Starts an HMAC with the same algorithms as `createHash`; a string key is utf8.
     * Unsupported algorithms throw `TypeError: Hmac method not supported`.
     */
    export function createHmac(algorithm: HashAlgorithm | (string & {}), key: BinaryLike): Hmac;

    /**
     * One-shot hash of `data` (a string is utf8).
     *
     * Unlike Node, the default output is a Buffer, not a hex string: pass `"hex"` for Node's default.
     */
    export function hash(algorithm: HashAlgorithm | (string & {}), data: BinaryLike): Buffer;
    export function hash(
        algorithm: HashAlgorithm | (string & {}),
        data: BinaryLike,
        outputEncoding: BinaryToTextEncoding,
    ): string;

    /**
     * Creates an AES-256-GCM cipher. Only `"aes-256-gcm"` is implemented: any other algorithm
     * throws an Error with code `ENOTSUP`. `key` must be 32 bytes and `iv` 12 bytes (checked at
     * `final`). The options bag of Node (authTagLength) is not read; the tag is always 16 bytes.
     */
    export function createCipheriv(
        algorithm: CipherGCMTypes,
        key: ArrayBuffer | ArrayBufferView | string,
        iv: ArrayBuffer | ArrayBufferView | string,
    ): CipherGCM;

    /**
     * Creates an AES-256-GCM decipher. Only `"aes-256-gcm"` is implemented: any other algorithm
     * throws an Error with code `ENOTSUP`. `key` must be 32 bytes and `iv` 12 bytes.
     */
    export function createDecipheriv(
        algorithm: CipherGCMTypes,
        key: ArrayBuffer | ArrayBufferView | string,
        iv: ArrayBuffer | ArrayBufferView | string,
    ): DecipherGCM;

    /** The ciphers available: always `["aes-256-gcm"]`. */
    export function getCiphers(): string[];

    /** Hash algorithm names supported by `createHash` and `createHmac`. */
    export function getHashes(): string[];

    /** `size` cryptographically secure random bytes, synchronously. No callback form. */
    export function randomBytes(size: number): Buffer;

    /**
     * Fills `buffer` (from byte `offset`, `size` bytes) with random bytes and returns it.
     * Offsets and sizes are counted in elements, so use a Uint8Array or Buffer.
     */
    export function randomFillSync<T extends Uint8Array>(buffer: T, offset?: number, size?: number): T;

    /** A random RFC 4122 version 4 UUID string. The options argument of Node is not read. */
    export function randomUUID(): `${string}-${string}-${string}-${string}-${string}`;

    /**
     * A uniform random integer in `[min, max)` (or `[0, max)` with one argument). Throws a
     * RangeError unless both are integers with `max > min`. No callback form.
     */
    export function randomInt(max: number): number;
    export function randomInt(min: number, max: number): number;

    /** Fills an integer typed array with random values and returns it. No 65536-byte quota is enforced. */
    export function getRandomValues<T extends RandomValuesArray>(array: T): T;

    /** Compares two equal-length byte sequences in constant time; throws a RangeError on different lengths. */
    export function timingSafeEqual(a: ArrayBuffer | ArrayBufferView, b: ArrayBuffer | ArrayBufferView): boolean;

    /** A Crypto instance: getRandomValues, randomUUID and `subtle` (the same object as `globalThis.crypto.subtle`). */
    export var webcrypto: Webcrypto;

    /** The one SubtleCrypto object; `webcrypto.subtle` and `globalThis.crypto.subtle` are this object. */
    export var subtle: SubtleCrypto;

    /** The module object; the same object as `globalThis.crypto`. */
    const crypto: XmasGlobalCrypto;
    export default crypto;
}

declare module "crypto" {
    export * from "node:crypto";
    export { default } from "node:crypto";
}
