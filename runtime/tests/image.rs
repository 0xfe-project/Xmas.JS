//! xmas:image – tests for the Bun.Image-compatible API.
#![cfg(feature = "image-module")]

use libxmasrt::testkit::{Harness, text_of};

// A 1x1 PNG as a base64 literal, inlined to avoid disk I/O.
fn png_expr() -> &'static str {
    "(()=>{const s=atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==');const a=new Uint8Array(s.length);for(let i=0;i<s.length;i++)a[i]=s.charCodeAt(i);return a;})()"
}

// Image work answers with a promise, so each test exports an async function and settles it,
// the way harness.rs::async_test_with_timer does.

#[test]
fn image_module_is_importable() {
    let mut h = Harness::with_modules();
    let ns = h
        .module(
            "app",
            "import { Image } from 'xmas:image';
             export const out = typeof Image;",
        )
        .unwrap();
    let value = h.property(&ns, "out").unwrap();
    assert_eq!(text_of(&value).unwrap(), "function");
}

#[test]
fn metadata_returns_width_and_height() {
    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         export async function test() {{
             const meta = await new Image({png}).metadata();
             return meta.width + ':' + meta.height;
         }}",
        png = png_expr()
    );
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    assert_eq!(text_of(&value).unwrap(), "1:1");
}

#[test]
fn png_encode_returns_bytes() {
    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         export async function test() {{
             const encoded = await new Image({png}).png().buffer();
             return (encoded instanceof Uint8Array) + ':' + (encoded.length > 0);
         }}",
        png = png_expr()
    );
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    assert_eq!(text_of(&value).unwrap(), "true:true");
}

#[test]
fn jpeg_encode_returns_bytes() {
    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         export async function test() {{
             const encoded = await new Image({png}).jpeg({{ quality: 80 }}).buffer();
             return (encoded instanceof Uint8Array) + ':' + (encoded.length > 0);
         }}",
        png = png_expr()
    );
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    assert_eq!(text_of(&value).unwrap(), "true:true");
}

#[test]
fn resize_then_encode_works() {
    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         export async function test() {{
             const encoded = await new Image({png}).resize(4, 4).png().buffer();
             return (encoded instanceof Uint8Array) + ':' + (encoded.length > 0);
         }}",
        png = png_expr()
    );
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    assert_eq!(text_of(&value).unwrap(), "true:true");
}

#[test]
fn webp_encode_returns_bytes() {
    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         export async function test() {{
             const encoded = await new Image({png}).webp({{ quality: 75 }}).buffer();
             return (encoded instanceof Uint8Array) + ':' + (encoded.length > 0);
         }}",
        png = png_expr()
    );
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    assert_eq!(text_of(&value).unwrap(), "true:true");
}

// --- consecutive transforms (task #577) ------------------------------------------------------
//
// Each step must start from the previous step's pixels, not from the original image. The source
// is generated here: a 200x200 PNG, black on the left half and white on the right, so a sharp
// vertical edge sits in the middle. The output comes back as a base64 PNG and is decoded in Rust.

fn edge_png_b64() -> String {
    use base64::Engine as _;
    let img = image::RgbaImage::from_fn(200, 200, |x, _| {
        if x < 100 {
            image::Rgba([0, 0, 0, 255])
        } else {
            image::Rgba([255, 255, 255, 255])
        }
    });
    let mut out = Vec::new();
    image::DynamicImage::ImageRgba8(img)
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(out)
}

/// Runs `body` (an async function body that gets `img`, an Image of the edge PNG, and `b64`,
/// which turns a Uint8Array into base64) and returns what it resolves to.
fn run_with_edge_image(body: &str) -> String {
    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         function b64(u) {{ let s = ''; for (let i = 0; i < u.length; i++) s += String.fromCharCode(u[i]); return btoa(s); }}
         export async function test() {{
             const s = atob('{png}');
             const a = new Uint8Array(s.length);
             for (let i = 0; i < s.length; i++) a[i] = s.charCodeAt(i);
             const img = new Image(a);
             {body}
         }}",
        png = edge_png_b64(),
    );
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    text_of(&value).unwrap()
}

fn decode_png(b64: &str) -> image::RgbaImage {
    use base64::Engine as _;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .unwrap();
    image::load_from_memory(&bytes).unwrap().to_rgba8()
}

/// How many pixels along the middle row are neither near-black nor near-white: the width of
/// the blurred band around the edge.
fn gray_band(img: &image::RgbaImage) -> usize {
    let y = img.height() / 2;
    (0..img.width())
        .filter(|&x| (32..=223).contains(&img.get_pixel(x, y)[0]))
        .count()
}

#[test]
fn consecutive_resizes_end_at_the_last_size() {
    let out = run_with_edge_image(
        "const first = img.resize(100, 100);
         const second = first.resize(50, 50);
         const chained = img.resize(100, 100).resize(50, 50);
         const m1 = await first.metadata();
         const m2 = await second.metadata();
         const m3 = await chained.metadata();
         const m0 = await img.metadata();
         return [m0.width, m0.height, m1.width, m1.height, m2.width, m2.height, m3.width, m3.height].join(':')
             + '|' + b64(await second.png().buffer());",
    );
    let (dims, png) = out.split_once('|').unwrap();
    // The original stays as it was; each resize reports its own size.
    assert_eq!(dims, "200:200:100:100:50:50:50:50");
    let decoded = decode_png(png);
    assert_eq!(decoded.dimensions(), (50, 50));
    // Black on the left, white on the right survives the two downscales.
    assert!(decoded.get_pixel(5, 25)[0] < 32);
    assert!(decoded.get_pixel(44, 25)[0] > 223);
}

#[test]
fn second_resize_starts_from_the_first_result() {
    // Shrinking to 4x4 first throws the sharp edge away, so growing that back to 50x50 has to
    // come out blurred. A resize from the original would keep the edge sharp.
    let out = run_with_edge_image(
        "const chained = img.resize(4, 4).resize(50, 50);
         const step = img.resize(4, 4);
         const consecutive = step.resize(50, 50);
         const direct = img.resize(50, 50);
         const pngs = [];
         for (const i of [chained, consecutive, direct]) pngs.push(b64(await i.png().buffer()));
         return pngs.join('|');",
    );
    let parts: Vec<&str> = out.split('|').collect();
    let (chained, consecutive, direct) = (
        decode_png(parts[0]),
        decode_png(parts[1]),
        decode_png(parts[2]),
    );
    for img in [&chained, &consecutive, &direct] {
        assert_eq!(img.dimensions(), (50, 50));
    }
    let (c, s, d) = (
        gray_band(&chained),
        gray_band(&consecutive),
        gray_band(&direct),
    );
    assert!(
        d <= 4,
        "a resize from the original keeps the edge sharp, got {d} gray pixels"
    );
    assert!(
        c >= 10,
        "chained resize should be blurred by the 4x4 step, got {c} gray pixels"
    );
    assert!(
        s >= 10,
        "consecutive resize should be blurred by the 4x4 step, got {s} gray pixels"
    );
    // Chaining and calling one after the other are the same operation.
    assert_eq!(chained.as_raw(), consecutive.as_raw());
}

#[test]
fn large_png_resize_and_encode_completes_quickly_and_rejects_bad_bytes() {
    let img = image::RgbImage::from_fn(1450, 1450, |x, y| {
        image::Rgb([
            ((x * 31 + y) & 255) as u8,
            ((x + y * 17) & 255) as u8,
            ((x ^ y) & 255) as u8,
        ])
    });
    let mut png = Vec::new();
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    use base64::Engine as _;
    let png_b64 = base64::engine::general_purpose::STANDARD.encode(&png);

    let mut h = Harness::with_modules();
    let src = format!(
        "import {{ Image }} from 'xmas:image';
         export async function test() {{
             const bin = Buffer.from('{png_b64}', 'base64');
             const meta = await new Image(bin).metadata();
             const shrunk = await new Image(bin).resize(1088, 1088).png().buffer();
             const shrunkMeta = await new Image(shrunk).metadata();
             let badErr = '';
             try {{ await new Image(Buffer.from([1, 2, 3, 4])).metadata(); }} catch (e) {{ badErr = String(e.message); }}
             let badEncode = '';
             try {{ await new Image(Buffer.from([1, 2, 3, 4])).png().buffer(); }} catch (e) {{ badEncode = String(e.message); }}
             return JSON.stringify({{ meta, shrunkMeta, isU8: shrunk instanceof Uint8Array, hasDecode: badErr.includes('decode'), hasEncErr: badEncode.includes('decode') }});
         }}"
    );
    let started = std::time::Instant::now();
    let ns = h.module("app", &src).unwrap();
    let promise = h.call(&ns, "test", &[]).unwrap();
    let value = libxmasrt::host::block_on(h.settle(promise)).unwrap();
    let elapsed = started.elapsed();
    let out: serde_json::Value = serde_json::from_str(&text_of(&value).unwrap()).unwrap();
    assert_eq!(out["meta"]["width"], 1450);
    assert_eq!(out["shrunkMeta"]["width"], 1088);
    assert_eq!(out["isU8"], true);
    assert_eq!(out["hasDecode"], true);
    assert_eq!(out["hasEncErr"], true);
    assert!(
        elapsed < std::time::Duration::from_secs(4),
        "took {:?}",
        elapsed
    );
}
