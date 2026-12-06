(function () {
  // Encoding conversion is native: text in and out as an ArrayBuffer, no base64
  // round trip and no byte loop in JS.

  const encoding = (name) => {
    const text = String(name || 'utf8').toLowerCase();
    if (text === 'utf-8' || text === 'utf8') return 'utf8';
    if (text === 'utf16le' || text === 'utf-16le' || text === 'ucs2' || text === 'ucs-2') return 'utf16le';
    if (text === 'latin1' || text === 'binary') return 'latin1';
    if (text === 'base64') return 'base64';
    // base64url is its own codec on the way out (`-`, `_`, no padding); on the way in the native
    // decoder takes both alphabets, padded or not, as Node does.
    if (text === 'base64url') return 'base64url';
    if (text === 'hex') return 'hex';
    if (text === 'ascii') return 'ascii';
    throw new TypeError('Unknown encoding:' + name);
  };

  class Buffer extends Uint8Array {
    // QuickJS's subarray doesn't honor species, returns a bare Uint8Array; swap the prototype back,
    // The memory is still shared (same as Node's subarray), with no extra copy.
    subarray(start, end) {
      const view = super.subarray(start, end);
      if (view.constructor !== Buffer) Object.setPrototypeOf(view, Buffer.prototype);
      return view;
    }
    slice(start, end) {
      const copy = super.slice(start, end);
      if (copy.constructor !== Buffer) Object.setPrototypeOf(copy, Buffer.prototype);
      return copy;
    }
    static from(value, encodingOrOffset, length) {
      if (typeof value === 'string') {
        return Buffer.fromString(value, typeof encodingOrOffset === 'string' ? encodingOrOffset : 'utf8');
      }
      if (
        value instanceof ArrayBuffer ||
        (typeof SharedArrayBuffer === 'function' && value instanceof SharedArrayBuffer)
      ) {
        const offset = typeof encodingOrOffset === 'number' ? encodingOrOffset : 0;
        const size = typeof length === 'number' ? length : value.byteLength - offset;
        return new Buffer(value, offset, size);
      }
      if (ArrayBuffer.isView(value)) {
        const out = new Buffer(value.length);
        out.set(value);
        return out;
      }
      if (value && typeof value.length === 'number') {
        const out = new Buffer(value.length);
        out.set(value);
        return out;
      }
      throw new TypeError('Buffer.from does not recognize this argument');
    }
    // The ArrayBuffer from the native encoder is owned by this Buffer, so it is
    // taken as a view instead of being copied.
    static fromString(text, name) {
      return new Buffer(__text_to_bytes(text, encoding(name)));
    }
    static alloc(size, fill, name) {
      const out = new Buffer(size);
      if (fill !== undefined) out.fill(fill, name);
      return out;
    }
    static allocUnsafe(size) { return new Buffer(size); }
    static isBuffer(value) { return value instanceof Buffer; }
    // Node's Buffer.compare(a, b): compares byte by byte, returns -1 / 0 / 1
    static compare(a, b) {
      const left = Buffer.from(a);
      const right = Buffer.from(b);
      const shared = Math.min(left.length, right.length);
      for (let i = 0; i < shared; i += 1) {
        if (left[i] !== right[i]) return left[i] < right[i] ? -1 : 1;
      }
      if (left.length === right.length) return 0;
      return left.length < right.length ? -1 : 1;
    }
    static byteLength(value, name) {
      if (typeof value === 'string') return Buffer.fromString(value, name).length;
      if (ArrayBuffer.isView(value)) return value.byteLength;
      if (value instanceof ArrayBuffer) return value.byteLength;
      return 0;
    }
    static concat(list, totalLength) {
      const total = typeof totalLength === 'number' ? totalLength : list.reduce((sum, item) => sum + item.length, 0);
      const out = new Buffer(total);
      let at = 0;
      for (const item of list) {
        if (at >= total) break;
        const take = Math.min(item.length, total - at);
        out.set(item.subarray(0, take), at);
        at += take;
      }
      return out;
    }
    fill(value, offset, end, name) {
      let start = 0;
      let stop = this.length;
      if (typeof offset === 'string') {
        name = offset;
      } else if (offset !== undefined) {
        const n = Number(offset);
        start = Number.isNaN(n) ? 0 : Math.max(0, Math.min(this.length, Math.trunc(n)));
        if (typeof end === 'string') {
          name = end;
        } else if (end !== undefined) {
          const e = Number(end);
          stop = Number.isNaN(e) ? 0 : Math.max(0, Math.min(this.length, Math.trunc(e)));
        }
      }
      if (start >= stop) return this;
      if (typeof value === 'string') {
        const bytes = Buffer.fromString(value, name);
        if (bytes.length === 0) {
          super.fill(0, start, stop);
        } else {
          for (let i = start; i < stop; i++) this[i] = bytes[(i - start) % bytes.length];
        }
        return this;
      }
      if (value instanceof Uint8Array) {
        if (value.length === 0) return this;
        for (let i = start; i < stop; i++) this[i] = value[(i - start) % value.length];
        return this;
      }
      if (value === undefined) return super.fill(0, start, stop);
      return super.fill(Number(value) & 0xff, start, stop);
    }
    // Node's write(string[, offset[, length]][, encoding]): copies as many whole bytes as fit and
    // answers how many it wrote. A UTF-8 character that would not fit entirely is left out.
    write(text, offset, length, name) {
      if (typeof offset === 'string') { name = offset; offset = 0; length = undefined; }
      else if (typeof length === 'string') { name = length; length = undefined; }
      const at = offset === undefined ? 0 : offset >>> 0;
      if (at > this.length) throw new RangeError('The value of "offset" is out of range.');
      const room = this.length - at;
      const limit = length === undefined ? room : Math.min(room, length >>> 0);
      const codec = encoding(name);
      const bytes = new Uint8Array(__text_to_bytes(String(text), codec));
      let size = Math.min(limit, bytes.length);
      if (codec === 'utf8' && size < bytes.length) {
        while (size > 0 && (bytes[size] & 0xc0) === 0x80) size -= 1;
      } else if (codec === 'utf16le') {
        size -= size % 2;
      }
      this.set(bytes.subarray(0, size), at);
      return size;
    }
    toString(name, start, end) {
      const offset = typeof name === 'object' && name !== null ? name : null;
      const codec = encoding(offset ? offset.encoding : name);
      const from = offset && offset.offset !== undefined ? offset.offset : (start || 0);
      const to = offset && offset.length !== undefined ? from + offset.length : (end === undefined ? this.length : end);
      return __bytes_to_text(this.subarray(from, to), codec);
    }
    toJSON() {
      return { type: 'Buffer', data: Array.from(this) };
    }
    equals(other) {
      if (!other || other.length !== this.length) return false;
      for (let i = 0; i < this.length; i++) if (this[i] !== other[i]) return false;
      return true;
    }
    compare(other) {
      const size = Math.min(this.length, other.length);
      for (let i = 0; i < size; i++) {
        if (this[i] !== other[i]) return this[i] < other[i] ? -1 : 1;
      }
      return this.length === other.length ? 0 : this.length < other.length ? -1 : 1;
    }
    _needle(value, encoding) {
      if (typeof value === 'number') return new Uint8Array([value & 0xff]);
      if (typeof value === 'string') return Buffer.fromString(value, encoding || 'utf8');
      if (value instanceof Uint8Array) return value;
      throw new TypeError('The "value" argument must be of type string or an instance of Buffer or Uint8Array. Received ' + typeof value);
    }
    _matchAt(needle, pos) {
      for (let j = 0; j < needle.length; j += 1) {
        if (this[pos + j] !== needle[j]) return false;
      }
      return true;
    }
    indexOf(value, byteOffset, encoding) {
      if (typeof byteOffset === 'string') {
        encoding = byteOffset;
        byteOffset = undefined;
      }
      const needle = this._needle(value, encoding);
      const len = this.length;
      const nlen = needle.length;
      let offset = 0;
      if (byteOffset !== undefined) {
        const num = Number(byteOffset);
        if (!Number.isNaN(num)) {
          if (num === Infinity) return nlen === 0 ? len : -1;
          if (num === -Infinity) offset = 0;
          else {
            offset = Math.trunc(num);
            if (offset < 0) offset = Math.max(0, len + offset);
          }
        }
      }
      if (nlen === 0) return Math.min(offset, len);
      if (offset + nlen > len) return -1;
      for (let i = offset; i <= len - nlen; i += 1) {
        if (this._matchAt(needle, i)) return i;
      }
      return -1;
    }
    lastIndexOf(value, byteOffset, encoding) {
      if (typeof byteOffset === 'string') {
        encoding = byteOffset;
        byteOffset = undefined;
      }
      const needle = this._needle(value, encoding);
      const len = this.length;
      const nlen = needle.length;
      const maxStart = len - nlen;
      let offset = maxStart;
      if (byteOffset !== undefined) {
        const num = Number(byteOffset);
        if (!Number.isNaN(num)) {
          if (num === -Infinity) return -1;
          if (num === Infinity) offset = maxStart;
          else {
            offset = Math.trunc(num);
            if (offset < 0) offset = len + offset;
            if (offset < 0) return -1;
          }
        }
      }
      if (nlen === 0) return Math.min(offset, len);
      if (maxStart < 0) return -1;
      if (offset > maxStart) offset = maxStart;
      for (let i = offset; i >= 0; i -= 1) {
        if (this._matchAt(needle, i)) return i;
      }
      return -1;
    }
    includes(value, byteOffset, encoding) {
      return this.indexOf(value, byteOffset, encoding) !== -1;
    }
  }

  class Blob {
    constructor(parts, options) {
      const list = parts === undefined ? [] : parts;
      this._parts = [];
      for (const part of list) {
        if (typeof part === 'string') this._parts.push(Buffer.from(part));
        else if (part instanceof Buffer) this._parts.push(part);
        else if (part instanceof Blob) this._parts.push(part._joined());
        else this._parts.push(Buffer.from(part));
      }
      const settings = options || {};
      this.type = String(settings.type || '').toLowerCase();
    }
    _joined() { return Buffer.concat(this._parts, this.size); }
    get size() { return this._parts.reduce((sum, part) => sum + part.length, 0); }
    text() { return Promise.resolve(this._joined().toString('utf8')); }
    arrayBuffer() {
      const bytes = this._joined();
      return Promise.resolve(bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length));
    }
    bytes() { return Promise.resolve(this._joined()); }
    slice(start, end, type) {
      const bytes = this._joined();
      const from = start === undefined ? 0 : start < 0 ? Math.max(bytes.length + start, 0) : Math.min(start, bytes.length);
      const to = end === undefined ? bytes.length : end < 0 ? Math.max(bytes.length + end, 0) : Math.min(end, bytes.length);
      return new Blob([bytes.subarray(from, Math.max(from, to))], { type: type === undefined ? this.type : type });
    }
  }

  const atob = (text) => __bytes_to_text(new Uint8Array(__text_to_bytes(String(text), 'base64')), 'latin1');

  const btoa = (text) => {
    const source = String(text);
    for (let i = 0; i < source.length; i += 1) {
      if (source.charCodeAt(i) > 255) throw new Error('btoa only accepts latin1 characters');
    }
    return __bytes_to_text(new Uint8Array(__text_to_bytes(source, 'latin1')), 'base64');
  };

  // Node's `isUtf8` and `isAscii`: asked about bytes, answering whether they are that text. UTF-8 is
  // checked strictly -- no overlong form, no surrogate, nothing past U+10FFFF -- because the caller
  // is usually deciding whether a file is text, and a lenient answer says yes about binary.
  const bytesOfView = (input) => {
    if (input instanceof ArrayBuffer) return new Uint8Array(input);
    if (ArrayBuffer.isView(input)) {
      return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
    }
    if (typeof input === 'string') return new Uint8Array(__text_to_bytes(input, 'utf8'));
    throw new TypeError('the input must be an ArrayBuffer, a TypedArray or a DataView');
  };

  const isAscii = (input) => {
    const bytes = bytesOfView(input);
    for (let index = 0; index < bytes.length; index += 1) {
      if (bytes[index] > 0x7f) return false;
    }
    return true;
  };

  const isUtf8 = (input) => {
    const bytes = bytesOfView(input);
    let index = 0;
    while (index < bytes.length) {
      const lead = bytes[index];
      if (lead < 0x80) {
        index += 1;
        continue;
      }
      let width;
      let point;
      let least;
      if (lead >= 0xc2 && lead <= 0xdf) {
        width = 2;
        point = lead & 0x1f;
        least = 0x80;
      } else if (lead >= 0xe0 && lead <= 0xef) {
        width = 3;
        point = lead & 0x0f;
        least = 0x800;
      } else if (lead >= 0xf0 && lead <= 0xf4) {
        width = 4;
        point = lead & 0x07;
        least = 0x10000;
      } else {
        return false;
      }
      if (index + width > bytes.length) return false;
      for (let step = 1; step < width; step += 1) {
        const next = bytes[index + step];
        if ((next & 0xc0) !== 0x80) return false;
        point = (point << 6) | (next & 0x3f);
      }
      if (point < least || point > 0x10ffff) return false;
      if (point >= 0xd800 && point <= 0xdfff) return false;
      index += width;
    }
    return true;
  };

  globalThis.Buffer = Buffer;
  globalThis.Blob = Blob;
  globalThis.atob = atob;
  globalThis.btoa = btoa;

  globalThis.__buffer_module = {
    Buffer,
    Blob,
    atob,
    btoa,
    isAscii,
    isUtf8,
    default: { Buffer, Blob, atob, btoa, isAscii, isUtf8 },
  };
})();
