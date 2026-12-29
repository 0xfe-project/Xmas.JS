//! Integration tests for incremental streaming codecs in `node:zlib`.

use xmas_runtime::testkit::{Harness, text_of};

fn run_async_text(name: &str, source: &str) -> String {
    let mut h = Harness::with_modules();
    let wrapped = format!(
        "{source}\nexport async function __run_wrapped() {{ try {{ return String(await run()); }} catch (e) {{ return '__ERR__:' + (e && e.message ? e.message : String(e)); }} }}"
    );
    let ns = h.module(name, &wrapped).unwrap();
    let promise = h.call(&ns, "__run_wrapped", &[]).unwrap();
    let settled = xmas_runtime::host::block_on(h.settle(promise)).unwrap();
    let text = text_of(&settled).unwrap_or_else(|| panic!("{name}: expected string result"));
    if let Some(err) = text.strip_prefix("__ERR__:") {
        panic!("{name} threw: {err}");
    }
    text
}

#[test]
fn gunzip_split_header_and_multi_member() {
    let result = run_async_text(
        "zlib-split-header.mjs",
        r#"
        import { gzipSync, createGunzip } from 'node:zlib';
        import { Readable } from 'node:stream';
        import { Buffer } from 'node:buffer';

        export async function run() {
          // Exact 03-gunzip.mjs repro: header split across chunks (0..3 and 3..).
          const data = gzipSync('abc中');
          const src = Readable.from([data.subarray(0, 3), data.subarray(3)]);
          const out = [];
          for await (const chunk of src.pipe(createGunzip())) out.push(chunk);
          if (Buffer.concat(out).toString() !== 'abc中') {
            throw new Error('split header content mismatch');
          }

          // 1-byte-at-a-time split across header, deflate body, and 8-byte CRC trailer.
          const oneByteChunks = [];
          for (let i = 0; i < data.length; i += 1) {
            oneByteChunks.push(data.subarray(i, i + 1));
          }
          const oneByteOut = [];
          for await (const chunk of Readable.from(oneByteChunks).pipe(createGunzip())) {
            oneByteOut.push(chunk);
          }
          if (Buffer.concat(oneByteOut).toString() !== 'abc中') {
            throw new Error('1-byte split content mismatch');
          }

          // Multi-member gzip stream.
          const multi = Buffer.concat([gzipSync('hello '), gzipSync('world')]);
          const multiOut = [];
          for await (const chunk of Readable.from([multi.subarray(0, 5), multi.subarray(5)]).pipe(createGunzip())) {
            multiOut.push(chunk);
          }
          if (Buffer.concat(multiOut).toString() !== 'hello world') {
            throw new Error('multi-member mismatch');
          }

          return 'PASS';
        }
        "#,
    );
    assert_eq!(result, "PASS");
}

#[test]
fn gunzip_create_read_stream_file_with_small_hwm() {
    let dir = std::env::temp_dir().join(format!("xmas-zlib-stream-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir_js = dir.to_string_lossy().replace('\\', "/");

    let result = run_async_text(
        "zlib-file-stream.mjs",
        &format!(
            r#"
            import {{ createReadStream, writeFileSync }} from 'node:fs';
            import {{ gzipSync, createGunzip }} from 'node:zlib';
            import {{ Buffer }} from 'node:buffer';
            import {{ pathToFileURL }} from 'node:url';

            export async function run() {{
              // Exact 23-gunzip-file.mjs repro.
              const smallFile = '{dir_js}/fixture.gz';
              writeFileSync(smallFile, gzipSync('abc中'));
              const stream = createReadStream(pathToFileURL(smallFile), {{ highWaterMark: 4 }}).pipe(createGunzip());
              const it = stream[Symbol.asyncIterator]();
              const chunks = [];
              for (;;) {{
                const r = await it.next();
                if (r.done) break;
                chunks.push(r.value);
              }}
              if (Buffer.concat(chunks).toString() !== 'abc中') {{
                throw new Error('bad content: ' + Buffer.concat(chunks).toString());
              }}

              // Larger 64 KiB file with small reader and decoder highWaterMark.
              const largeText = 'Streaming gzip file check! 0123456789abcdef\n'.repeat(1600);
              const largeFile = '{dir_js}/large.gz';
              writeFileSync(largeFile, gzipSync(largeText));
              const largeOut = [];
              const largeStream = createReadStream(largeFile, {{ highWaterMark: 64 }}).pipe(
                createGunzip({{ highWaterMark: 128 }}),
              );
              for await (const chunk of largeStream) largeOut.push(chunk);
              if (Buffer.concat(largeOut).toString() !== largeText) {{
                throw new Error('large file mismatch');
              }}

              return 'PASS';
            }}
            "#,
        ),
    );
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(result, "PASS");
}

#[test]
fn streaming_is_truly_incremental_before_end() {
    let result = run_async_text(
        "zlib-incremental.mjs",
        r#"
        import {
          gzipSync,
          deflateSync,
          deflateRawSync,
          brotliCompressSync,
          createGzip,
          createGunzip,
          createInflate,
          createInflateRaw,
          createUnzip,
          createBrotliDecompress,
        } from 'node:zlib';
        import { Buffer } from 'node:buffer';

        export async function run() {
          // Pseudo-random-ish non-trivial payload (64 KiB) so compressors flush multiple blocks.
          const input = Buffer.alloc(65536);
          let state = 0x12345678;
          for (let i = 0; i < input.length; i += 1) {
            state = (Math.imul(state, 1664525) + 1013904223) >>> 0;
            // Mix low entropy + variation so compression emits data incrementally.
            input[i] = (i % 7 === 0) ? (state >>> 24) : ((i * 31) & 0x3f) + 65;
          }

          const cases = [
            ['gunzip', gzipSync(input), () => createGunzip()],
            ['inflate', deflateSync(input), () => createInflate()],
            ['inflateRaw', deflateRawSync(input), () => createInflateRaw()],
            ['unzip-gz', gzipSync(input), () => createUnzip()],
            ['unzip-zlib', deflateSync(input), () => createUnzip()],
            ['brotliDecompress', brotliCompressSync(input), () => createBrotliDecompress()],
          ];

          for (const [label, packed, factory] of cases) {
            const dec = factory();
            const chunks = [];
            let ended = false;
            const done = new Promise((resolve, reject) => {
              dec.on('data', (c) => chunks.push(c));
              dec.on('error', reject);
              dec.on('end', () => {
                ended = true;
                resolve();
              });
            });
            const mid = Math.floor(packed.length / 2);
            dec.write(packed.subarray(0, mid));
            // Must emit decoded output BEFORE end() is called.
            const beforeEnd = Buffer.concat(chunks).length;
            if (beforeEnd === 0 || ended) {
              throw new Error(label + ' did not emit before end (bytes=' + beforeEnd + ', ended=' + ended + ')');
            }
            dec.write(packed.subarray(mid));
            dec.end();
            await done;
            if (!Buffer.concat(chunks).equals(input)) {
              throw new Error(label + ' round-trip mismatch');
            }
          }

          // createGzip must emit bytes before end() is called when fed input.
          const enc = createGzip();
          const gzChunks = [];
          const gzDone = new Promise((resolve, reject) => {
            enc.on('data', (c) => gzChunks.push(c));
            enc.on('error', reject);
            enc.on('end', resolve);
          });
          enc.write(input);
          const encBeforeEnd = Buffer.concat(gzChunks).length;
          if (encBeforeEnd === 0) {
            throw new Error('createGzip did not emit before end');
          }
          enc.end();
          await gzDone;
          const gzCheck = [];
          const checkStream = createGunzip();
          const checkDone = new Promise((resolve, reject) => {
            checkStream.on('data', (c) => gzCheck.push(c));
            checkStream.on('error', reject);
            checkStream.on('end', resolve);
          });
          checkStream.end(Buffer.concat(gzChunks));
          await checkDone;
          if (!Buffer.concat(gzCheck).equals(input)) {
            throw new Error('createGzip output mismatch');
          }

          return 'PASS';
        }
        "#,
    );
    assert_eq!(result, "PASS");
}

#[test]
fn roundtrip_all_streaming_constructors() {
    let result = run_async_text(
        "zlib-roundtrip.mjs",
        r#"
        import zlib, {
          gzipSync,
          deflateSync,
          deflateRawSync,
          brotliCompressSync,
          createGzip,
          createGunzip,
          createDeflate,
          createInflate,
          createDeflateRaw,
          createInflateRaw,
          createUnzip,
          createBrotliCompress,
          createBrotliDecompress,
        } from 'node:zlib';
        import { Readable } from 'node:stream';
        import { Buffer } from 'node:buffer';

        async function pipeCollect(chunks, ...transforms) {
          let cur = Readable.from(chunks);
          for (const t of transforms) cur = cur.pipe(t);
          const out = [];
          for await (const c of cur) out.push(c);
          return Buffer.concat(out);
        }

        export async function run() {
          const sample = 'The quick brown fox jumps over the lazy dog 中文测试\n'.repeat(200);
          const parts = [
            Buffer.from(sample.slice(0, 17)),
            Buffer.from(sample.slice(17, 500)),
            Buffer.from(sample.slice(500)),
          ];

          const pairs = [
            ['gzip-l1', () => createGzip({ level: 1 }), () => createGunzip()],
            ['gzip-l9', () => createGzip({ level: 9 }), () => createGunzip()],
            ['gzip-default-export', () => zlib.createGzip(), () => zlib.createGunzip()],
            ['deflate', () => createDeflate(), () => createInflate()],
            ['deflate-default-export', () => zlib.createDeflate({ level: 6 }), () => zlib.createInflate()],
            ['deflateRaw', () => createDeflateRaw(), () => createInflateRaw()],
            ['deflateRaw-default-export', () => zlib.createDeflateRaw(), () => zlib.createInflateRaw()],
            ['brotli', () => createBrotliCompress({ level: 4 }), () => createBrotliDecompress()],
            ['brotli-default-export', () => zlib.createBrotliCompress(), () => zlib.createBrotliDecompress()],
          ];

          for (const [label, makeEnc, makeDec] of pairs) {
            const back = await pipeCollect(parts, makeEnc(), makeDec());
            if (back.toString() !== sample) {
              throw new Error(label + ' mismatch');
            }
          }

          // createUnzip with 1-byte split on both gzip and zlib streams.
          const gz = gzipSync(sample);
          const zl = deflateSync(sample);
          const uzGz = await pipeCollect([gz.subarray(0, 1), gz.subarray(1)], createUnzip());
          if (uzGz.toString() !== sample) throw new Error('unzip gzip mismatch');
          const uzZl = await pipeCollect([zl.subarray(0, 1), zl.subarray(1)], createUnzip());
          if (uzZl.toString() !== sample) throw new Error('unzip zlib mismatch');

          // Valid empty compressed payloads.
          for (const [label, packed, factory] of [
            ['empty-gz', gzipSync(''), () => createGunzip()],
            ['empty-zl', deflateSync(''), () => createInflate()],
            ['empty-raw', deflateRawSync(''), () => createInflateRaw()],
            ['empty-br', brotliCompressSync(''), () => createBrotliDecompress()],
            ['empty-unzip-gz', gzipSync(''), () => createUnzip()],
            ['empty-unzip-zl', deflateSync(''), () => createUnzip()],
          ]) {
            const back = await pipeCollect([packed], factory());
            if (back.length !== 0) throw new Error(label + ' expected empty output');
          }

          // Empty encoder inputs still emit valid frames.
          for (const [label, makeEnc, makeDec] of [
            ['enc-empty-gz', () => createGzip(), () => createGunzip()],
            ['enc-empty-zl', () => createDeflate(), () => createInflate()],
            ['enc-empty-raw', () => createDeflateRaw(), () => createInflateRaw()],
            ['enc-empty-br', () => createBrotliCompress(), () => createBrotliDecompress()],
          ]) {
            const packed = await pipeCollect([], makeEnc());
            if (packed.length === 0) throw new Error(label + ' produced no frame');
            const back = await pipeCollect([packed], makeDec());
            if (back.length !== 0) throw new Error(label + ' round-trip not empty');
          }

          // Trailing bytes after valid inflate / inflateRaw / brotliDecompress are ignored (like Node).
          const trailingCases = [
            ['inflate-trailing', Buffer.concat([deflateSync('ok'), Buffer.from('junk')]), () => createInflate()],
            ['inflateRaw-trailing', Buffer.concat([deflateRawSync('ok'), Buffer.from('junk')]), () => createInflateRaw()],
            ['unzip-zlib-trailing', Buffer.concat([deflateSync('ok'), Buffer.from('junk')]), () => createUnzip()],
            ['brotli-trailing', Buffer.concat([brotliCompressSync('ok'), Buffer.from('junk')]), () => createBrotliDecompress()],
          ];
          for (const [label, data, factory] of trailingCases) {
            const back = await pipeCollect([data], factory());
            if (back.toString() !== 'ok') throw new Error(label + ' mismatch: ' + back.toString());
          }

          return 'PASS';
        }
        "#,
    );
    assert_eq!(result, "PASS");
}

#[test]
fn corrupt_and_truncated_streams_error() {
    let result = run_async_text(
        "zlib-errors.mjs",
        r#"
        import {
          gzipSync,
          deflateSync,
          deflateRawSync,
          brotliCompressSync,
          createGunzip,
          createInflate,
          createInflateRaw,
          createUnzip,
          createBrotliDecompress,
        } from 'node:zlib';
        import { Readable } from 'node:stream';
        import { Buffer } from 'node:buffer';

        async function expectError(label, chunks, factory, check) {
          let caught = null;
          try {
            const src = Readable.from(chunks);
            for await (const _ of src.pipe(factory())) {
              // drain
            }
          } catch (error) {
            caught = error;
          }
          if (!caught) throw new Error(label + ': expected error, got none');
          if (!(caught instanceof Error)) throw new Error(label + ': not an Error');
          if (check && !check(caught)) {
            throw new Error(label + ': unexpected error ' + caught.name + ' code=' + caught.code + ' msg=' + caught.message);
          }
        }

        export async function run() {
          const isDataError = (e) => e.code === 'Z_DATA_ERROR';
          const isBufOrDataError = (e) => e.code === 'Z_BUF_ERROR' || e.code === 'Z_DATA_ERROR';

          // Corrupt magic / garbage bytes.
          await expectError('gunzip-bad-short', [Buffer.from([1, 2, 3, 4])], () => createGunzip(), isDataError);
          await expectError('gunzip-bad-text', [Buffer.from('not gzip data at all')], () => createGunzip(), isDataError);
          await expectError('unzip-bad', [Buffer.from([1, 2, 3, 4])], () => createUnzip(), isDataError);
          await expectError('inflate-bad', [Buffer.from([1, 2, 3, 4])], () => createInflate(), isDataError);
          await expectError('brotli-bad', [Buffer.from([0xff, 0xff, 0xff, 0xff])], () => createBrotliDecompress(), isDataError);

          // Truncated gzip streams.
          const gz = gzipSync('hello streaming gzip payload'.repeat(20));
          await expectError('gunzip-empty', [], () => createGunzip(), isBufOrDataError);
          await expectError('gunzip-trunc-header', [gz.subarray(0, 3)], () => createGunzip(), isBufOrDataError);
          await expectError('gunzip-trunc-body', [gz.subarray(0, Math.floor(gz.length / 2))], () => createGunzip(), isBufOrDataError);
          await expectError('gunzip-trunc-crc', [gz.subarray(0, gz.length - 4)], () => createGunzip(), isBufOrDataError);

          // Corrupted CRC byte in gzip trailer.
          const badCrc = Buffer.from(gz);
          badCrc[badCrc.length - 8] ^= 0xff;
          await expectError('gunzip-bad-crc', [badCrc], () => createGunzip(), isDataError);

          // Trailing garbage after valid gzip.
          await expectError('gunzip-trailing-junk', [Buffer.concat([gz, Buffer.from('junk')])], () => createGunzip(), isDataError);

          // Truncated deflate / inflateRaw / unzip / brotli streams.
          const zl = deflateSync('hello zlib payload'.repeat(20));
          await expectError('inflate-empty', [], () => createInflate(), isBufOrDataError);
          await expectError('inflate-trunc', [zl.subarray(0, Math.floor(zl.length / 2))], () => createInflate(), isBufOrDataError);

          const raw = deflateRawSync('hello raw payload'.repeat(20));
          await expectError('inflateRaw-empty', [], () => createInflateRaw(), isBufOrDataError);
          await expectError('inflateRaw-trunc', [raw.subarray(0, Math.floor(raw.length / 2))], () => createInflateRaw(), isBufOrDataError);

          await expectError('unzip-empty', [], () => createUnzip(), isBufOrDataError);
          await expectError('unzip-1-byte', [Buffer.from([0x1f])], () => createUnzip(), isBufOrDataError);

          const br = brotliCompressSync('hello brotli payload'.repeat(20));
          await expectError('brotli-empty', [], () => createBrotliDecompress(), isBufOrDataError);
          await expectError('brotli-trunc', [br.subarray(0, Math.floor(br.length / 2))], () => createBrotliDecompress(), isBufOrDataError);

          return 'PASS';
        }
        "#,
    );
    assert_eq!(result, "PASS");
}

#[test]
fn max_output_length_enforced_incrementally() {
    let result = run_async_text(
        "zlib-max-output.mjs",
        r#"
        import {
          gzipSync,
          deflateSync,
          deflateRawSync,
          brotliCompressSync,
          createGzip,
          createGunzip,
          createInflate,
          createInflateRaw,
          createUnzip,
          createBrotliDecompress,
        } from 'node:zlib';
        import { Readable } from 'node:stream';
        import { Buffer } from 'node:buffer';

        async function expectRangeError(label, chunks, factory) {
          let caught = null;
          try {
            for await (const _ of Readable.from(chunks).pipe(factory())) {
              // drain
            }
          } catch (error) {
            caught = error;
          }
          if (!(caught instanceof RangeError) || caught.code !== 'ERR_BUFFER_TOO_LARGE') {
            throw new Error(
              label + ': expected RangeError/ERR_BUFFER_TOO_LARGE, got ' +
              (caught ? caught.name + '/' + caught.code + ' ' + caught.message : 'none'),
            );
          }
        }

        export async function run() {
          const big = Buffer.from('x'.repeat(2000));
          await expectRangeError('gunzip', [gzipSync(big)], () => createGunzip({ maxOutputLength: 64 }));
          await expectRangeError('inflate', [deflateSync(big)], () => createInflate({ maxOutputLength: 64 }));
          await expectRangeError('inflateRaw', [deflateRawSync(big)], () => createInflateRaw({ maxOutputLength: 64 }));
          await expectRangeError('unzip-gz', [gzipSync(big)], () => createUnzip({ maxOutputLength: 64 }));
          await expectRangeError('unzip-zl', [deflateSync(big)], () => createUnzip({ maxOutputLength: 64 }));
          await expectRangeError('brotli', [brotliCompressSync(big)], () => createBrotliDecompress({ maxOutputLength: 64 }));
          await expectRangeError('gzip-enc', [big], () => createGzip({ maxOutputLength: 8 }));
          return 'PASS';
        }
        "#,
    );
    assert_eq!(result, "PASS");
}

#[test]
fn early_destroy_backpressure_and_handle_cleanup() {
    let result = run_async_text(
        "zlib-lifecycle.mjs",
        r#"
        import { gzipSync, createGunzip } from 'node:zlib';
        import { Buffer } from 'node:buffer';

        export async function run() {
          // 1. Early destroy() without error terminates pending for-await cleanly and emits close.
          const s1 = createGunzip();
          let s1Closed = false;
          s1.on('close', () => { s1Closed = true; });
          const iterDone = (async () => {
            const parts = [];
            for await (const chunk of s1) parts.push(chunk);
            return parts.length;
          })();
          s1.destroy();
          const s1Count = await iterDone;
          if (!s1.destroyed || !s1Closed || s1Count !== 0) {
            throw new Error('destroy() state mismatch');
          }

          // 2. Break inside for-await destroys stream and releases handle.
          const payload = gzipSync('chunked payload '.repeat(2000));
          const s2 = createGunzip();
          let s2Closed = false;
          s2.on('close', () => { s2Closed = true; });
          s2.write(payload);
          for await (const _ of s2) {
            break;
          }
          if (!s2.destroyed || !s2Closed) {
            throw new Error('for-await break did not destroy stream');
          }

          // 3. destroy(error) rejects for-await cleanly without hanging.
          const s3 = createGunzip();
          let s3Closed = false;
          let s3Err = null;
          s3.on('error', (e) => { s3Err = e; });
          s3.on('close', () => { s3Closed = true; });
          const iterFail = (async () => {
            for await (const _ of s3) {
              // wait
            }
          })();
          s3.destroy(new Error('abort'));
          let caught = null;
          try {
            await iterFail;
          } catch (e) {
            caught = e;
          }
          if (!caught || caught.message !== 'abort' || !s3Err || s3Err.message !== 'abort' || !s3Closed) {
            throw new Error('destroy(error) mismatch');
          }

          // 4. Backpressure via highWaterMark and chunkSize fallback.
          for (const opts of [{ highWaterMark: 32 }, { chunkSize: 32 }]) {
            const dec = createGunzip(opts);
            let drained = false;
            dec.on('drain', () => { drained = true; });
            const packed = gzipSync('a'.repeat(1024));
            const ok = dec.write(packed);
            if (ok !== false) {
              throw new Error('expected write() to return false under backpressure');
            }
            const first = dec.read();
            if (!first || first.length === 0 || !drained) {
              throw new Error('expected drain after reading buffered output');
            }
            dec.destroy();
          }

          // 5. Handle cleanup stress loop (500 streams).
          const tiny = gzipSync('ok');
          for (let i = 0; i < 500; i += 1) {
            const st = createGunzip();
            if (i % 2 === 0) {
              st.write(tiny.subarray(0, 4));
              st.destroy();
            } else {
              st.on('data', () => {});
              st.end(tiny);
            }
          }

          return 'PASS';
        }
        "#,
    );
    assert_eq!(result, "PASS");
}
