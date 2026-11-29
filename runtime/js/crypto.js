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
    webcrypto: { getRandomValues, randomUUID },
  };

  globalThis.crypto = crypto;
  globalThis.Crypto = { prototype: crypto };
  globalThis.__crypto_module = crypto;
})();
