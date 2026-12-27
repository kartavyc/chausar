//! Smart framing: pick the crop window of a target shape that keeps the most detail, with a gentle
//! pull towards the centre and towards skin-like colours. Deterministic and explainable.

use image::{RgbaImage, imageops::FilterType};

/// The best crop of `img` with aspect `aw:ah`, as `(x, y, w, h)` in pixels.
pub fn crop_window(img: &RgbaImage, aw: u32, ah: u32, focus: Option<(f32, f32)>) -> (u32, u32, u32, u32) {
    let (w, h) = (img.width(), img.height());
    let target = aw as f64 / ah as f64;
    let (cw, ch) = if (w as f64 / h as f64) > target {
        (((h as f64) * target).round().max(1.0) as u32, h)
    } else {
        (w, ((w as f64) / target).round().max(1.0) as u32)
    };
    let (cw, ch) = (cw.min(w), ch.min(h));
    if let Some((fx, fy)) = focus {
        let x = ((fx * w as f32) as i64 - cw as i64 / 2).clamp(0, (w - cw) as i64) as u32;
        let y = ((fy * h as f32) as i64 - ch as i64 / 2).clamp(0, (h - ch) as i64) as u32;
        return (x, y, cw, ch);
    }
    if cw == w && ch == h {
        return (0, 0, w, h);
    }
    // Work on a small copy: energy map from gradients, summed with an integral image.
    let scale = (128.0 / w.max(h) as f64).min(1.0);
    let (sw, sh) = (((w as f64) * scale).max(2.0) as u32, ((h as f64) * scale).max(2.0) as u32);
    let small = image::imageops::resize(img, sw, sh, FilterType::Triangle);
    let mut energy = vec![0f64; (sw * sh) as usize];
    for y in 1..sh - 1 {
        for x in 1..sw - 1 {
            let l = |x: u32, y: u32| {
                let p = small.get_pixel(x, y);
                0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64
            };
            let gx = l(x + 1, y) - l(x - 1, y);
            let gy = l(x, y + 1) - l(x, y - 1);
            let p = small.get_pixel(x, y);
            let (r, g, b) = (p[0] as f64, p[1] as f64, p[2] as f64);
            // Skin tones (wide band, all complexions) usually mean people: worth keeping.
            let skin = r > 60.0 && r > g && g > b && (r - b) > 15.0 && (r - g) < 120.0;
            energy[(y * sw + x) as usize] = (gx * gx + gy * gy).sqrt() + if skin { 40.0 } else { 0.0 };
        }
    }
    let mut integral = vec![0f64; ((sw + 1) * (sh + 1)) as usize];
    for y in 0..sh {
        for x in 0..sw {
            let i = ((y + 1) * (sw + 1) + x + 1) as usize;
            integral[i] = energy[(y * sw + x) as usize] + integral[i - 1] + integral[i - (sw + 1) as usize]
                - integral[i - (sw + 2) as usize];
        }
    }
    let sum = |x0: u32, y0: u32, x1: u32, y1: u32| {
        let at = |x: u32, y: u32| integral[(y * (sw + 1) + x) as usize];
        at(x1, y1) - at(x0, y1) - at(x1, y0) + at(x0, y0)
    };
    let (scw, sch) =
        (((cw as f64) * scale).round().max(1.0) as u32, ((ch as f64) * scale).round().max(1.0) as u32);
    let (scw, sch) = (scw.min(sw), sch.min(sh));
    let (mut best, mut bx, mut by) = (f64::MIN, 0, 0);
    for y in 0..=(sh - sch) {
        for x in 0..=(sw - scw) {
            let cx = (x as f64 + scw as f64 / 2.0) / sw as f64 - 0.5;
            let cy = (y as f64 + sch as f64 / 2.0) / sh as f64 - 0.5;
            let centre_pull = 1.0 - 0.6 * (cx * cx + cy * cy);
            let s = sum(x, y, x + scw, y + sch) * centre_pull;
            if s > best {
                (best, bx, by) = (s, x, y);
            }
        }
    }
    let x = ((bx as f64 / scale).round() as u32).min(w - cw);
    let y = ((by as f64 / scale).round() as u32).min(h - ch);
    (x, y, cw, ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_detailed_side() {
        // Flat grey on the left, a checkerboard on the right: a square crop of a wide image goes right.
        let img = RgbaImage::from_fn(400, 100, |x, y| {
            if x < 300 {
                image::Rgba([128, 128, 128, 255])
            } else if (x / 5 + y / 5) % 2 == 0 {
                image::Rgba([0, 0, 0, 255])
            } else {
                image::Rgba([255, 255, 255, 255])
            }
        });
        let (x, _, w, h) = crop_window(&img, 1, 1, None);
        assert_eq!((w, h), (100, 100));
        assert!(x >= 250, "crop at {x}");
        let (x, _, _, _) = crop_window(&img, 1, 1, Some((0.0, 0.5)));
        assert_eq!(x, 0);
    }
}
