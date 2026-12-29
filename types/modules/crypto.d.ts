// node:crypto (runtime/js/crypto.js, runtime/src/modules/crypto/).
//
// Hashes and HMACs (md5, sha1, sha256, sha384, sha512), HKDF (hkdfSync, hkdf), random numbers,
// AES-256-GCM and AES-128/192/256-CBC ciphers, KeyObject / key generation (RSA, EC P-256/P-384,
// Ed25519, X25519), RSA publicEncrypt/privateDecrypt (OAEP and PKCS#1 v1.5), one-shot sign/verify
// (RSA PKCS#1 v1.5 and PSS, ECDSA DER and IEEE-P1363, Ed25519), crypto constants, and
// `webcrypto.subtle` with digest and HMAC (see globals/crypto.d.ts). No pbkdf2, scrypt, Diffie-Hellman
// or X509.

declare module "node:crypto" {
    /** The digest names `createHash`, `createHmac`, `hash`, `hkdfSync` and `hkdf` accept (case-insensitive). */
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

    /** The GCM cipher Xmas.JS implements. */
    export type CipherGCMTypes = "aes-256-gcm";

    /** The CBC ciphers Xmas.JS implements. */
    export type CipherCBCTypes = "aes-128-cbc" | "aes-192-cbc" | "aes-256-cbc";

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

    /** Kinds of `KeyObject`. */
    export type KeyObjectType = "secret" | "public" | "private";

    /** Asymmetric key types supported by `KeyObject` and `generateKeyPairSync`. */
    export type KeyType = "rsa" | "ec" | "ed25519" | "x25519";

    /** Key serialization formats supported by `KeyObject.export()` and `createPublicKey`/`createPrivateKey`. */
    export type KeyFormat = "pem" | "der";

    /** ECDSA signature encoding. */
    export type DSAEncoding = "der" | "ieee-p1363";

    /** Options passed to `KeyObject.export()`. */
    export interface KeyExportOptions<T extends KeyFormat = KeyFormat> {
        type: "pkcs1" | "spki" | "pkcs8" | "sec1";
        format: T;
    }

    /** Key metadata exposed on `KeyObject.asymmetricKeyDetails`. */
    export interface AsymmetricKeyDetails {
        modulusLength?: number;
        publicExponent?: bigint;
        namedCurve?: string;
    }

    /** Represents a symmetric or asymmetric key. Not directly constructible. */
    export class KeyObject {
        private constructor();
        readonly type: KeyObjectType;
        readonly asymmetricKeyType: KeyType | undefined;
        readonly asymmetricKeyDetails: AsymmetricKeyDetails | undefined;
        readonly symmetricKeySize: number | undefined;
        export(): Buffer;
        export(options: { format?: "buffer" }): Buffer;
        export(options: KeyExportOptions<"pem">): string;
        export(options: KeyExportOptions<"der">): Buffer;
        export(options: KeyExportOptions): string | Buffer;
        equals(otherKeyObject: KeyObject): boolean;
    }

    /** Key descriptor accepted by `createPublicKey`. */
    export interface PublicKeyInput {
        key: string | ArrayBuffer | ArrayBufferView | KeyObject;
        format?: KeyFormat;
        type?: "pkcs1" | "spki";
        encoding?: Encoding;
    }

    /** Key descriptor accepted by `createPrivateKey`. */
    export interface PrivateKeyInput {
        key: string | ArrayBuffer | ArrayBufferView | KeyObject;
        format?: KeyFormat;
        type?: "pkcs1" | "pkcs8" | "sec1";
        encoding?: Encoding;
    }

    export type KeyLike = string | ArrayBuffer | ArrayBufferView | KeyObject;

    /** Options for `generateKeyPairSync("rsa", options)`. */
    export interface RsaKeyPairOptions<
        PubF extends KeyFormat | undefined = undefined,
        PrivF extends KeyFormat | undefined = undefined,
    > {
        modulusLength: number;
        publicExponent?: number;
        publicKeyEncoding?: PubF extends KeyFormat ? KeyExportOptions<PubF> : never;
        privateKeyEncoding?: PrivF extends KeyFormat ? KeyExportOptions<PrivF> : never;
    }

    /** Options for `generateKeyPairSync("ec", options)`. */
    export interface EcKeyPairOptions<
        PubF extends KeyFormat | undefined = undefined,
        PrivF extends KeyFormat | undefined = undefined,
    > {
        namedCurve: "P-256" | "prime256v1" | "secp256r1" | "P-384" | "secp384r1" | (string & {});
        publicKeyEncoding?: PubF extends KeyFormat ? KeyExportOptions<PubF> : never;
        privateKeyEncoding?: PrivF extends KeyFormat ? KeyExportOptions<PrivF> : never;
    }

    /** Options for `generateKeyPairSync("ed25519" | "x25519", options)`. */
    export interface EdwardsKeyPairOptions<
        PubF extends KeyFormat | undefined = undefined,
        PrivF extends KeyFormat | undefined = undefined,
    > {
        publicKeyEncoding?: PubF extends KeyFormat ? KeyExportOptions<PubF> : never;
        privateKeyEncoding?: PrivF extends KeyFormat ? KeyExportOptions<PrivF> : never;
    }

    /** Options bag for `publicEncrypt`. */
    export interface RsaPublicKey {
        key: KeyLike;
        padding?: number;
        oaepHash?: HashAlgorithm | (string & {});
        oaepLabel?: BinaryLike;
        format?: KeyFormat;
        type?: "pkcs1" | "spki";
        encoding?: Encoding;
    }

    /** Options bag for `privateDecrypt`. */
    export interface RsaPrivateKey {
        key: KeyLike;
        padding?: number;
        oaepHash?: HashAlgorithm | (string & {});
        oaepLabel?: BinaryLike;
        format?: KeyFormat;
        type?: "pkcs1" | "pkcs8" | "sec1";
        encoding?: Encoding;
    }

    /** Options bag for `sign`. */
    export interface SignKeyObjectInput {
        key: KeyObject;
        padding?: number;
        saltLength?: number;
        dsaEncoding?: DSAEncoding;
    }

    /** Options bag for `sign` with PEM/DER key bytes. */
    export interface SignPrivateKeyInput {
        key: string | ArrayBuffer | ArrayBufferView | KeyObject;
        format?: KeyFormat;
        type?: "pkcs1" | "pkcs8" | "sec1";
        encoding?: Encoding;
        padding?: number;
        saltLength?: number;
        dsaEncoding?: DSAEncoding;
    }

    /** Options bag for `verify`. */
    export interface VerifyKeyObjectInput {
        key: KeyObject;
        padding?: number;
        saltLength?: number;
        dsaEncoding?: DSAEncoding;
    }

    /** Options bag for `verify` with PEM/DER key bytes. */
    export interface VerifyPublicKeyInput {
        key: string | ArrayBuffer | ArrayBufferView | KeyObject;
        format?: KeyFormat;
        type?: "pkcs1" | "spki";
        encoding?: Encoding;
        padding?: number;
        saltLength?: number;
        dsaEncoding?: DSAEncoding;
    }

    /** Standard Node 24 crypto constants subset. */
    export interface CryptoConstants {
        readonly RSA_PKCS1_PADDING: 1;
        readonly RSA_SSLV23_PADDING: 2;
        readonly RSA_NO_PADDING: 3;
        readonly RSA_PKCS1_OAEP_PADDING: 4;
        readonly RSA_X931_PADDING: 5;
        readonly RSA_PKCS1_PSS_PADDING: 6;
        readonly RSA_PSS_SALTLEN_DIGEST: -1;
        readonly RSA_PSS_SALTLEN_MAX_SIGN: -2;
        readonly RSA_PSS_SALTLEN_AUTO: -2;
        readonly POINT_CONVERSION_COMPRESSED: 2;
        readonly POINT_CONVERSION_UNCOMPRESSED: 4;
        readonly POINT_CONVERSION_HYBRID: 6;
        readonly DH_CHECK_P_NOT_PRIME: 1;
        readonly DH_CHECK_P_NOT_SAFE_PRIME: 2;
        readonly DH_UNABLE_TO_CHECK_GENERATOR: 4;
        readonly DH_NOT_SUITABLE_GENERATOR: 8;
        readonly TLS1_VERSION: 769;
        readonly TLS1_1_VERSION: 770;
        readonly TLS1_2_VERSION: 771;
        readonly TLS1_3_VERSION: 772;
    }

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

    /** A streaming AES-CBC cipher, from `createCipheriv`. */
    export interface Cipher {
        readonly algorithm: CipherCBCTypes;
        update(data: ArrayBuffer | ArrayBufferView, inputEncoding?: undefined): Buffer;
        update(data: ArrayBuffer | ArrayBufferView, inputEncoding: Encoding | undefined, outputEncoding: Encoding): string;
        update(data: string, inputEncoding?: Encoding): Buffer;
        update(data: string, inputEncoding: Encoding | undefined, outputEncoding: Encoding): string;
        final(): Buffer;
        final(outputEncoding: Encoding): string;
        setAutoPadding(autoPadding?: boolean): this;
    }

    /** A streaming AES-CBC decipher, from `createDecipheriv`. */
    export interface Decipher {
        readonly algorithm: CipherCBCTypes;
        update(data: ArrayBuffer | ArrayBufferView, inputEncoding?: undefined): Buffer;
        update(data: ArrayBuffer | ArrayBufferView, inputEncoding: Encoding | undefined, outputEncoding: Encoding): string;
        update(data: string, inputEncoding?: Encoding): Buffer;
        update(data: string, inputEncoding: Encoding | undefined, outputEncoding: Encoding): string;
        final(): Buffer;
        final(outputEncoding: Encoding): string;
        setAutoPadding(autoPadding?: boolean): this;
    }

    /**
     * An AES-256-GCM encryptor, from `createCipheriv`. Not a stream: `update` only collects the
     * input and always returns an empty Buffer; `final` encrypts everything at once and returns the
     * whole ciphertext.
     */
    export interface CipherGCM {
        readonly algorithm: CipherGCMTypes;
        /** Collects plaintext. Always returns an empty Buffer (or empty string if `outputEncoding` is set). */
        update(data: BinaryLike, inputEncoding?: Encoding): Buffer;
        update(data: BinaryLike, inputEncoding: Encoding | undefined, outputEncoding: Encoding): string;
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
        /** Collects ciphertext. Always returns an empty Buffer (or empty string if `outputEncoding` is set). */
        update(data: BinaryLike, inputEncoding?: Encoding): Buffer;
        update(data: BinaryLike, inputEncoding: Encoding | undefined, outputEncoding: Encoding): string;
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

    /** Standard crypto constants (RSA padding/saltlen, EC point conversion, TLS versions). */
    export const constants: CryptoConstants;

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
     * Synchronous RFC 5869 HKDF key derivation. Returns an `ArrayBuffer` (matching Node 24).
     */
    export function hkdfSync(
        digest: HashAlgorithm | (string & {}),
        ikm: BinaryLike | KeyObject,
        salt: BinaryLike,
        info: BinaryLike,
        keylen: number,
    ): ArrayBuffer;

    /**
     * Asynchronous RFC 5869 HKDF key derivation. Calls `callback(err, derivedKey)` with an `ArrayBuffer`.
     */
    export function hkdf(
        digest: HashAlgorithm | (string & {}),
        ikm: BinaryLike | KeyObject,
        salt: BinaryLike,
        info: BinaryLike,
        keylen: number,
        callback: (err: Error | null, derivedKey: ArrayBuffer) => void,
    ): void;

    /**
     * Creates an AES-256-GCM or AES-128/192/256-CBC cipher. Any other algorithm throws an Error
     * with code `ENOTSUP`.
     */
    export function createCipheriv(
        algorithm: CipherGCMTypes,
        key: ArrayBuffer | ArrayBufferView | string | KeyObject,
        iv: ArrayBuffer | ArrayBufferView | string,
    ): CipherGCM;
    export function createCipheriv(
        algorithm: CipherCBCTypes,
        key: ArrayBuffer | ArrayBufferView | string | KeyObject,
        iv: ArrayBuffer | ArrayBufferView | string,
    ): Cipher;

    /**
     * Creates an AES-256-GCM or AES-128/192/256-CBC decipher. Any other algorithm throws an Error
     * with code `ENOTSUP`.
     */
    export function createDecipheriv(
        algorithm: CipherGCMTypes,
        key: ArrayBuffer | ArrayBufferView | string | KeyObject,
        iv: ArrayBuffer | ArrayBufferView | string,
    ): DecipherGCM;
    export function createDecipheriv(
        algorithm: CipherCBCTypes,
        key: ArrayBuffer | ArrayBufferView | string | KeyObject,
        iv: ArrayBuffer | ArrayBufferView | string,
    ): Decipher;

    /** The ciphers available: `["aes-128-cbc", "aes-192-cbc", "aes-256-cbc", "aes-256-gcm"]`. */
    export function getCiphers(): string[];

    /** Hash algorithm names supported by `createHash` and `createHmac`. */
    export function getHashes(): string[];

    /** Creates a `KeyObject` representing a secret key. */
    export function createSecretKey(key: ArrayBuffer | ArrayBufferView): KeyObject;
    export function createSecretKey(key: string, encoding: Encoding): KeyObject;

    /** Creates a `KeyObject` representing a public key from PEM, DER, or a `KeyObject`. */
    export function createPublicKey(key: KeyLike | PublicKeyInput): KeyObject;

    /** Creates a `KeyObject` representing a private key from PEM, DER, or a `KeyObject`. */
    export function createPrivateKey(key: KeyLike | PrivateKeyInput): KeyObject;

    /** Generates an asymmetric key pair synchronously for `"rsa"`, `"ec"`, `"ed25519"`, or `"x25519"`. */
    export function generateKeyPairSync(
        type: "rsa",
        options: {
            modulusLength: number;
            publicExponent?: number;
            publicKeyEncoding: KeyExportOptions<"pem">;
            privateKeyEncoding: KeyExportOptions<"pem">;
        },
    ): { publicKey: string; privateKey: string };
    export function generateKeyPairSync(
        type: "rsa",
        options: {
            modulusLength: number;
            publicExponent?: number;
            publicKeyEncoding: KeyExportOptions<"der">;
            privateKeyEncoding: KeyExportOptions<"der">;
        },
    ): { publicKey: Buffer; privateKey: Buffer };
    export function generateKeyPairSync(
        type: "rsa",
        options: {
            modulusLength: number;
            publicExponent?: number;
            publicKeyEncoding: KeyExportOptions;
            privateKeyEncoding: KeyExportOptions;
        },
    ): { publicKey: string | Buffer; privateKey: string | Buffer };
    export function generateKeyPairSync(
        type: "rsa",
        options: { modulusLength: number; publicExponent?: number },
    ): { publicKey: KeyObject; privateKey: KeyObject };
    export function generateKeyPairSync(
        type: "ec",
        options: {
            namedCurve: string;
            publicKeyEncoding: KeyExportOptions<"pem">;
            privateKeyEncoding: KeyExportOptions<"pem">;
        },
    ): { publicKey: string; privateKey: string };
    export function generateKeyPairSync(
        type: "ec",
        options: {
            namedCurve: string;
            publicKeyEncoding: KeyExportOptions<"der">;
            privateKeyEncoding: KeyExportOptions<"der">;
        },
    ): { publicKey: Buffer; privateKey: Buffer };
    export function generateKeyPairSync(
        type: "ec",
        options: {
            namedCurve: string;
            publicKeyEncoding: KeyExportOptions;
            privateKeyEncoding: KeyExportOptions;
        },
    ): { publicKey: string | Buffer; privateKey: string | Buffer };
    export function generateKeyPairSync(
        type: "ec",
        options: { namedCurve: string },
    ): { publicKey: KeyObject; privateKey: KeyObject };
    export function generateKeyPairSync(
        type: "ed25519" | "x25519",
        options: {
            publicKeyEncoding: KeyExportOptions<"pem">;
            privateKeyEncoding: KeyExportOptions<"pem">;
        },
    ): { publicKey: string; privateKey: string };
    export function generateKeyPairSync(
        type: "ed25519" | "x25519",
        options: {
            publicKeyEncoding: KeyExportOptions<"der">;
            privateKeyEncoding: KeyExportOptions<"der">;
        },
    ): { publicKey: Buffer; privateKey: Buffer };
    export function generateKeyPairSync(
        type: "ed25519" | "x25519",
        options: {
            publicKeyEncoding: KeyExportOptions;
            privateKeyEncoding: KeyExportOptions;
        },
    ): { publicKey: string | Buffer; privateKey: string | Buffer };
    export function generateKeyPairSync(
        type: "ed25519" | "x25519",
        options?: Record<string, never>,
    ): { publicKey: KeyObject; privateKey: KeyObject };

    /** Encrypts `buffer` using an RSA public key (default OAEP with SHA-1, or PKCS#1 v1.5). */
    export function publicEncrypt(key: KeyLike | RsaPublicKey, buffer: BinaryLike): Buffer;

    /** Decrypts `buffer` using an RSA private key (default OAEP with SHA-1, or PKCS#1 v1.5). */
    export function privateDecrypt(key: KeyLike | RsaPrivateKey, buffer: BinaryLike): Buffer;

    /** Signs `data` using RSA (PKCS#1 v1.5 / PSS), ECDSA (P-256 / P-384), or Ed25519. */
    export function sign(
        algorithm: string | null | undefined,
        data: BinaryLike,
        key: KeyLike | SignKeyObjectInput | SignPrivateKeyInput,
    ): Buffer;
    export function sign(
        algorithm: string | null | undefined,
        data: BinaryLike,
        key: KeyLike | SignKeyObjectInput | SignPrivateKeyInput,
        callback: (err: Error | null, data: Buffer) => void,
    ): void;

    /** Verifies `signature` over `data` using RSA (PKCS#1 v1.5 / PSS), ECDSA (P-256 / P-384), or Ed25519. */
    export function verify(
        algorithm: string | null | undefined,
        data: BinaryLike,
        key: KeyLike | VerifyKeyObjectInput | VerifyPublicKeyInput,
        signature: BinaryLike,
    ): boolean;
    export function verify(
        algorithm: string | null | undefined,
        data: BinaryLike,
        key: KeyLike | VerifyKeyObjectInput | VerifyPublicKeyInput,
        signature: BinaryLike,
        callback: (err: Error | null, result: boolean) => void,
    ): void;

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
