//! xmas:image – Bun.Image-compatible API: decode, resize, encode JPEG/WebP/PNG.
//!
//! Host functions pass binary bytes directly through ArrayBuffer/TypedArray (zero base64) and run
//! decode/resize/encode on `crate::host::unblock` so large images neither stall the realm nor inflate the
//! JS heap:
//!   __image_metadata(bytes) → JSON "{width:N,height:N}" (header-only dimension read)
//!   __image_encode(bytes, resizes, format, quality) → Promise<ArrayBuffer>
//!     `resizes` is "" or semicolon-separated "w,h" pairs applied in order.
//!
//! API shape matches Bun.Image (see js/image.js).

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilterType, PngEncoder};
use image::{DynamicImage, ImageFormat, ImageReader, imageops::FilterType};
use tachyon::engine::api::core::{
    Context, JsString, NativeErrorKind, PromiseCapability, RuntimeError, Scope, Value,
};

use crate::driver::Driver;
use crate::host::Payload;
use crate::host::pending::Reply;
use crate::modules::bytes;

const PRELUDE: &str = include_str!("../../js/image.js");

fn text(body: &str) -> Result<Value, RuntimeError> {
    JsString::try_from_utf8(body)
        .map(Value::String)
        .map_err(|e| RuntimeError::Internal(e.to_string()))
}

fn settle(context: &mut Context, capability: PromiseCapability, reply: Reply) {
    match reply {
        Ok(Payload::Bytes(bytes)) => {
            let value = bytes::give(context, &bytes).unwrap_or(Value::Undefined);
            let _ = capability.resolve(context, value);
        }
        Ok(Payload::Text(_)) => {
            let _ = capability.resolve(context, Value::Undefined);
        }
        Err(message) => {
            let value = match context.new_native_error(NativeErrorKind::Internal, &message) {
                Ok(value) => value,
                Err(_) => Value::Undefined,
            };
            let _ = capability.reject(context, value);
        }
    }
}

fn process_image(
    source: &[u8],
    resizes: &str,
    format: &str,
    quality: f64,
) -> Result<Vec<u8>, String> {
    let mut img = image::load_from_memory(source).map_err(|e| format!("decode: {e}"))?;
    if !resizes.is_empty() {
        for step in resizes.split(';') {
            let Some((w_str, h_str)) = step.split_once(',') else {
                return Err(format!("invalid resize step: {step}"));
            };
            let w: u32 = w_str
                .parse()
                .map_err(|_| format!("invalid width: {w_str}"))?;
            let h: u32 = h_str
                .parse()
                .map_err(|_| format!("invalid height: {h_str}"))?;
            img = img.resize_exact(w.max(1), h.max(1), FilterType::Triangle);
        }
    }
    let mut out = Vec::new();
    let q = (quality.clamp(0.0, 100.0) as u8).max(1);
    match format {
        "jpeg" => {
            let enc = JpegEncoder::new_with_quality(&mut out, q);
            if img.color().has_alpha() {
                DynamicImage::ImageRgb8(img.to_rgb8())
                    .write_with_encoder(enc)
                    .map_err(|e| format!("jpeg encode: {e}"))?;
            } else {
                img.write_with_encoder(enc)
                    .map_err(|e| format!("jpeg encode: {e}"))?;
            }
        }
        "png" => {
            let enc = PngEncoder::new_with_quality(
                &mut out,
                CompressionType::Fast,
                PngFilterType::Sub,
            );
            img.write_with_encoder(enc)
                .map_err(|e| format!("png encode: {e}"))?;
        }
        "webp" => {
            img.write_to(&mut Cursor::new(&mut out), ImageFormat::WebP)
                .map_err(|e| format!("webp encode: {e}"))?;
        }
        other => return Err(format!("unknown format: {other}")),
    }
    Ok(out)
}

pub fn install(driver: &mut Driver) -> Result<(), String> {
    let global = driver
        .context()
        .global_object()
        .map_err(|e| format!("global: {e}"))?;
    let pending = driver.host.pending.clone();

    // __image_metadata(bytes) → JSON string "{width:N,height:N}"
    driver
        .context()
        .define_function(
            &global,
            "__image_metadata",
            1,
            move |scope: &mut Scope<'_>, data: Value| -> Result<Value, RuntimeError> {
                let dims = bytes::with_bytes(scope, &data, |raw| {
                    ImageReader::new(Cursor::new(raw))
                        .with_guessed_format()
                        .map_err(|e| format!("decode: {e}"))?
                        .into_dimensions()
                        .map_err(|e| format!("decode: {e}"))
                })?;
                match dims {
                    Ok((w, h)) => text(&format!(r#"{{"width":{w},"height":{h}}}"#)),
                    Err(e) => Err(super::throw(scope, &e)),
                }
            },
        )
        .map_err(|e| format!("__image_metadata: {e}"))?;

    // __image_encode(bytes, resizes, format, quality) → Promise<ArrayBuffer>
    driver
        .context()
        .define_function(
            &global,
            "__image_encode",
            4,
            move |scope: &mut Scope<'_>,
                  data: Value,
                  resizes: String,
                  format: String,
                  quality: f64|
                  -> Result<Value, RuntimeError> {
                let source = bytes::take(scope, &data)?;
                let capability = scope.new_promise()?;
                let promise = capability.promise.clone();
                let job = pending.park(Box::new(move |context: &mut Context, reply: Reply| {
                    settle(context, capability, reply);
                }));
                crate::host::io_runtime().spawn(async move {
                    let reply = crate::host::unblock(move || {
                        process_image(&source, &resizes, &format, quality).map(Payload::Bytes)
                    })
                    .await;
                    job.finish(reply);
                });
                Ok(Value::Object(promise))
            },
        )
        .map_err(|e| format!("__image_encode: {e}"))?;

    driver
        .context()
        .eval(PRELUDE)
        .map_err(|e| format!("image prelude: {e}"))?;
    let module = driver
        .context()
        .eval("globalThis.__image_module")
        .map_err(|e| format!("__image_module: {e}"))?;
    let names = ["Image", "default"];
    let exports = super::collect(driver, &module, &names)?;
    super::define_name(driver, "xmas:image", exports)
}
