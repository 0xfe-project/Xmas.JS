# Web Crypto

`globalThis.crypto.subtle`, `require('node:crypto').webcrypto.subtle` and
`require('node:crypto').subtle` are one `SubtleCrypto` object (runtime/js/crypto.js). The hashing
and HMAC underneath are the RustCrypto code `createHash` and `createHmac` already use, so the
bytes match Node's.

## What is implemented

| Method | Algorithms | Formats |
| --- | --- | --- |
| `digest` | SHA-1, SHA-256, SHA-384, SHA-512 | |
| `generateKey` | HMAC (hash SHA-1/256/384/512, optional `length` in bits) | |
| `importKey` | HMAC | `raw`, `jwk` (`kty: "oct"`) |
| `exportKey` | HMAC | `raw`, `jwk` |
| `sign` / `verify` | HMAC (verify compares in constant time) | |

`crypto.getRandomValues` and `crypto.randomUUID` are there too, on the global and on `webcrypto`.

Algorithm names are matched case-insensitively and may be a string or an object with a `name`
(`'sha-256'`, `{ name: 'SHA-256' }`). Data may be an `ArrayBuffer`, any TypedArray or a
`DataView`; only the bytes the view covers are read (its `byteOffset` and `byteLength`), and they
are copied when the call is made. Every method returns a promise: a bad argument rejects, it never
throws synchronously.

## What is not

`encrypt`, `decrypt`, `deriveBits`, `deriveKey`, `wrapKey` and `unwrapKey` exist (feature checks
see functions) and reject with a `NotSupportedError` `DOMException`. So does any algorithm outside
the table (AES-*, RSA-*, ECDSA, Ed25519, PBKDF2, HKDF, ...) and the `spki`/`pkcs8` formats.
`getRandomValues` does not enforce the 65536-byte quota.

## Shape

- `Crypto`, `SubtleCrypto` and `CryptoKey` are globals; `new` on any of them throws a TypeError.
- `crypto.subtle instanceof SubtleCrypto`; `subtle` is a getter on `Crypto.prototype`.
- `globalThis.crypto` is the node:crypto module object (so `crypto.createHash` keeps working) whose
  prototype is `Crypto.prototype`, so `crypto instanceof Crypto` holds. `webcrypto` is a separate,
  plain `Crypto` instance: unlike Node, `webcrypto !== globalThis.crypto`, but they share `subtle`.
- Keys carry `type`, `extractable`, `algorithm` (`{ name: 'HMAC', hash: { name }, length }`) and
  `usages`; using a key for a usage it lacks, or exporting a non-extractable key, rejects with
  `InvalidAccessError`.
