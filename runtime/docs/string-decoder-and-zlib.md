# string_decoder and zlib

## string_decoder

Copied from `llrt_string_decoder/src/string_decoder.rs`, which adapted Node's
`src/string_decoder.cc`. The interesting part is not the decoding, it is the
chunk boundary: a character split across two writes must be held back, because
emitting half of it produces a replacement character that cannot be taken back.

The algorithm is line for line, comments included. What changed is the binding:

- `Encoder` (all of `llrt_encoding`) became a six-variant enum over
  `modules::buffer::decode`. The alias table is LLRT's, cut down to the labels a
  StringDecoder accepts, and it normalizes to the spelling Node reports on
  `decoder.encoding` (`utf-8` becomes `utf8`).
- `Ctx` disappeared: the decoder loop returns `String`s and the host functions
  turn them into JS values.
- `__sd_create` returns one string, `label\0id`, so a constructor is one host
  call instead of two.

`end()` flushes the pending bytes but does not destroy the decoder, so `write`
after `end` still works, which is Node's behaviour. Destroying it made a
legitimate Node pattern throw.

Encodings covered: utf8, utf16le, latin1/binary, ascii, hex, base64, base64url
and their aliases.

## zlib

    import zlib from 'node:zlib';

    const input = Buffer.from('hello '.repeat(1000));
    const packed = zlib.gzipSync(input, { level: 9 });
    console.log(zlib.gunzipSync(packed).equals(input)); // true

    zlib.brotliCompress(input, (error, output) => {
      console.log(error, zlib.brotliDecompressSync(output).length); // null 6000
    });

    console.log(zlib.crc32('hello')); // 907060870

What the module exports (`zlib` and `node:zlib`, default export included):

- `deflate`, `deflateRaw`, `gzip`, `inflate`, `inflateRaw`, `gunzip`,
  `brotliCompress`, `brotliDecompress`, each with its `...Sync` twin. The sync
  form returns a Buffer; the other takes `(data, [options], callback)` and calls
  `callback(error, buffer)`.
- `zstdCompress`, `zstdDecompress` and their `...Sync` twins, same shapes (see
  below for what the compressor actually writes).
- `createGzip`, `createGunzip`, `createDeflate`, `createInflate`,
  `createDeflateRaw`, `createInflateRaw`, `createUnzip`,
  `createBrotliCompress`, `createBrotliDecompress`, each taking `[options]` and
  returning a true incremental `node:stream` `Transform`.
- `createZstdDecompress([options])`, a `node:stream` `Transform` that buffers
  chunks and decompresses in its flush (see below).
- `crc32(data, [value])`, with `value` the running CRC to continue from.
- `constants`, the zlib.h and brotli values Node exposes.

The one-shot functions are LLRT's `llrt_zlib` plus `libs/llrt_compression`: the
same read adapters, and the same `maxOutputLength` handling, which reads one
byte past the limit instead of inflating the whole payload first.

Three departures:

- **zstd is ours, and it does not compress.** There is no pure-Rust zstd
  encoder and this runtime links no C, so `zstdCompress` writes a legal zstd
  frame of **stored** blocks (`src/modules/zstd.rs`): every decoder reads it,
  `zstd -d` included, and it is the input plus a few bytes of framing (4700
  bytes in, 4710 out). `level` and the other options are accepted and ignored;
  only `maxOutputLength` is read, on decompression. `zstdDecompress` is ruzstd
  and reads frames from any encoder. The zstd functions run on the realm thread,
  the callback form included (its callback is still called asynchronously).
- **Async work leaves the realm thread** for deflate, gzip and brotli. LLRT ran
  the conversion inline in `spawn_exit`; here the bytes are copied and the
  conversion runs on Tokio's blocking pool, settled through
  `host::pending`. A 45 KiB gzip is 46 us, and blocking the realm for that
  inside a request costs more than the copy.
- **The JS layer owns the class shape.** `__zlib_run` returns a raw ArrayBuffer
  and the prelude wraps it in `Buffer.from`, which is a view, not a copy (0.5 us
  for 45 KiB). Errors: every error the host side throws is a TypeError, so
  `RangeError` travels as a message prefix and the prelude rebuilds the class.
  Going over `maxOutputLength` is a `RangeError` with
  `code: 'ERR_BUFFER_TOO_LARGE'`; truncated streaming inputs become `Error` with
  `code: 'Z_BUF_ERROR'` and `errno: -5`; anything else, a corrupt payload for
  instance, becomes `Error` with `code: 'Z_DATA_ERROR'` and `errno: -3`.

The incremental streaming constructors (`createGzip`, `createGunzip`,
`createDeflate`, `createInflate`, `createDeflateRaw`, `createInflateRaw`,
`createUnzip`, `createBrotliCompress`, `createBrotliDecompress`) hold stateful
`flate2::write` / `brotli` codecs in a per-`Driver` handle table
(`Rc<RefCell<(u32, HashMap<u32, StreamCodec>)>>`) backed by a `LimitedSink`
that enforces `maxOutputLength` on every emitted chunk. Each `write()` feeds one
chunk and immediately drains any produced output back to JS (decompressors call
`flush()` so `flate2::zio::Writer` does not hold decoded bytes in its 32 KiB
buffer until `end()`). `createGunzip` loops `flate2::write::GzDecoder` across
members and validates the `0x1f 0x8b` magic bytes at the start of each member;
`createUnzip` buffers at most 2 bytes to route gzip vs zlib streams. `_destroy` closes the Rust handle right away so
early `destroy()` or errors do not leak handles.

`createZstdDecompress` is a `node:stream` Transform, so it goes into
`pipeline()`, but it is not incremental: it holds every chunk and decompresses
the whole input in its flush.

`crc32` is ours, not LLRT's. The bit-at-a-time CRC cost 301 us per 45 KiB;
the table-driven one costs 87 us in the same run. It takes a string (as UTF-8)
or bytes.

Options read: `level` and `maxOutputLength` (plus `highWaterMark`, with
`chunkSize` as fallback, on streaming constructors). `level` is the zlib level
for deflate and gzip, and the brotli quality for brotli, capped at 11. Without a
level, brotli compresses at quality 6, not at Node's default of 11 (which is
what `constants.BROTLI_DEFAULT_QUALITY` says).

Cost, `cargo run -p xmas-runtime --release --example zlib_bench` (M5, one run,
45,000 bytes of English text):

| case | us/call |
| --- | --- |
| gzipSync, 14 bytes | 7.7 |
| gunzipSync, 14 bytes | 4.0 |
| gzipSync, 45 KiB | 46.4 |
| gunzipSync, 45 KiB | 23.7 |
| brotliCompressSync, 45 KiB | 123.9 |
| brotliDecompressSync, 45 KiB | 19.0 |
| crc32, 45 KiB | 87.1 |
| Buffer.from(ArrayBuffer), 45 KiB | 0.5 |

Absolute numbers move with the machine's clock; only compare within one run.

## Not there yet

- `createZstdCompress`, and the `Gzip`/`Deflate`/... class constructors
  themselves (only the `create*` factory functions exist).
- `unzip`/`unzipSync` one-shot calls (only streaming `createUnzip` is
  implemented).
- Options other than `level`, `maxOutputLength`, `highWaterMark`, and
  `chunkSize` (on streaming constructors): `windowBits`, `memLevel`,
  `strategy`, `dictionary`, `flush`, brotli's `params`. They are accepted and
  ignored.
- `zlib.codes`, the top-level `zlib.Z_*` aliases of the constants, and the
  `ZSTD_*` constants. Everything else Node puts in `zlib.constants` that is not
  in the table in `js/zlib.js` is absent too.
