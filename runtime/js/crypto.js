(function () {
  const bytesOf = (data, encoding) => {
    if (typeof data === 'string') return Buffer.from(data, encoding || 'utf8');
    if (ArrayBuffer.isView(data)) {
      return Buffer.from(data.buffer, data.byteOffset, data.byteLength);
    }
    if (data instanceof ArrayBuffer) return Buffer.from(data);
    if (typeof SharedArrayBuffer === 'function' && data instanceof SharedArrayBuffer) {
      return Buffer.from(data);
    }
    return Buffer.from(data);
  };
  // The digest returns an ArrayBuffer; convert to a string using encoding if requested, otherwise it is a Buffer
  const out = (buffer, encoding) => {
    const buf = Buffer.from(buffer);
    if (!encoding) return buf;
    return buf.toString(String(encoding).toLowerCase());
  };

  const constants = Object.freeze({
    RSA_PKCS1_PADDING: 1,
    RSA_SSLV23_PADDING: 2,
    RSA_NO_PADDING: 3,
    RSA_PKCS1_OAEP_PADDING: 4,
    RSA_X931_PADDING: 5,
    RSA_PKCS1_PSS_PADDING: 6,
    RSA_PSS_SALTLEN_DIGEST: -1,
    RSA_PSS_SALTLEN_MAX_SIGN: -2,
    RSA_PSS_SALTLEN_AUTO: -2,
    POINT_CONVERSION_COMPRESSED: 2,
    POINT_CONVERSION_UNCOMPRESSED: 4,
    POINT_CONVERSION_HYBRID: 6,
    DH_CHECK_P_NOT_PRIME: 1,
    DH_CHECK_P_NOT_SAFE_PRIME: 2,
    DH_UNABLE_TO_CHECK_GENERATOR: 4,
    DH_NOT_SUITABLE_GENERATOR: 8,
    TLS1_VERSION: 769,
    TLS1_1_VERSION: 770,
    TLS1_2_VERSION: 771,
    TLS1_3_VERSION: 772,
  });

  const unsupportedError = (message) => {
    const error = new Error(message);
    error.code = 'ENOTSUP';
    return error;
  };

  // ---- KeyObject & key creation / generation ------------------------------------------------

  const keySlots = new WeakMap();
  const isKeyObject = (value) => value !== null && typeof value === 'object' && keySlots.has(value);

  function keySlot(key) {
    const slot = keySlots.get(key);
    if (!slot) throw new TypeError('Illegal invocation: not a KeyObject');
    return slot;
  }

  class KeyObject {
    constructor() {
      throw new TypeError("The argument 'type' is invalid. Received undefined");
    }
    get type() {
      return keySlot(this).type;
    }
    get asymmetricKeyType() {
      return keySlot(this).asymmetricKeyType;
    }
    get asymmetricKeyDetails() {
      return keySlot(this).asymmetricKeyDetails;
    }
    get symmetricKeySize() {
      return keySlot(this).symmetricKeySize;
    }
    export(options) {
      const slot = keySlot(this);
      if (slot.type === 'secret') {
        if (options === undefined) {
          return Buffer.from(__crypto_key_export(slot.id, 'buffer', ''));
        }
        if (options === null || typeof options !== 'object') {
          throw new TypeError('The "options" argument must be of type object.');
        }
        if (options.format !== undefined && options.format !== 'buffer') {
          throw new TypeError(`The property 'options.format' is invalid. Received ${options.format}`);
        }
        return Buffer.from(__crypto_key_export(slot.id, 'buffer', ''));
      }
      if (options === null || typeof options !== 'object') {
        throw new TypeError('The "options" argument must be of type object.');
      }
      if (options.cipher !== undefined || options.passphrase !== undefined) {
        throw unsupportedError('KeyObject.export: encrypted key export is not supported');
      }
      if (options.format !== 'pem' && options.format !== 'der') {
        throw new TypeError(`The property 'options.format' is invalid. Received ${options.format}`);
      }
      if (typeof options.type !== 'string' || !options.type) {
        throw new TypeError(`The property 'options.type' is invalid. Received ${options.type}`);
      }
      const exported = __crypto_key_export(slot.id, options.format, options.type);
      return options.format === 'der' ? Buffer.from(exported) : exported;
    }
    equals(other) {
      const slot = keySlot(this);
      if (!isKeyObject(other)) {
        throw new TypeError('The "otherKeyObject" argument must be an instance of KeyObject.');
      }
      return __crypto_key_equals(slot.id, keySlots.get(other).id);
    }
  }
  Object.defineProperty(KeyObject.prototype, Symbol.toStringTag, { value: 'KeyObject', configurable: true });

  const wrapKeyObject = (id) => {
    const info = JSON.parse(__crypto_key_info(id));
    let asymmetricKeyDetails;
    if (info.type !== 'secret') {
      if (info.asymmetricKeyType === 'rsa') {
        asymmetricKeyDetails = Object.freeze({
          modulusLength: info.modulusLength,
          publicExponent: BigInt('0x' + info.publicExponentHex),
        });
      } else if (info.asymmetricKeyType === 'ec') {
        asymmetricKeyDetails = Object.freeze({
          namedCurve: info.namedCurve,
        });
      } else {
        asymmetricKeyDetails = Object.freeze({});
      }
    }
    const obj = Object.create(KeyObject.prototype);
    keySlots.set(obj, {
      id,
      type: info.type,
      asymmetricKeyType: info.asymmetricKeyType,
      asymmetricKeyDetails,
      symmetricKeySize: info.symmetricKeySize,
    });
    return obj;
  };

  const isPlainKeyOptions = (value) => (
    value !== null &&
    typeof value === 'object' &&
    !isKeyObject(value) &&
    !ArrayBuffer.isView(value) &&
    !(value instanceof ArrayBuffer) &&
    !(typeof SharedArrayBuffer === 'function' && value instanceof SharedArrayBuffer)
  );

  const createSecretKey = (key, encoding) => {
    const raw = typeof key === 'string' ? Buffer.from(key, encoding || 'utf8') : bytesOf(key);
    return wrapKeyObject(__crypto_key_create_secret(raw));
  };

  const resolveKeyObject = (input, role) => {
    if (isKeyObject(input)) {
      const slot = keySlots.get(input);
      if (role === 'public') {
        if (slot.type === 'public') return input;
        if (slot.type === 'private') return wrapKeyObject(__crypto_key_from_private(slot.id));
        throw new TypeError('Invalid key type: expected public or private KeyObject');
      }
      if (slot.type === 'private') return input;
      throw new TypeError('Invalid key type: expected private KeyObject');
    }
    if (isPlainKeyOptions(input)) {
      if (input.passphrase !== undefined) {
        throw unsupportedError('Encrypted private keys (passphrase) are not supported');
      }
      if (isKeyObject(input.key)) {
        return resolveKeyObject(input.key, role);
      }
      const format = input.format === undefined ? 'pem' : String(input.format).toLowerCase();
      if (format === 'jwk') {
        throw unsupportedError('JWK format is not supported');
      }
      const type = input.type === undefined ? '' : String(input.type).toLowerCase();
      if (format === 'der' && !type) {
        throw new TypeError("The property 'key.type' is required for DER format");
      }
      const raw = typeof input.key === 'string'
        ? Buffer.from(input.key, input.encoding || 'utf8')
        : bytesOf(input.key);
      const id = role === 'public'
        ? __crypto_key_create_public(raw, format, type)
        : __crypto_key_create_private(raw, format, type);
      return wrapKeyObject(id);
    }
    const raw = bytesOf(input);
    const id = role === 'public'
      ? __crypto_key_create_public(raw, 'pem', '')
      : __crypto_key_create_private(raw, 'pem', '');
    return wrapKeyObject(id);
  };

  const createPublicKey = (key) => resolveKeyObject(key, 'public');
  const createPrivateKey = (key) => resolveKeyObject(key, 'private');

  const generateKeyPairSync = (type, options) => {
    const keyType = String(type).toLowerCase();
    const opts = options || {};
    let pubId;
    let privId;
    if (keyType === 'rsa') {
      const modulusLength = Number(opts.modulusLength);
      if (!Number.isInteger(modulusLength)) {
        throw new TypeError("The property 'options.modulusLength' must be an integer");
      }
      const publicExponent = opts.publicExponent === undefined ? 0x10001 : Number(opts.publicExponent);
      if (!Number.isInteger(publicExponent)) {
        throw new TypeError("The property 'options.publicExponent' must be an integer");
      }
      [pubId, privId] = JSON.parse(__crypto_generate_keypair('rsa', '', modulusLength, publicExponent));
    } else if (keyType === 'ec') {
      if (typeof opts.namedCurve !== 'string' || !opts.namedCurve) {
        throw new TypeError("The property 'options.namedCurve' must be a string");
      }
      [pubId, privId] = JSON.parse(__crypto_generate_keypair('ec', opts.namedCurve, 0, 0));
    } else if (keyType === 'ed25519' || keyType === 'x25519') {
      [pubId, privId] = JSON.parse(__crypto_generate_keypair(keyType, '', 0, 0));
    } else {
      throw new TypeError(`Unsupported key type: ${type}`);
    }
    let publicKey = wrapKeyObject(pubId);
    let privateKey = wrapKeyObject(privId);
    if (opts.publicKeyEncoding !== undefined) {
      publicKey = publicKey.export(opts.publicKeyEncoding);
    }
    if (opts.privateKeyEncoding !== undefined) {
      privateKey = privateKey.export(opts.privateKeyEncoding);
    }
    return { publicKey, privateKey };
  };

  // ---- Hash / HMAC / HKDF -------------------------------------------------------------------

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

  const secretBytesOf = (key, name) => {
    if (isKeyObject(key)) {
      const slot = keySlots.get(key);
      if (slot.type !== 'secret') {
        throw new TypeError(`${name}: KeyObject must be of type 'secret'`);
      }
      return Buffer.from(__crypto_key_export(slot.id, 'buffer', ''));
    }
    return bytesOf(key);
  };

  const hkdfSync = (digest, ikm, salt, info, keylen) => {
    if (typeof keylen !== 'number' || !Number.isInteger(keylen) || keylen < 0 || keylen > Number.MAX_SAFE_INTEGER) {
      const err = new RangeError(
        `The value of "length" is out of range. It must be >= 0 && <= ${Number.MAX_SAFE_INTEGER}. Received ${keylen}`
      );
      err.code = 'ERR_OUT_OF_RANGE';
      throw err;
    }
    return __crypto_hkdf(String(digest), secretBytesOf(ikm, 'hkdfSync'), bytesOf(salt), bytesOf(info), keylen);
  };

  const hkdf = (digest, ikm, salt, info, keylen, callback) => {
    if (typeof callback !== 'function') {
      throw new TypeError('The "callback" argument must be of type function.');
    }
    try {
      const derived = hkdfSync(digest, ikm, salt, info, keylen);
      queueMicrotask(() => callback(null, derived));
    } catch (error) {
      queueMicrotask(() => callback(error));
    }
  };

  // ---- Random & timingSafeEqual -------------------------------------------------------------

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
    const left = bytesOf(a);
    const right = bytesOf(b);
    if (left.length !== right.length) {
      throw new RangeError('timingSafeEqual: the two inputs have different lengths');
    }
    let diff = 0;
    for (let i = 0; i < left.length; i += 1) diff |= left[i] ^ right[i];
    return diff === 0;
  };

  const hash = (algorithm, data, encoding) => out(__hash_once(String(algorithm).toLowerCase(), bytesOf(data)), encoding);

  // ---- Symmetric ciphers: AES-128/192/256-CBC and AES-256-GCM -------------------------------

  const GCM = 'aes-256-gcm';
  const CBC_CIPHERS = ['aes-128-cbc', 'aes-192-cbc', 'aes-256-cbc'];
  const ALL_CIPHERS = [...CBC_CIPHERS, GCM];

  class Cipher {
    constructor(algorithm, key, iv) {
      const alg = String(algorithm).toLowerCase();
      if (alg === GCM) {
        this.algorithm = GCM;
        this.__mode = 'gcm';
        this.__key = secretBytesOf(key, 'createCipheriv');
        this.__iv = bytesOf(iv);
        this.__parts = [];
        this.__tag = null;
        this.__done = false;
        return;
      }
      if (CBC_CIPHERS.includes(alg)) {
        this.algorithm = alg;
        this.__mode = 'cbc';
        this.__id = __crypto_cbc_new(alg, true, secretBytesOf(key, 'createCipheriv'), bytesOf(iv));
        this.__done = false;
        return;
      }
      throw unsupportedError(
        `createCipheriv: supported ciphers are ${ALL_CIPHERS.join(', ')}, got ${algorithm}`
      );
    }

    update(data, inputEncoding, outputEncoding) {
      if (this.__done) throw new Error('Cipher: update after final');
      const chunk = bytesOf(data, inputEncoding);
      if (this.__mode === 'gcm') {
        this.__parts.push(chunk);
        return outputEncoding ? '' : Buffer.alloc(0);
      }
      const produced = Buffer.from(__crypto_cbc_update(this.__id, chunk));
      return outputEncoding ? produced.toString(String(outputEncoding).toLowerCase()) : produced;
    }

    final(encoding) {
      if (this.__done) throw new Error('Cipher: final called twice');
      this.__done = true;
      if (this.__mode === 'gcm') {
        const plain = Buffer.concat(this.__parts);
        const sealed = Buffer.from(__crypto_gcm_encrypt(this.__key, this.__iv, plain));
        this.__tag = sealed.subarray(sealed.length - 16);
        const body = sealed.subarray(0, sealed.length - 16);
        return encoding ? body.toString(String(encoding).toLowerCase()) : body;
      }
      const tail = Buffer.from(__crypto_cbc_final(this.__id));
      return encoding ? tail.toString(String(encoding).toLowerCase()) : tail;
    }

    getAuthTag() {
      if (this.__mode !== 'gcm') throw new Error('Cipher: getAuthTag is only supported for GCM ciphers');
      if (this.__tag === null) throw new Error('Cipher: getAuthTag before final');
      return this.__tag;
    }

    setAAD() {
      throw unsupportedError('Cipher: setAAD is not implemented (no additional authenticated data)');
    }

    setAutoPadding(autoPadding = true) {
      if (this.__mode === 'cbc' && !this.__done) {
        __crypto_cbc_set_auto_padding(this.__id, Boolean(autoPadding));
      }
      return this;
    }
  }

  class Decipher {
    constructor(algorithm, key, iv) {
      const alg = String(algorithm).toLowerCase();
      if (alg === GCM) {
        this.algorithm = GCM;
        this.__mode = 'gcm';
        this.__key = secretBytesOf(key, 'createDecipheriv');
        this.__iv = bytesOf(iv);
        this.__parts = [];
        this.__tag = null;
        this.__done = false;
        return;
      }
      if (CBC_CIPHERS.includes(alg)) {
        this.algorithm = alg;
        this.__mode = 'cbc';
        this.__id = __crypto_cbc_new(alg, false, secretBytesOf(key, 'createDecipheriv'), bytesOf(iv));
        this.__done = false;
        return;
      }
      throw unsupportedError(
        `createDecipheriv: supported ciphers are ${ALL_CIPHERS.join(', ')}, got ${algorithm}`
      );
    }

    setAuthTag(tag) {
      if (this.__mode !== 'gcm') throw new Error('Decipher: setAuthTag is only supported for GCM ciphers');
      this.__tag = bytesOf(tag);
      return this;
    }

    update(data, inputEncoding, outputEncoding) {
      if (this.__done) throw new Error('Decipher: update after final');
      const chunk = bytesOf(data, inputEncoding);
      if (this.__mode === 'gcm') {
        this.__parts.push(chunk);
        return outputEncoding ? '' : Buffer.alloc(0);
      }
      const produced = Buffer.from(__crypto_cbc_update(this.__id, chunk));
      return outputEncoding ? produced.toString(String(outputEncoding).toLowerCase()) : produced;
    }

    final(encoding) {
      if (this.__done) throw new Error('Decipher: final called twice');
      this.__done = true;
      if (this.__mode === 'gcm') {
        if (this.__tag === null) throw new Error('Decipher: setAuthTag was never called');
        const sealed = Buffer.concat([...this.__parts, this.__tag]);
        const plain = Buffer.from(__crypto_gcm_decrypt(this.__key, this.__iv, sealed));
        return encoding ? plain.toString(String(encoding).toLowerCase()) : plain;
      }
      const tail = Buffer.from(__crypto_cbc_final(this.__id));
      return encoding ? tail.toString(String(encoding).toLowerCase()) : tail;
    }

    setAAD() {
      throw unsupportedError('Decipher: setAAD is not implemented (no additional authenticated data)');
    }

    setAutoPadding(autoPadding = true) {
      if (this.__mode === 'cbc' && !this.__done) {
        __crypto_cbc_set_auto_padding(this.__id, Boolean(autoPadding));
      }
      return this;
    }
  }

  const createCipheriv = (algorithm, key, iv) => new Cipher(algorithm, key, iv);
  const createDecipheriv = (algorithm, key, iv) => new Decipher(algorithm, key, iv);
  const getCiphers = () => [...ALL_CIPHERS];

  // ---- RSA publicEncrypt / privateDecrypt ---------------------------------------------------

  const publicEncrypt = (key, buffer) => {
    const opts = isPlainKeyOptions(key) ? key : {};
    const keyObj = resolveKeyObject(key, 'public');
    const padding = opts.padding === undefined ? constants.RSA_PKCS1_OAEP_PADDING : Number(opts.padding);
    const oaepHash = opts.oaepHash === undefined ? 'sha1' : String(opts.oaepHash);
    const oaepLabel = opts.oaepLabel === undefined ? Buffer.alloc(0) : bytesOf(opts.oaepLabel);
    return Buffer.from(
      __crypto_public_encrypt(keySlots.get(keyObj).id, bytesOf(buffer), padding, oaepHash, oaepLabel)
    );
  };

  const privateDecrypt = (key, buffer) => {
    const opts = isPlainKeyOptions(key) ? key : {};
    const keyObj = resolveKeyObject(key, 'private');
    const padding = opts.padding === undefined ? constants.RSA_PKCS1_OAEP_PADDING : Number(opts.padding);
    const oaepHash = opts.oaepHash === undefined ? 'sha1' : String(opts.oaepHash);
    const oaepLabel = opts.oaepLabel === undefined ? Buffer.alloc(0) : bytesOf(opts.oaepLabel);
    return Buffer.from(
      __crypto_private_decrypt(keySlots.get(keyObj).id, bytesOf(buffer), padding, oaepHash, oaepLabel)
    );
  };

  // ---- One-shot sign / verify ---------------------------------------------------------------

  const runSign = (algorithm, data, key) => {
    const alg = algorithm === null || algorithm === undefined ? '' : String(algorithm);
    const opts = isPlainKeyOptions(key) ? key : {};
    const keyObj = resolveKeyObject(key, 'private');
    const padding = opts.padding === undefined ? constants.RSA_PKCS1_PADDING : Number(opts.padding);
    const saltLength = opts.saltLength === undefined ? constants.RSA_PSS_SALTLEN_MAX_SIGN : Number(opts.saltLength);
    if (!Number.isInteger(saltLength)) {
      throw new TypeError("The property 'key.saltLength' must be an integer");
    }
    const dsaEncoding = opts.dsaEncoding === undefined ? 'der' : String(opts.dsaEncoding);
    return Buffer.from(
      __crypto_sign(alg, bytesOf(data), keySlots.get(keyObj).id, padding, saltLength, dsaEncoding)
    );
  };

  const sign = (algorithm, data, key, callback) => {
    if (callback !== undefined) {
      if (typeof callback !== 'function') {
        throw new TypeError('The "callback" argument must be of type function.');
      }
      try {
        const result = runSign(algorithm, data, key);
        queueMicrotask(() => callback(null, result));
      } catch (error) {
        queueMicrotask(() => callback(error));
      }
      return undefined;
    }
    return runSign(algorithm, data, key);
  };

  const runVerify = (algorithm, data, key, signature) => {
    const alg = algorithm === null || algorithm === undefined ? '' : String(algorithm);
    const opts = isPlainKeyOptions(key) ? key : {};
    const keyObj = resolveKeyObject(key, 'public');
    const padding = opts.padding === undefined ? constants.RSA_PKCS1_PADDING : Number(opts.padding);
    const saltLength = opts.saltLength === undefined ? constants.RSA_PSS_SALTLEN_AUTO : Number(opts.saltLength);
    if (!Number.isInteger(saltLength)) {
      throw new TypeError("The property 'key.saltLength' must be an integer");
    }
    const dsaEncoding = opts.dsaEncoding === undefined ? 'der' : String(opts.dsaEncoding);
    return Boolean(
      __crypto_verify(alg, bytesOf(data), keySlots.get(keyObj).id, bytesOf(signature), padding, saltLength, dsaEncoding)
    );
  };

  const verify = (algorithm, data, key, signature, callback) => {
    if (callback !== undefined) {
      if (typeof callback !== 'function') {
        throw new TypeError('The "callback" argument must be of type function.');
      }
      try {
        const result = runVerify(algorithm, data, key, signature);
        queueMicrotask(() => callback(null, result));
      } catch (error) {
        queueMicrotask(() => callback(error));
      }
      return undefined;
    }
    return runVerify(algorithm, data, key, signature);
  };

  // ---- Web Crypto: Crypto, SubtleCrypto, CryptoKey.
  //
  // What is implemented (see runtime/docs/webcrypto.md): digest with SHA-1/256/384/512, and HMAC
  // through generateKey, importKey('raw' | 'jwk'), exportKey('raw' | 'jwk'), sign and verify.
  // Every other method or algorithm rejects with a NotSupportedError DOMException. The hashing is
  // the same Rust code createHash and createHmac use, so the bytes match Node's.
  const domError = (message, name) => new globalThis.DOMException(message, name);
  const notSupported = (what) => domError(`${what} is not supported`, 'NotSupportedError');
  const illegal = () => new TypeError('Illegal constructor');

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

  const normalizeHash = (hashAlg) => {
    if (hashAlg === undefined) throw new TypeError("HMAC: 'hash' is required");
    const { name } = normalize(hashAlg);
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

  const hmacBytes = (hashName, key, data) => {
    const id = __hmac_new(DIGESTS[hashName], key);
    if (!id) throw notSupported(`HMAC with ${hashName}`);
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

  const makeHmacKey = (secret, hashName, length, extractable, usages) => {
    const key = Object.create(CryptoKey.prototype);
    keys.set(key, {
      type: 'secret',
      extractable: Boolean(extractable),
      algorithm: Object.freeze({ name: 'HMAC', hash: Object.freeze({ name: hashName }), length }),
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
      const hashName = normalizeHash(dict.hash);
      const usages = checkUsages(keyUsages, HMAC_USAGES);
      const length = dict.length === undefined ? BLOCK_BITS[hashName] : hmacLength(dict);
      const secret = new Uint8Array(__random_bytes(Math.ceil(length / 8)));
      if (length % 8) secret[secret.length - 1] &= 0xff << (8 - (length % 8));
      return makeHmacKey(secret, hashName, length, extractable, usages);
    }

    async importKey(format, keyData, algorithm, extractable, keyUsages) {
      brand(this);
      format = String(format);
      const { name, dict } = normalize(algorithm);
      if (name !== 'HMAC') throw notSupported(`importKey with '${name}'`);
      const hashName = normalizeHash(dict.hash);
      const usages = checkUsages(keyUsages, HMAC_USAGES);
      let secret;
      if (format === 'raw') {
        secret = bufferSource(keyData, 'importKey: keyData');
      } else if (format === 'jwk') {
        if (keyData === null || typeof keyData !== 'object' || ArrayBuffer.isView(keyData) || keyData instanceof ArrayBuffer) {
          throw new TypeError('importKey: a jwk must be an object');
        }
        if (keyData.kty !== 'oct' || typeof keyData.k !== 'string') throw domError('JWK: kty must be oct with k', 'DataError');
        if (keyData.alg !== undefined && keyData.alg !== JWK_ALG[hashName]) throw domError(`JWK: alg must be ${JWK_ALG[hashName]}`, 'DataError');
        if (keyData.use !== undefined && keyData.use !== 'sig') throw domError("JWK: use must be 'sig'", 'DataError');
        if (keyData.ext === false && extractable) throw domError('JWK: ext is false but extractable was requested', 'DataError');
        secret = base64url.decode(keyData.k);
      } else {
        throw notSupported(`importKey format '${format}'`);
      }
      if (secret.length === 0) throw domError('HMAC: the key must not be empty', 'DataError');
      const length = hmacLength(dict, secret.length * 8);
      return makeHmacKey(secret, hashName, length, extractable, usages);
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
    constants,
    createHash: (algorithm) => new Hash(algorithm),
    createHmac: (algorithm, key) => new Hmac(algorithm, key),
    hash,
    hkdfSync,
    hkdf,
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
    KeyObject,
    createPublicKey,
    createPrivateKey,
    createSecretKey,
    generateKeyPairSync,
    publicEncrypt,
    privateDecrypt,
    sign,
    verify,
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
