// xmas:image – Bun.Image-compatible API backed by Rust's image crate.
// Host functions available as globals:
//   __image_metadata(bytes) → JSON string "{width:N,height:N}"
//   __image_encode(bytes, resizes, format, quality) → Promise<ArrayBuffer>
//     (`resizes` is "" or semicolon-separated "w,h" pairs applied in order)
//
// API shape matches Bun.Image:
//   new Image(Buffer | Uint8Array | ArrayBuffer)
//   img.metadata()           → Promise<{width, height}>
//   img.resize(w, h)         → Image  (new lazy instance)
//   img.jpeg({quality?:80})  → Encoder
//   img.webp({quality?:80})  → Encoder
//   img.png()                → Encoder
//   encoder.buffer()         → Promise<Buffer>

(function () {
  function asBytes(buf) {
    if (buf instanceof Uint8Array) return buf;
    if (
      buf instanceof ArrayBuffer ||
      (typeof SharedArrayBuffer === 'function' && buf instanceof SharedArrayBuffer)
    ) {
      return new Uint8Array(buf);
    }
    if (ArrayBuffer.isView(buf)) {
      return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
    }
    throw new TypeError('Image: expected a Buffer or Uint8Array');
  }

  class Encoder {
    #bytes;
    #resizes;
    #format;
    #quality;

    constructor(bytes, resizes, format, quality) {
      this.#bytes = bytes;
      this.#resizes = resizes;
      this.#format = format;
      this.#quality = quality;
    }

    buffer() {
      const spec = this.#resizes.map((pair) => pair[0] + ',' + pair[1]).join(';');
      return __image_encode(this.#bytes, spec, this.#format, this.#quality).then((ab) =>
        typeof Buffer === 'function' ? Buffer.from(ab) : new Uint8Array(ab),
      );
    }
  }

  const INTERNAL = Symbol('internal');

  class Image {
    #bytes;
    #resizes;

    constructor(buf, internal) {
      if (buf === INTERNAL) {
        this.#bytes = internal.bytes;
        this.#resizes = internal.resizes;
        return;
      }
      if (!buf) throw new TypeError('Image: expected a Buffer or Uint8Array');
      this.#bytes = asBytes(buf);
      this.#resizes = [];
    }

    metadata() {
      return Promise.resolve().then(() => {
        if (this.#resizes.length > 0) {
          const last = this.#resizes[this.#resizes.length - 1];
          return { width: last[0], height: last[1] };
        }
        return JSON.parse(__image_metadata(this.#bytes));
      });
    }

    resize(w, h) {
      const rw = Number(w);
      const rh = Number(h);
      if (!Number.isFinite(rw) || !Number.isFinite(rh)) {
        throw new RangeError('Image.resize: width and height must be finite numbers');
      }
      const width = Math.max(1, Math.round(rw));
      const height = Math.max(1, Math.round(rh));
      return new Image(INTERNAL, {
        bytes: this.#bytes,
        resizes: [...this.#resizes, [width, height]],
      });
    }

    jpeg(opts) {
      const q = opts?.quality ?? 80;
      return this._encoder('jpeg', q);
    }

    webp(opts) {
      const q = opts?.quality ?? 80;
      return this._encoder('webp', q);
    }

    png() {
      return this._encoder('png', 100);
    }

    _encoder(format, quality) {
      return new Encoder(this.#bytes, this.#resizes, format, quality);
    }
  }

  // Expose module
  globalThis.__image_module = { Image, default: Image };
})();
