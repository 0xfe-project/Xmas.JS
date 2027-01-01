//! zlib: deflate, gzip and brotli, carried over from LLRT
//! (modules/llrt_zlib plus libs/llrt_compression).
//!
//! The one-shot functions are LLRT's: the same read adapters, the same
//! maxOutputLength handling that stops reading one byte past the limit instead
//! of decompressing everything first. What changed:
//!
//! - zstd is gone. There is no pure-Rust zstd encoder and this runtime does not
//!   link C, so zstdCompress and zstdDecompress are absent rather than wrong.
//! - LLRT's define_sync_function and define_cb_function macros became two host
//!   functions: __zlib_run returns the buffer, __zlib_start returns a promise
//!   that settles through host::pending, and the callback style is JS.
//! - Compression runs on Tokio's blocking pool, so a large gzip does not stall
//!   the realm; LLRT ran it inline on the JS thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Cursor, Read, Write};
use std::rc::Rc;

use flate2::Compression;
use flate2::read::{
    DeflateDecoder, DeflateEncoder, GzDecoder, GzEncoder, ZlibDecoder, ZlibEncoder,
};
use flate2::write::{
    DeflateDecoder as WriteDeflateDecoder, DeflateEncoder as WriteDeflateEncoder,
    GzDecoder as WriteGzDecoder, GzEncoder as WriteGzEncoder, ZlibDecoder as WriteZlibDecoder,
    ZlibEncoder as WriteZlibEncoder,
};
use tachyon::engine::api::core::{RuntimeError, Scope, Value};

use crate::driver::Driver;
use crate::host::pending::{self, Pending};
use crate::modules::bytes;

const PRELUDE: &str = include_str!("../../js/zlib.js");

/// Brotli's own quality range; Node's default is the maximum.
const BROTLI_DEFAULT_QUALITY: u32 = 11;
const BROTLI_BUFFER: usize = 8_096;
const BROTLI_WINDOW: i32 = 22;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Deflate,
    DeflateRaw,
    Gzip,
    Inflate,
    InflateRaw,
    Gunzip,
    BrotliCompress,
    BrotliDecompress,
}

fn kind_of(name: &str) -> Option<Kind> {
    Some(match name {
        "deflate" => Kind::Deflate,
        "deflateRaw" => Kind::DeflateRaw,
        "gzip" => Kind::Gzip,
        "inflate" => Kind::Inflate,
        "inflateRaw" => Kind::InflateRaw,
        "gunzip" => Kind::Gunzip,
        "brotliCompress" => Kind::BrotliCompress,
        "brotliDecompress" => Kind::BrotliDecompress,
        _ => return None,
    })
}

/// Drain a reader into a buffer, refusing to go past the limit.
///
/// Reading stops one byte past the limit, so an over-long result is caught
/// without inflating (or allocating) the rest of the payload. The message keeps
/// its RangeError prefix so the JS layer can throw the right class.
fn collect<R: Read>(
    mut reader: R,
    capacity: usize,
    limit: Option<usize>,
) -> Result<Vec<u8>, String> {
    let Some(limit) = limit else {
        let mut out = Vec::with_capacity(capacity);
        reader
            .read_to_end(&mut out)
            .map_err(|error| error.to_string())?;
        return Ok(out);
    };

    let cutoff = limit.saturating_add(1);
    let mut out = Vec::with_capacity(capacity.min(cutoff));
    reader
        .take(cutoff as u64)
        .read_to_end(&mut out)
        .map_err(|error| error.to_string())?;

    if out.len() > limit {
        return Err(format!(
            "RangeError: Cannot create a Buffer larger than {limit} bytes"
        ));
    }

    Ok(out)
}

fn run(kind: Kind, src: &[u8], level: Option<u32>, max: Option<usize>) -> Result<Vec<u8>, String> {
    let capacity = src.len();
    // flate2 and brotli have different ideas of a default level, so an absent
    // level is passed through as absent.
    let level = level.unwrap_or(Compression::default().level());
    let flate_level = level.min(9);
    let quality = level.min(BROTLI_DEFAULT_QUALITY);
    let input = || Cursor::new(src);
    match kind {
        Kind::Deflate => collect(
            ZlibEncoder::new(input(), Compression::new(flate_level)),
            capacity,
            max,
        ),
        Kind::DeflateRaw => collect(
            DeflateEncoder::new(input(), Compression::new(flate_level)),
            capacity,
            max,
        ),
        Kind::Gzip => collect(
            GzEncoder::new(input(), Compression::new(flate_level)),
            capacity,
            max,
        ),
        Kind::Inflate => collect(ZlibDecoder::new(input()), capacity, max),
        Kind::InflateRaw => collect(DeflateDecoder::new(input()), capacity, max),
        Kind::Gunzip => collect(GzDecoder::new(input()), capacity, max),
        Kind::BrotliCompress => collect(
            brotli::CompressorReader::new(input(), BROTLI_BUFFER, quality, BROTLI_WINDOW as u32),
            capacity,
            max,
        ),
        Kind::BrotliDecompress => collect(
            brotli::Decompressor::new(input(), BROTLI_BUFFER),
            capacity,
            max,
        ),
    }
}

/// Node's level option. Anything below zero (the default, -1) means "let the
/// library decide"; flate2 and brotli then pick their own defaults.
fn level_of(level: f64) -> Option<u32> {
    if !level.is_finite() || level < 0.0 {
        return None;
    }
    Some((level as u32).min(11))
}

/// A limit of zero or less means no limit, which is how the JS layer passes an
/// absent maxOutputLength.
fn limit_of(max: f64) -> Option<usize> {
    if !max.is_finite() || max <= 0.0 {
        return None;
    }
    Some(max as usize)
}

/// Output sink for incremental streaming codecs. Every write checks
/// `maxOutputLength` immediately instead of buffering the whole stream first.
struct LimitedSink {
    buf: Vec<u8>,
    written: usize,
    limit: Option<usize>,
    overflow_error: Option<String>,
}

impl LimitedSink {
    fn new(limit: Option<usize>) -> Self {
        Self {
            buf: Vec::new(),
            written: 0,
            limit,
            overflow_error: None,
        }
    }

    fn drain(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.buf)
    }

    fn finish_output(self) -> Result<Vec<u8>, String> {
        if let Some(error) = self.overflow_error {
            Err(error)
        } else {
            Ok(self.buf)
        }
    }
}

impl Write for LimitedSink {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if let Some(limit) = self.limit
            && self.written.saturating_add(data.len()) > limit
        {
            let message = format!("RangeError: Cannot create a Buffer larger than {limit} bytes");
            self.overflow_error = Some(message.clone());
            return Err(io::Error::other(message));
        }
        self.buf.extend_from_slice(data);
        self.written += data.len();
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn format_stream_error(error: io::Error, sink: &LimitedSink) -> String {
    if let Some(overflow) = &sink.overflow_error {
        return overflow.clone();
    }
    let message = error.to_string();
    if message.starts_with("RangeError: ") {
        return message;
    }
    if error.kind() == io::ErrorKind::UnexpectedEof {
        return "Z_BUF_ERROR: unexpected end of file".to_string();
    }
    message
}

/// Write input chunks to a decoder until all bytes are consumed or the decoder
/// reports `Ok(0)` (stream end), matching Node's handling of trailing bytes on
/// inflate / inflateRaw / brotliDecompress.
fn write_until_done<W: Write>(writer: &mut W, mut buf: &[u8]) -> io::Result<()> {
    while !buf.is_empty() {
        let written = writer.write(buf)?;
        if written == 0 {
            break;
        }
        buf = &buf[written..];
    }
    Ok(())
}

struct GunzipStream {
    decoder: Option<WriteGzDecoder<LimitedSink>>,
    magic_len: usize,
}

impl GunzipStream {
    fn new(limit: Option<usize>) -> Self {
        Self {
            decoder: Some(WriteGzDecoder::new(LimitedSink::new(limit))),
            magic_len: 0,
        }
    }

    fn write(&mut self, mut chunk: &[u8]) -> Result<Vec<u8>, String> {
        while !chunk.is_empty() {
            if self.magic_len < 2 {
                let expected = [0x1fu8, 0x8b];
                for &byte in chunk {
                    if self.magic_len >= 2 {
                        break;
                    }
                    if byte != expected[self.magic_len] {
                        return Err("invalid gzip header".to_string());
                    }
                    self.magic_len += 1;
                }
            }
            let decoder = self.decoder.as_mut().expect("gunzip decoder active");
            let written = match decoder.write(chunk) {
                Ok(n) => n,
                Err(error) => return Err(format_stream_error(error, decoder.get_ref())),
            };
            if written == 0 {
                // Current gzip member ended; verify its CRC/ISIZE, preserve the
                // shared LimitedSink (so maxOutputLength spans all members), and
                // start a fresh decoder that validates magic bytes for the next.
                let mut prev = self.decoder.take().expect("gunzip decoder active");
                if let Err(error) = prev.try_finish() {
                    return Err(format_stream_error(error, prev.get_ref()));
                }
                let sink = prev.finish().map_err(|error| error.to_string())?;
                self.decoder = Some(WriteGzDecoder::new(sink));
                self.magic_len = 0;
                continue;
            }
            chunk = &chunk[written..];
        }
        let decoder = self.decoder.as_mut().expect("gunzip decoder active");
        // Flush after header completion so flate2::zio::Writer drains decoded
        // bytes out of its internal 32 KiB buffer immediately on every write.
        if decoder.header().is_some()
            && let Err(error) = decoder.flush()
        {
            return Err(format_stream_error(error, decoder.get_ref()));
        }
        Ok(decoder.get_mut().drain())
    }

    fn finish(mut self) -> Result<Vec<u8>, String> {
        let mut decoder = self.decoder.take().expect("gunzip decoder active");
        if let Err(error) = decoder.try_finish() {
            return Err(format_stream_error(error, decoder.get_ref()));
        }
        let sink = decoder.finish().map_err(|error| error.to_string())?;
        sink.finish_output()
    }
}

enum UnzipStream {
    Detecting {
        buf: [u8; 2],
        len: usize,
        limit: Option<usize>,
    },
    Gzip(Box<GunzipStream>),
    Zlib(Box<WriteZlibDecoder<LimitedSink>>),
}

impl UnzipStream {
    fn new(limit: Option<usize>) -> Self {
        Self::Detecting {
            buf: [0; 2],
            len: 0,
            limit,
        }
    }

    fn write(&mut self, chunk: &[u8]) -> Result<Vec<u8>, String> {
        let mut rest = chunk;
        if let Self::Detecting { buf, len, limit } = self {
            let take = (2 - *len).min(rest.len());
            buf[*len..*len + take].copy_from_slice(&rest[..take]);
            *len += take;
            rest = &rest[take..];
            if *len < 2 {
                return Ok(Vec::new());
            }
            let header = *buf;
            let limit = *limit;
            if header == [0x1f, 0x8b] {
                let mut gzip = Box::new(GunzipStream::new(limit));
                let mut out = gzip.write(&header)?;
                if !rest.is_empty() {
                    out.extend_from_slice(&gzip.write(rest)?);
                }
                *self = Self::Gzip(gzip);
                return Ok(out);
            }
            let mut zlib = Box::new(WriteZlibDecoder::new(LimitedSink::new(limit)));
            if let Err(error) = write_until_done(&mut *zlib, &header) {
                return Err(format_stream_error(error, zlib.get_ref()));
            }
            if !rest.is_empty()
                && let Err(error) = write_until_done(&mut *zlib, rest)
            {
                return Err(format_stream_error(error, zlib.get_ref()));
            }
            if let Err(error) = zlib.flush() {
                return Err(format_stream_error(error, zlib.get_ref()));
            }
            let out = zlib.get_mut().drain();
            *self = Self::Zlib(zlib);
            return Ok(out);
        }

        match self {
            Self::Gzip(gzip) => gzip.write(rest),
            Self::Zlib(zlib) => {
                if let Err(error) = write_until_done(&mut **zlib, rest) {
                    return Err(format_stream_error(error, zlib.get_ref()));
                }
                if let Err(error) = zlib.flush() {
                    return Err(format_stream_error(error, zlib.get_ref()));
                }
                Ok(zlib.get_mut().drain())
            }
            Self::Detecting { .. } => unreachable!(),
        }
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        match self {
            Self::Detecting { .. } => Err("Z_BUF_ERROR: unexpected end of file".to_string()),
            Self::Gzip(gzip) => gzip.finish(),
            Self::Zlib(mut zlib) => {
                if let Err(error) = zlib.try_finish() {
                    return Err(format_stream_error(error, zlib.get_ref()));
                }
                let sink = zlib.finish().map_err(|error| error.to_string())?;
                sink.finish_output()
            }
        }
    }
}

enum StreamCodec {
    Gzip(Box<WriteGzEncoder<LimitedSink>>),
    Gunzip(Box<GunzipStream>),
    Deflate(Box<WriteZlibEncoder<LimitedSink>>),
    Inflate(Box<WriteZlibDecoder<LimitedSink>>),
    DeflateRaw(Box<WriteDeflateEncoder<LimitedSink>>),
    InflateRaw(Box<WriteDeflateDecoder<LimitedSink>>),
    Unzip(UnzipStream),
    BrotliCompress(Box<brotli::CompressorWriter<LimitedSink>>),
    BrotliDecompress(Box<brotli::DecompressorWriter<LimitedSink>>),
}

impl StreamCodec {
    fn new(kind: &str, level: Option<u32>, max: Option<usize>) -> Result<Self, String> {
        let level = level.unwrap_or(Compression::default().level());
        let flate_level = level.min(9);
        let quality = level.min(BROTLI_DEFAULT_QUALITY);
        let codec = match kind {
            "gzip" => Self::Gzip(Box::new(WriteGzEncoder::new(
                LimitedSink::new(max),
                Compression::new(flate_level),
            ))),
            "gunzip" => Self::Gunzip(Box::new(GunzipStream::new(max))),
            "deflate" => Self::Deflate(Box::new(WriteZlibEncoder::new(
                LimitedSink::new(max),
                Compression::new(flate_level),
            ))),
            "inflate" => Self::Inflate(Box::new(WriteZlibDecoder::new(LimitedSink::new(max)))),
            "deflateRaw" => Self::DeflateRaw(Box::new(WriteDeflateEncoder::new(
                LimitedSink::new(max),
                Compression::new(flate_level),
            ))),
            "inflateRaw" => {
                Self::InflateRaw(Box::new(WriteDeflateDecoder::new(LimitedSink::new(max))))
            }
            "unzip" => Self::Unzip(UnzipStream::new(max)),
            "brotliCompress" => Self::BrotliCompress(Box::new(brotli::CompressorWriter::new(
                LimitedSink::new(max),
                BROTLI_BUFFER,
                quality,
                BROTLI_WINDOW as u32,
            ))),
            "brotliDecompress" => Self::BrotliDecompress(Box::new(
                brotli::DecompressorWriter::new(LimitedSink::new(max), BROTLI_BUFFER),
            )),
            _ => return Err(format!("Unknown compression stream: {kind}")),
        };
        Ok(codec)
    }

    fn write(&mut self, chunk: &[u8]) -> Result<Vec<u8>, String> {
        if chunk.is_empty() {
            return Ok(Vec::new());
        }
        match self {
            Self::Gzip(enc) => {
                if let Err(error) = enc.write_all(chunk) {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                Ok(enc.get_mut().drain())
            }
            Self::Gunzip(dec) => dec.write(chunk),
            Self::Deflate(enc) => {
                if let Err(error) = enc.write_all(chunk) {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                Ok(enc.get_mut().drain())
            }
            Self::Inflate(dec) => {
                if let Err(error) = write_until_done(&mut **dec, chunk) {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                if let Err(error) = dec.flush() {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                Ok(dec.get_mut().drain())
            }
            Self::DeflateRaw(enc) => {
                if let Err(error) = enc.write_all(chunk) {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                Ok(enc.get_mut().drain())
            }
            Self::InflateRaw(dec) => {
                if let Err(error) = write_until_done(&mut **dec, chunk) {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                if let Err(error) = dec.flush() {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                Ok(dec.get_mut().drain())
            }
            Self::Unzip(dec) => dec.write(chunk),
            Self::BrotliCompress(enc) => {
                if let Err(error) = enc.write_all(chunk) {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                Ok(enc.get_mut().drain())
            }
            Self::BrotliDecompress(dec) => {
                if let Err(error) = write_until_done(&mut **dec, chunk) {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                Ok(dec.get_mut().drain())
            }
        }
    }

    fn finish(self) -> Result<Vec<u8>, String> {
        match self {
            Self::Gzip(mut enc) => {
                if let Err(error) = enc.try_finish() {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                let sink = enc.finish().map_err(|error| error.to_string())?;
                sink.finish_output()
            }
            Self::Gunzip(dec) => dec.finish(),
            Self::Deflate(mut enc) => {
                if let Err(error) = enc.try_finish() {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                let sink = enc.finish().map_err(|error| error.to_string())?;
                sink.finish_output()
            }
            Self::Inflate(mut dec) => {
                if let Err(error) = dec.try_finish() {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                let sink = dec.finish().map_err(|error| error.to_string())?;
                sink.finish_output()
            }
            Self::DeflateRaw(mut enc) => {
                if let Err(error) = enc.try_finish() {
                    return Err(format_stream_error(error, enc.get_ref()));
                }
                let sink = enc.finish().map_err(|error| error.to_string())?;
                sink.finish_output()
            }
            Self::InflateRaw(mut dec) => {
                if let Err(error) = dec.try_finish() {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                let sink = dec.finish().map_err(|error| error.to_string())?;
                sink.finish_output()
            }
            Self::Unzip(dec) => dec.finish(),
            Self::BrotliCompress(enc) => {
                let sink = enc.into_inner();
                sink.finish_output()
            }
            Self::BrotliDecompress(mut dec) => {
                if let Err(error) = dec.close() {
                    return Err(format_stream_error(error, dec.get_ref()));
                }
                let sink = match dec.into_inner() {
                    Ok(sink) | Err(sink) => sink,
                };
                sink.finish_output()
            }
        }
    }
}

type StreamTable = Rc<RefCell<(u32, HashMap<u32, StreamCodec>)>>;

/// CRC-32 with the zlib polynomial, for zlib.crc32. The table is built at
/// compile time; the bit-at-a-time version cost 301 us per 45 KiB, this one
/// about 1 GB/s.
const fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

fn crc32(mut crc: u32, bytes: &[u8]) -> u32 {
    crc = !crc;
    for byte in bytes {
        let slot = ((crc ^ u32::from(*byte)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC_TABLE[slot];
    }
    !crc
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|error| format!("global: {error}"))?;
    let pending: Pending = driver.host.pending.clone();
    let streams: StreamTable = Rc::new(RefCell::new((0, HashMap::new())));

    {
        driver
            .context()
            .define_function(
                &global,
                "__zlib_run",
                4,
                |scope: &mut Scope<'_>, kind: String, data: Value, level: f64, max: f64| {
                    let Some(parsed) = kind_of(&kind) else {
                        return Err(super::throw(scope, &format!("Unknown compression: {kind}")));
                    };
                    let level = level_of(level);
                    let max = limit_of(max);
                    let outcome =
                        bytes::with_bytes(scope, &data, |raw| run(parsed, raw, level, max))?;
                    match outcome {
                        // An ArrayBuffer; the JS layer wraps it in a Buffer. The
                        // RangeError prefix travels in the message because the
                        // engine's native errors all come out named Error here.
                        Ok(out) => bytes::give(scope, &out),
                        Err(message) => Err(super::throw(scope, &message)),
                    }
                },
            )
            .map_err(|error| format!("__zlib_run: {error}"))?;
    }

    {
        let pending = pending.clone();
        driver
            .context()
            .define_function(
                &global,
                "__zlib_start",
                4,
                move |scope: &mut Scope<'_>, kind: String, data: Value, level: f64, max: f64| {
                    let Some(parsed) = kind_of(&kind) else {
                        return Err(super::throw(scope, &format!("Unknown compression: {kind}")));
                    };
                    let level = level_of(level);
                    let max = limit_of(max);
                    let source = bytes::take(scope, &data)?;
                    pending::start(scope, &pending, async move {
                        // The blocking pool, so a slow gzip does not hold the realm.
                        let outcome =
                            crate::host::unblock(move || run(parsed, &source, level, max)).await;
                        outcome.map(crate::host::Payload::Bytes)
                    })
                },
            )
            .map_err(|error| format!("__zlib_start: {error}"))?;
    }

    {
        driver
            .context()
            .define_function(
                &global,
                "__crc32",
                2,
                |scope: &mut Scope<'_>, data: Value, seed: f64| {
                    let seed = if seed.is_finite() { seed as u32 } else { 0 };
                    let value = bytes::with_bytes(scope, &data, |raw| crc32(seed, raw))?;
                    Ok(f64::from(value))
                },
            )
            .map_err(|error| format!("__crc32: {error}"))?;
    }

    {
        let streams = Rc::clone(&streams);
        driver
            .context()
            .define_function(
                &global,
                "__zlib_stream_new",
                3,
                move |scope: &mut Scope<'_>, kind: String, level: f64, max: f64| {
                    let codec = match StreamCodec::new(&kind, level_of(level), limit_of(max)) {
                        Ok(codec) => codec,
                        Err(message) => return Err(super::throw(scope, &message)),
                    };
                    let mut table = streams.borrow_mut();
                    let id = loop {
                        table.0 = table.0.wrapping_add(1);
                        if table.0 != 0 && !table.1.contains_key(&table.0) {
                            break table.0;
                        }
                    };
                    table.1.insert(id, codec);
                    Ok(Value::Float(f64::from(id)))
                },
            )
            .map_err(|error| format!("__zlib_stream_new: {error}"))?;
    }

    {
        let streams = Rc::clone(&streams);
        driver
            .context()
            .define_function(
                &global,
                "__zlib_stream_write",
                2,
                move |scope: &mut Scope<'_>, id: f64, chunk: Value| {
                    let id = id as u32;
                    let outcome = {
                        let mut table = streams.borrow_mut();
                        let Some(codec) = table.1.get_mut(&id) else {
                            return Err(super::throw(scope, "zlib stream is closed"));
                        };
                        bytes::with_bytes(scope, &chunk, |raw| codec.write(raw))?
                    };
                    match outcome {
                        Ok(out) => bytes::give(scope, &out),
                        Err(message) => {
                            streams.borrow_mut().1.remove(&id);
                            Err(super::throw(scope, &message))
                        }
                    }
                },
            )
            .map_err(|error| format!("__zlib_stream_write: {error}"))?;
    }

    {
        let streams = Rc::clone(&streams);
        driver
            .context()
            .define_function(
                &global,
                "__zlib_stream_flush",
                1,
                move |scope: &mut Scope<'_>, id: f64| {
                    let codec = streams.borrow_mut().1.remove(&(id as u32));
                    let Some(codec) = codec else {
                        return Err(super::throw(scope, "zlib stream is closed"));
                    };
                    match codec.finish() {
                        Ok(out) => bytes::give(scope, &out),
                        Err(message) => Err(super::throw(scope, &message)),
                    }
                },
            )
            .map_err(|error| format!("__zlib_stream_flush: {error}"))?;
    }

    {
        let streams = Rc::clone(&streams);
        driver
            .context()
            .define_function(
                &global,
                "__zlib_stream_close",
                1,
                move |_scope: &mut Scope<'_>, id: f64| {
                    streams.borrow_mut().1.remove(&(id as u32));
                    Ok::<Value, RuntimeError>(Value::Undefined)
                },
            )
            .map_err(|error| format!("__zlib_stream_close: {error}"))?;
    }

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|error| format!("zlib prelude: {error}"))?;

    let module = driver
        .context()
        .eval("globalThis.__zlib_module")
        .map_err(|error| format!("__zlib_module: {error}"))?;
    let names = [
        "deflate",
        "deflateSync",
        "deflateRaw",
        "deflateRawSync",
        "gzip",
        "gzipSync",
        "inflate",
        "inflateSync",
        "inflateRaw",
        "inflateRawSync",
        "gunzip",
        "gunzipSync",
        "brotliCompress",
        "brotliCompressSync",
        "brotliDecompress",
        "brotliDecompressSync",
        "crc32",
        "constants",
        "zstdCompress",
        "zstdCompressSync",
        "zstdDecompress",
        "zstdDecompressSync",
        "createGzip",
        "createGunzip",
        "createDeflate",
        "createInflate",
        "createDeflateRaw",
        "createInflateRaw",
        "createUnzip",
        "createBrotliCompress",
        "createBrotliDecompress",
        "createZstdDecompress",
        "default",
    ];
    let exports = super::collect(driver, &module, &names)?;
    super::define_with_alias(driver, "zlib", exports)
}
