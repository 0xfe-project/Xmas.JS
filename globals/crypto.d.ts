// The global `crypto`, `Crypto`, `SubtleCrypto` and `CryptoKey` (runtime/js/crypto.js).
//
// globalThis.crypto is the node:crypto module object itself, so it has Node's createHash,
// randomBytes, ... as own properties, but it inherits from Crypto.prototype: `crypto instanceof
// Crypto` holds and `crypto.subtle` is the one SubtleCrypto object (the same one as
// `require('node:crypto').webcrypto.subtle`).
//
// SubtleCrypto implements digest (SHA-1, SHA-256, SHA-384, SHA-512) and HMAC (generateKey,
// importKey and exportKey in "raw" or "jwk", sign, verify). Every other method exists and rejects
// with a NotSupportedError DOMException, as does any other algorithm or key format.
// See runtime/docs/webcrypto.md.

/** The digest names subtle.digest and HMAC accept (matched case-insensitively). */
type HashAlgorithmIdentifier = "SHA-1" | "SHA-256" | "SHA-384" | "SHA-512" | (string & {}) | Algorithm;

interface Algorithm {
    name: string;
}

interface KeyAlgorithm {
    name: string;
}

/** `{ name: "HMAC", hash }`, for generateKey and importKey. `length` is in bits. */
interface HmacImportParams extends Algorithm {
    hash: HashAlgorithmIdentifier;
    length?: number;
}

interface HmacKeyGenParams extends Algorithm {
    hash: HashAlgorithmIdentifier;
    length?: number;
}

/** A CryptoKey's `algorithm` for an HMAC key. */
interface HmacKeyAlgorithm extends KeyAlgorithm {
    hash: KeyAlgorithm;
    length: number;
}

type AlgorithmIdentifier = Algorithm | string;
type KeyFormat = "raw" | "jwk" | "pkcs8" | "spki";
type KeyType = "secret" | "private" | "public";
type KeyUsage = "sign" | "verify" | "encrypt" | "decrypt" | "deriveBits" | "deriveKey" | "wrapKey" | "unwrapKey";

interface JsonWebKey {
    kty?: string;
    k?: string;
    alg?: string;
    use?: string;
    key_ops?: string[];
    ext?: boolean;
    [member: string]: unknown;
}

/** A key from subtle.generateKey or subtle.importKey. Not constructible. */
interface CryptoKey {
    readonly type: KeyType;
    readonly extractable: boolean;
    readonly algorithm: KeyAlgorithm;
    readonly usages: KeyUsage[];
}

declare var CryptoKey: {
    readonly prototype: CryptoKey;
};

/** `crypto.subtle`. Not constructible; there is one instance. */
interface SubtleCrypto {
    /** SHA-1, SHA-256, SHA-384 or SHA-512 of the bytes `data` views. Anything else rejects (NotSupportedError). */
    digest(algorithm: HashAlgorithmIdentifier, data: BufferSource): Promise<ArrayBuffer>;
    /** HMAC only. */
    generateKey(algorithm: HmacKeyGenParams, extractable: boolean, keyUsages: readonly KeyUsage[]): Promise<CryptoKey>;
    /** HMAC only, from "raw" bytes or a "jwk" (`kty: "oct"`). */
    importKey(
        format: "jwk",
        keyData: JsonWebKey,
        algorithm: HmacImportParams,
        extractable: boolean,
        keyUsages: readonly KeyUsage[],
    ): Promise<CryptoKey>;
    importKey(
        format: Exclude<KeyFormat, "jwk">,
        keyData: BufferSource,
        algorithm: HmacImportParams,
        extractable: boolean,
        keyUsages: readonly KeyUsage[],
    ): Promise<CryptoKey>;
    exportKey(format: "jwk", key: CryptoKey): Promise<JsonWebKey>;
    exportKey(format: Exclude<KeyFormat, "jwk">, key: CryptoKey): Promise<ArrayBuffer>;
    /** HMAC only. */
    sign(algorithm: AlgorithmIdentifier, key: CryptoKey, data: BufferSource): Promise<ArrayBuffer>;
    /** HMAC only; compares in constant time. */
    verify(algorithm: AlgorithmIdentifier, key: CryptoKey, signature: BufferSource, data: BufferSource): Promise<boolean>;
    /** Not implemented: always rejects with a NotSupportedError DOMException. */
    encrypt(algorithm: AlgorithmIdentifier, key: CryptoKey, data: BufferSource): Promise<never>;
    /** Not implemented: always rejects with a NotSupportedError DOMException. */
    decrypt(algorithm: AlgorithmIdentifier, key: CryptoKey, data: BufferSource): Promise<never>;
    /** Not implemented: always rejects with a NotSupportedError DOMException. */
    deriveBits(algorithm: AlgorithmIdentifier, baseKey: CryptoKey, length?: number | null): Promise<never>;
    /** Not implemented: always rejects with a NotSupportedError DOMException. */
    deriveKey(
        algorithm: AlgorithmIdentifier,
        baseKey: CryptoKey,
        derivedKeyType: AlgorithmIdentifier,
        extractable: boolean,
        keyUsages: readonly KeyUsage[],
    ): Promise<never>;
    /** Not implemented: always rejects with a NotSupportedError DOMException. */
    wrapKey(format: KeyFormat, key: CryptoKey, wrappingKey: CryptoKey, wrapAlgorithm: AlgorithmIdentifier): Promise<never>;
    /** Not implemented: always rejects with a NotSupportedError DOMException. */
    unwrapKey(
        format: KeyFormat,
        wrappedKey: BufferSource,
        unwrappingKey: CryptoKey,
        unwrapAlgorithm: AlgorithmIdentifier,
        unwrappedKeyAlgorithm: AlgorithmIdentifier,
        extractable: boolean,
        keyUsages: readonly KeyUsage[],
    ): Promise<never>;
}

declare var SubtleCrypto: {
    readonly prototype: SubtleCrypto;
};

/** The Web Crypto interface: what `node:crypto`'s `webcrypto` is. Not constructible. */
interface Crypto {
    readonly subtle: SubtleCrypto;
    getRandomValues: typeof import("node:crypto").getRandomValues;
    randomUUID: typeof import("node:crypto").randomUUID;
}

declare var Crypto: {
    readonly prototype: Crypto;
};

/** The shape of `globalThis.crypto`: a Crypto that is also the node:crypto module object. */
interface XmasGlobalCrypto extends Crypto {
    constants: typeof import("node:crypto").constants;
    createHash: typeof import("node:crypto").createHash;
    createHmac: typeof import("node:crypto").createHmac;
    hash: typeof import("node:crypto").hash;
    hkdfSync: typeof import("node:crypto").hkdfSync;
    hkdf: typeof import("node:crypto").hkdf;
    randomBytes: typeof import("node:crypto").randomBytes;
    randomFillSync: typeof import("node:crypto").randomFillSync;
    randomInt: typeof import("node:crypto").randomInt;
    timingSafeEqual: typeof import("node:crypto").timingSafeEqual;
    createCipheriv: typeof import("node:crypto").createCipheriv;
    createDecipheriv: typeof import("node:crypto").createDecipheriv;
    getCiphers: typeof import("node:crypto").getCiphers;
    getHashes: typeof import("node:crypto").getHashes;
    KeyObject: typeof import("node:crypto").KeyObject;
    createPublicKey: typeof import("node:crypto").createPublicKey;
    createPrivateKey: typeof import("node:crypto").createPrivateKey;
    createSecretKey: typeof import("node:crypto").createSecretKey;
    generateKeyPairSync: typeof import("node:crypto").generateKeyPairSync;
    publicEncrypt: typeof import("node:crypto").publicEncrypt;
    privateDecrypt: typeof import("node:crypto").privateDecrypt;
    sign: typeof import("node:crypto").sign;
    verify: typeof import("node:crypto").verify;
    webcrypto: Crypto;
}

/** The node:crypto module object, installed as a global; inherits from Crypto.prototype. */
declare var crypto: XmasGlobalCrypto;
