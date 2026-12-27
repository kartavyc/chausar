#![allow(dead_code)]

use base64::Engine as _;
use chausar_content::ContentModule;
use chausar_kernel::testkit;
use chausar_kernel::{Ctx, Kernel};
use image::{Rgb, RgbImage};
use serde_json::{Value, json};

pub async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(ContentModule)]).await
}

pub async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

/// A made-up photo: a sky gradient, a "house" and a bright "window", so smart crops have detail
/// to find. `seed` shifts colours so each picture is different.
pub fn photo(w: u32, h: u32, seed: u8) -> Vec<u8> {
    let mut img = RgbImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let t = y as f32 / h as f32;
        *p = Rgb([(90.0 + 120.0 * t) as u8 ^ seed, (140.0 + 60.0 * t) as u8, (220.0 - 90.0 * t) as u8]);
        let (hx, hy) = (w * 6 / 10, h * 5 / 10);
        if x > hx && x < hx + w / 4 && y > hy && y < hy + h / 3 {
            *p = Rgb([180u8.wrapping_add(seed), 90, 60]);
            if (x / 12 + y / 12) % 3 == 0 {
                *p = Rgb([250, 240, 200]);
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).expect("jpeg");
    out.into_inner()
}

#[allow(dead_code)]
pub fn b64d(text: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(text).unwrap()
}
pub fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

pub async fn import(c: &Ctx, name: &str, bytes: &[u8], extra: Value) -> Value {
    let mut input =
        json!({"base64": b64(bytes), "name": name, "rights": {"licence": "owned", "owner": "Test Studio"}});
    if let (Some(o), Some(e)) = (input.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            o.insert(k.clone(), v.clone());
        }
    }
    call(c, "content.asset_import", input).await
}

pub fn ffmpeg_ready(k: &Kernel) -> bool {
    chausar_content::tools::find_ffmpeg(k).is_some()
}

/// Wait for a render to settle, up to `secs` real seconds.
pub async fn wait_render(c: &Ctx, id: &str, secs: u64) -> Value {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        let r = call(c, "content.render_get", json!({"id": id})).await;
        let st = r["state"].as_str().unwrap_or("").to_string();
        if ["done", "failed", "cancelled"].contains(&st.as_str()) || std::time::Instant::now() > end {
            return r;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
}
