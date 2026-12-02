// The global `crypto` and `Crypto` (runtime/js/crypto.js).
//
// globalThis.crypto is NOT a Web Crypto object: it is the node:crypto module object itself, so it
// has getRandomValues and randomUUID as in browsers plus Node's createHash, randomBytes, ... but
// no `subtle`. `Crypto` is only `{ prototype: crypto }`: it cannot be constructed and
// `crypto instanceof Crypto` throws (its prototype is not a function).

/** The shape of `globalThis.crypto`: every export of node:crypto. */
interface Crypto {
    createHash: typeof import("node:crypto").createHash;
    createHmac: typeof import("node:crypto").createHmac;
    hash: typeof import("node:crypto").hash;
    randomBytes: typeof import("node:crypto").randomBytes;
    randomFillSync: typeof import("node:crypto").randomFillSync;
    randomUUID: typeof import("node:crypto").randomUUID;
    randomInt: typeof import("node:crypto").randomInt;
    getRandomValues: typeof import("node:crypto").getRandomValues;
    timingSafeEqual: typeof import("node:crypto").timingSafeEqual;
    createCipheriv: typeof import("node:crypto").createCipheriv;
    createDecipheriv: typeof import("node:crypto").createDecipheriv;
    getCiphers: typeof import("node:crypto").getCiphers;
    /** `{ getRandomValues, randomUUID }`; no `subtle`. */
    webcrypto: import("node:crypto").Webcrypto;
}

/** Only a holder of `prototype` (the crypto object); not a constructor. */
declare var Crypto: {
    readonly prototype: Crypto;
};

/** The node:crypto module object, installed as a global. */
declare var crypto: Crypto;
