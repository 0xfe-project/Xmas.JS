(function () {
  const bytesOf = (data, encoding) => typeof data === 'string'
    ? Buffer.from(data, encoding || 'utf8')
    : Buffer.from(data);
  // The digest returns an ArrayBuffer; convert to a string using encoding if requested, otherwise it is a Buffer
  const out = (buffer, encoding) => {
    const buf = Buffer.from(buffer);
    if (!encoding) return buf;
    return buf.toString(String(encoding).toLowerCase());
  };

  class Hash {
    constructor(algorithm) {
      this.algorithm = String(algorithm).toLowerCase();
      this.__id = __hash_new(this.algorithm);
      if (!this.__id) throw new TypeError(`Digest method not supported: ${algorithm}`);
      this.__closed = false;
    }
    update(data, encoding) {
      if (this.__closed) throw new Error('Hash has already been digested');
      __hash_update(this.__id, bytesOf(data, encoding));
      return this;
    }
    digest(encoding) {
      if (this.__closed) throw new Error('Hash has already been digested');
      this.__closed = true;
      return out(__hash_digest(this.__id), encoding);
    }
    copy() {
      const clone = Object.create(Hash.prototype);
      clone.algorithm = this.algorithm;
      clone.__id = __hash_copy(this.__id);
      clone.__closed = false;
      return clone;
    }
  }

  class Hmac {
    constructor(algorithm, key) {
      this.algorithm = String(algorithm).toLowerCase();
      this.__id = __hmac_new(this.algorithm, bytesOf(key));
      if (!this.__id) throw new TypeError(`Hmac method not supported: ${algorithm}`);
      this.__closed = false;
    }
    update(data, encoding) {
      if (this.__closed) throw new Error('Hmac has already been digested');
      __hmac_update(this.__id, bytesOf(data, encoding));
      return this;
    }
    digest(encoding) {
      if (this.__closed) throw new Error('Hmac has already been digested');
      this.__closed = true;
      return out(__hmac_digest(this.__id), encoding);
    }
  }

  const randomBytes = (size) => Buffer.from(__random_bytes(Number(size)));

  const randomFillSync = (view, offset, size) => {
    const start = offset === undefined ? 0 : Number(offset);
    const length = size === undefined ? view.length - start : Number(size);
    const filled = randomBytes(length);
    view.set(filled, start);
    return view;
  };

  const randomUUID = () => __random_uuid();

  const randomInt = (min, max) => {
    let low = Number(min);
    let high = max === undefined ? low : Number(max);
    if (max === undefined) { low = 0; }
    if (!Number.isInteger(low) || !Number.isInteger(high) || high <= low) {
      throw new RangeError('randomInt: invalid range');
    }
    return __random_int(low, high);
  };

  const getRandomValues = (view) => {
    const filled = randomBytes(view.BYTES_PER_ELEMENT * view.length);
    new Uint8Array(view.buffer, view.byteOffset, view.byteLength).set(filled);
    return view;
  };

  const timingSafeEqual = (a, b) => {
    const left = Buffer.from(a);
    const right = Buffer.from(b);
    if (left.length !== right.length) {
      throw new RangeError('timingSafeEqual: the two inputs have different lengths');
    }
    let diff = 0;
    for (let i = 0; i < left.length; i += 1) diff |= left[i] ^ right[i];
    return diff === 0;
  };

  const hash = (algorithm, data, encoding) => out(__hash_once(String(algorithm).toLowerCase(), bytesOf(data)), encoding);

  // createCipheriv / createDecipheriv: AES-256-GCM, which is the one cipher eta seals its stored
  // credentials with. update() collects and final() does the work in one call, because the tag is
  // over the whole message: a GCM caller cannot get a useful partial output anyway. Any other
  // algorithm is refused by name rather than quietly treated as AES.
  const GCM = 'aes-256-gcm';

  class Cipher {
    constructor(algorithm, key, iv) {
      if (String(algorithm).toLowerCase() !== GCM) {
        const error = new Error('createCipheriv: only ' + GCM + ' is implemented, got ' + algorithm);
        error.code = 'ENOTSUP';
        throw error;
      }
      this.algorithm = GCM;
      this.__key = Buffer.from(key);
      this.__iv = Buffer.from(iv);
      this.__parts = [];
      this.__tag = null;
      this.__done = false;
    }

    update(data, encoding) {
      if (this.__done) throw new Error('Cipher: update after final');
      this.__parts.push(bytesOf(data, encoding));
      return Buffer.alloc(0);
    }

    final(encoding) {
      if (this.__done) throw new Error('Cipher: final called twice');
      this.__done = true;
      const plain = Buffer.concat(this.__parts);
      const sealed = Buffer.from(__crypto_gcm_encrypt(this.__key, this.__iv, plain));
      this.__tag = sealed.subarray(sealed.length - 16);
      const body = sealed.subarray(0, sealed.length - 16);
      return encoding ? body.toString(String(encoding)) :body;
    }

    getAuthTag() {
      if (this.__tag === null) throw new Error('Cipher: getAuthTag before final');
      return this.__tag;
    }

    setAAD() {
      const error = new Error('Cipher: setAAD is not implemented (no additional authenticated data)');
      error.code = 'ENOTSUP';
      throw error;
    }

    // Padding is a block-cipher concern; GCM has none, so this is Node's no-op shape.
    setAutoPadding() {
      return this;
    }
  }

  class Decipher {
    constructor(algorithm, key, iv) {
      if (String(algorithm).toLowerCase() !== GCM) {
        const error = new Error('createDecipheriv: only ' + GCM + ' is implemented, got ' + algorithm);
        error.code = 'ENOTSUP';
        throw error;
      }
      this.algorithm = GCM;
      this.__key = Buffer.from(key);
      this.__iv = Buffer.from(iv);
      this.__parts = [];
      this.__tag = null;
      this.__done = false;
    }

    setAuthTag(tag) {
      this.__tag = Buffer.from(tag);
      return this;
    }

    update(data, encoding) {
      if (this.__done) throw new Error('Decipher: update after final');
      this.__parts.push(bytesOf(data, encoding));
      return Buffer.alloc(0);
    }

    final(encoding) {
      if (this.__done) throw new Error('Decipher: final called twice');
      this.__done = true;
      if (this.__tag === null) throw new Error('Decipher: setAuthTag was never called');
      const sealed = Buffer.concat([...this.__parts, this.__tag]);
      const plain = Buffer.from(__crypto_gcm_decrypt(this.__key, this.__iv, sealed));
      return encoding ? plain.toString(String(encoding)) : plain;
    }

    setAAD() {
      const error = new Error('Decipher: setAAD is not implemented (no additional authenticated data)');
      error.code = 'ENOTSUP';
      throw error;
    }

    setAutoPadding() {
      return this;
    }
  }

  const createCipheriv = (algorithm, key, iv) => new Cipher(algorithm, key, iv);
  const createDecipheriv = (algorithm, key, iv) => new Decipher(algorithm, key, iv);
  // What this realm actually has, so a caller can check instead of guessing.
  const getCiphers = () => [GCM];

  // ---- Web Crypto: Crypto, SubtleCrypto, CryptoKey.
  //
  // What is implemented (see runtime/docs/webcrypto.md): digest with SHA-1/256/384/512, and HMAC
  // through generateKey, importKey('raw' | 'jwk'), exportKey('raw' | 'jwk'), sign and verify.
  // Every other method or algorithm rejects with a NotSupportedError DOMException. The hashing is
  // the same Rust code createHash and createHmac use, so the bytes match Node's.
  const domError = (message, name) => new globalThis.DOMException(message, name);
  const notSupported = (what) => domError(`${what} is not supported`, 'NotSupportedError');
  const illegal = () => new TypeError('Illegal constructor');
  const token = Symbol('internal');

  const DIGESTS = { 'SHA-1': 'sha1', 'SHA-256': 'sha256', 'SHA-384': 'sha384', 'SHA-512': 'sha512' };
  // Block sizes in bits: the default HMAC key length per the spec.
  const BLOCK_BITS = { 'SHA-1': 512, 'SHA-256': 512, 'SHA-384': 1024, 'SHA-512': 1024 };
  const KNOWN = ['SHA-1', 'SHA-256', 'SHA-384', 'SHA-512', 'HMAC'];

  // WebIDL AlgorithmIdentifier: a string or an object with a `name`, matched case-insensitively.
  // Returns the canonical name plus the dictionary, or throws the error the spec asks for.
  const normalize = (algorithm) => {
    let dict;
    if (typeof algorithm === 'string') dict = { name: algorithm };
    else if (algorithm !== null && typeof algorithm === 'object') dict = algorithm;
    else throw new TypeError('Algorithm must be a string or an object with a name');
    if (dict.name === undefined) throw new TypeError("Algorithm: 'name' is required");
    const upper = String(dict.name).toUpperCase();
    const name = KNOWN.find((known) => known === upper);
    if (!name) throw notSupported(`Algorithm '${dict.name}'`);
    return { name, dict };
  };

  const normalizeHash = (hash) => {
    if (hash === undefined) throw new TypeError("HMAC: 'hash' is required");
    const { name } = normalize(hash);
    if (!DIGESTS[name]) throw notSupported(`Hash '${name}'`);
    return name;
  };

  // BufferSource → a private copy of exactly the viewed bytes (the spec copies at call time).
  const bufferSource = (data, what) => {
    if (data instanceof ArrayBuffer) return new Uint8Array(data.slice(0));
    if (ArrayBuffer.isView(data)) {
      return new Uint8Array(data.buffer, data.byteOffset, data.byteLength).slice();
    }
    if (typeof SharedArrayBuffer === 'function' && data instanceof SharedArrayBuffer) {
      return new Uint8Array(data).slice();
    }
    throw new TypeError(`${what} must be an ArrayBuffer, a TypedArray or a DataView`);
  };

  const freshBuffer = (bytes) => {
    const view = new Uint8Array(bytes.byteLength);
    view.set(new Uint8Array(bytes));
    return view.buffer;
  };

  const hmacBytes = (hash, key, data) => {
    const id = __hmac_new(DIGESTS[hash], key);
    if (!id) throw notSupported(`HMAC with ${hash}`);
    __hmac_update(id, data);
    return new Uint8Array(__hmac_digest(id));
  };

  const base64url = {
    encode: (bytes) => Buffer.from(bytes).toString('base64url'),
    decode: (text) => new Uint8Array(Buffer.from(String(text), 'base64url')),
  };
  const JWK_ALG = { 'SHA-1': 'HS1', 'SHA-256': 'HS256', 'SHA-384': 'HS384', 'SHA-512': 'HS512' };

  const keys = new WeakMap();

  class CryptoKey {
    constructor() { throw illegal(); }
    get type() { return slot(this).type; }
    get extractable() { return slot(this).extractable; }
    get algorithm() { return slot(this).algorithm; }
    get usages() { return slot(this).usages; }
  }
  Object.defineProperty(CryptoKey.prototype, Symbol.toStringTag, { value: 'CryptoKey', configurable: true });

  function slot(key) {
    const internal = keys.get(key);
    if (!internal) throw new TypeError('Illegal invocation: not a CryptoKey');
    return internal;
  }

  const HMAC_USAGES = ['sign', 'verify'];
  const checkUsages = (usages, allowed) => {
    const list = Array.from(usages, String);
    for (const usage of list) {
      if (!allowed.includes(usage)) throw domError(`Unsupported key usage '${usage}'`, 'SyntaxError');
    }
    if (list.length === 0) throw domError('Key usages must not be empty', 'SyntaxError');
    return allowed.filter((usage) => list.includes(usage));
  };

  const makeHmacKey = (secret, hash, length, extractable, usages) => {
    const key = Object.create(CryptoKey.prototype);
    keys.set(key, {
      type: 'secret',
      extractable: Boolean(extractable),
      algorithm: Object.freeze({ name: 'HMAC', hash: Object.freeze({ name: hash }), length }),
      usages: Object.freeze(usages),
      secret,
    });
    return key;
  };

  const hmacLength = (dict, available) => {
    if (dict.length === undefined) return available;
    const length = Number(dict.length);
    if (!Number.isInteger(length) || length <= 0) throw domError('HMAC: invalid length', 'DataError');
    if (available !== undefined && (length > available || length <= available - 8)) {
      throw domError('HMAC: length does not match the key data', 'DataError');
    }
    return length;
  };

  const brands = new WeakSet();
  const brand = (self) => {
    if (!brands.has(self)) throw new TypeError('Illegal invocation: not a SubtleCrypto');
  };
  const usable = (key, algorithmName, usage) => {
    const internal = slot(key);
    if (internal.algorithm.name !== algorithmName) {
      throw domError(`Key algorithm is ${internal.algorithm.name}, not ${algorithmName}`, 'InvalidAccessError');
    }
    if (!internal.usages.includes(usage)) {
      throw domError(`Key usages do not include '${usage}'`, 'InvalidAccessError');
    }
    return internal;
  };

  class SubtleCrypto {
    constructor() { throw illegal(); }

    async digest(algorithm, data) {
      brand(this);
      const { name } = normalize(algorithm);
      if (!DIGESTS[name]) throw notSupported(`digest with '${name}'`);
      const bytes = bufferSource(data, 'digest: data');
      return freshBuffer(__hash_once(DIGESTS[name], bytes));
    }

    async generateKey(algorithm, extractable, keyUsages) {
      brand(this);
      const { name, dict } = normalize(algorithm);
      if (name !== 'HMAC') throw notSupported(`generateKey with '${name}'`);
      const hash = normalizeHash(dict.hash);
      const usages = checkUsages(keyUsages, HMAC_USAGES);
      const length = dict.length === undefined ? BLOCK_BITS[hash] : hmacLength(dict);
      const secret = new Uint8Array(__random_bytes(Math.ceil(length / 8)));
      if (length % 8) secret[secret.length - 1] &= 0xff << (8 - (length % 8));
      return makeHmacKey(secret, hash, length, extractable, usages);
    }

    async importKey(format, keyData, algorithm, extractable, keyUsages) {
      brand(this);
      format = String(format);
      const { name, dict } = normalize(algorithm);
      if (name !== 'HMAC') throw notSupported(`importKey with '${name}'`);
      const hash = normalizeHash(dict.hash);
      const usages = checkUsages(keyUsages, HMAC_USAGES);
      let secret;
      if (format === 'raw') {
        secret = bufferSource(keyData, 'importKey: keyData');
      } else if (format === 'jwk') {
        if (keyData === null || typeof keyData !== 'object' || ArrayBuffer.isView(keyData) || keyData instanceof ArrayBuffer) {
          throw new TypeError('importKey: a jwk must be an object');
        }
        if (keyData.kty !== 'oct' || typeof keyData.k !== 'string') throw domError('JWK: kty must be oct with k', 'DataError');
        if (keyData.alg !== undefined && keyData.alg !== JWK_ALG[hash]) throw domError(`JWK: alg must be ${JWK_ALG[hash]}`, 'DataError');
        if (keyData.use !== undefined && keyData.use !== 'sig') throw domError("JWK: use must be 'sig'", 'DataError');
        if (keyData.ext === false && extractable) throw domError('JWK: ext is false but extractable was requested', 'DataError');
        secret = base64url.decode(keyData.k);
      } else {
        throw notSupported(`importKey format '${format}'`);
      }
      if (secret.length === 0) throw domError('HMAC: the key must not be empty', 'DataError');
      const length = hmacLength(dict, secret.length * 8);
      return makeHmacKey(secret, hash, length, extractable, usages);
    }

    async exportKey(format, key) {
      brand(this);
      format = String(format);
      const internal = slot(key);
      if (internal.algorithm.name !== 'HMAC') throw notSupported(`exportKey of '${internal.algorithm.name}'`);
      if (format !== 'raw' && format !== 'jwk') throw notSupported(`exportKey format '${format}'`);
      if (!internal.extractable) throw domError('The key is not extractable', 'InvalidAccessError');
      if (format === 'raw') return freshBuffer(internal.secret);
      return {
        kty: 'oct',
        k: base64url.encode(internal.secret),
        alg: JWK_ALG[internal.algorithm.hash.name],
        key_ops: [...internal.usages],
        ext: internal.extractable,
      };
    }

    async sign(algorithm, key, data) {
      brand(this);
      const { name } = normalize(algorithm);
      const bytes = bufferSource(data, 'sign: data');
      if (name !== 'HMAC') throw notSupported(`sign with '${name}'`);
      const internal = usable(key, name, 'sign');
      return freshBuffer(hmacBytes(internal.algorithm.hash.name, internal.secret, bytes));
    }

    async verify(algorithm, key, signature, data) {
      brand(this);
      const { name } = normalize(algorithm);
      const expected = bufferSource(signature, 'verify: signature');
      const bytes = bufferSource(data, 'verify: data');
      if (name !== 'HMAC') throw notSupported(`verify with '${name}'`);
      const internal = usable(key, name, 'verify');
      const actual = hmacBytes(internal.algorithm.hash.name, internal.secret, bytes);
      if (actual.length !== expected.length) return false;
      let diff = 0;
      for (let i = 0; i < actual.length; i += 1) diff |= actual[i] ^ expected[i];
      return diff === 0;
    }
  }

  // The rest of the interface exists so feature checks see a function, and each one rejects the
  // way the spec says an unrecognised algorithm does.
  const unsupported = {
    encrypt: ['algorithm', 'key', 'data'],
    decrypt: ['algorithm', 'key', 'data'],
    deriveBits: ['algorithm', 'baseKey', 'length'],
    deriveKey: ['algorithm', 'baseKey', 'derivedKeyType', 'extractable', 'keyUsages'],
    wrapKey: ['format', 'key', 'wrappingKey', 'wrapAlgorithm'],
    unwrapKey: ['format', 'wrappedKey', 'unwrappingKey', 'unwrapAlgorithm', 'unwrappedKeyAlgorithm', 'extractable', 'keyUsages'],
  };
  for (const [method, params] of Object.entries(unsupported)) {
    const fn = {
      async [method]() {
        brand(this);
        throw notSupported(`SubtleCrypto.${method}`);
      },
    }[method];
    Object.defineProperty(fn, 'length', { value: params.length });
    Object.defineProperty(SubtleCrypto.prototype, method, {
      value: fn, writable: true, enumerable: true, configurable: true,
    });
  }
  // WebIDL operations are enumerable; class methods are not by default.
  for (const method of ['digest', 'generateKey', 'importKey', 'exportKey', 'sign', 'verify']) {
    Object.defineProperty(SubtleCrypto.prototype, method, { enumerable: true });
  }
  Object.defineProperty(SubtleCrypto.prototype, Symbol.toStringTag, { value: 'SubtleCrypto', configurable: true });

  const subtle = Object.create(SubtleCrypto.prototype);
  brands.add(subtle);

  class Crypto {
    constructor() { throw illegal(); }
    get subtle() { return subtle; }
    getRandomValues(array) { return getRandomValues(array); }
    randomUUID() { return randomUUID(); }
  }
  for (const member of ['subtle', 'getRandomValues', 'randomUUID']) {
    Object.defineProperty(Crypto.prototype, member, { enumerable: true });
  }
  Object.defineProperty(Crypto.prototype, Symbol.toStringTag, { value: 'Crypto', configurable: true });

  // node:crypto's webcrypto: a real Crypto instance.
  const webcrypto = Object.create(Crypto.prototype);

  const crypto = {
    createHash: (algorithm) => new Hash(algorithm),
    createHmac: (algorithm, key) => new Hmac(algorithm, key),
    hash,
    randomBytes,
    randomFillSync,
    randomUUID,
    randomInt,
    getRandomValues,
    timingSafeEqual,
    createCipheriv,
    createDecipheriv,
    getCiphers,
    getHashes: () => ['md5', 'sha1', 'sha256', 'sha384', 'sha512'],
    webcrypto,
    subtle,
  };
  // globalThis.crypto stays the node:crypto module object (createHash and friends are reached
  // through it), but it inherits from Crypto.prototype so `crypto instanceof Crypto` holds and it
  // reads like a Web Crypto object: getRandomValues, randomUUID and the same `subtle`.
  Object.setPrototypeOf(crypto, Crypto.prototype);

  globalThis.crypto = crypto;
  for (const [name, value] of [['Crypto', Crypto], ['SubtleCrypto', SubtleCrypto], ['CryptoKey', CryptoKey]]) {
    Object.defineProperty(globalThis, name, { value, writable: true, enumerable: false, configurable: true });
  }
  globalThis.__crypto_module = crypto;
})();
