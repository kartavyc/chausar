//! Colour and light adjustments and filters on straight-alpha RGBA pixels.

use super::{Adjust, FilterKind};
use image::{RgbaImage, imageops};

fn lum(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Apply every non-zero adjustment in a fixed, documented order: exposure, brightness, contrast,
/// shadows and highlights, warmth, saturation, vibrance.
pub fn apply(img: &mut RgbaImage, a: &Adjust) {
    if *a == Adjust::default() {
        return;
    }
    let exposure = 2f32.powf(a.exposure / 50.0);
    let bright = a.brightness / 100.0 * 0.4;
    let contrast = 1.0 + a.contrast / 100.0;
    let sat = 1.0 + a.saturation / 100.0;
    let warm = a.warmth / 100.0 * 0.12;
    let vib = a.vibrance / 100.0;
    let (sh, hi) = (a.shadows / 100.0 * 0.35, a.highlights / 100.0 * 0.35);
    for p in img.pixels_mut() {
        let mut c = [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0];
        for v in &mut c {
            *v *= exposure;
            *v += bright;
            *v = (*v - 0.5) * contrast + 0.5;
        }
        let l = lum(c[0], c[1], c[2]).clamp(0.0, 1.0);
        // Lift or lower the dark and bright ends separately, weighted by how dark or bright.
        let shadow_w = (1.0 - l).powi(2);
        let high_w = l.powi(2);
        for v in &mut c {
            *v += sh * shadow_w + hi * high_w;
        }
        c[0] += warm;
        c[2] -= warm;
        let l = lum(c[0], c[1], c[2]);
        let max = c.iter().cloned().fold(f32::MIN, f32::max);
        let min = c.iter().cloned().fold(f32::MAX, f32::min);
        // Vibrance boosts dull colours more than vivid ones.
        let s = sat * (1.0 + vib * (1.0 - (max - min).clamp(0.0, 1.0)));
        for v in &mut c {
            *v = l + (*v - l) * s;
        }
        for (i, v) in c.iter().enumerate() {
            p[i] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

pub fn filter(img: &mut RgbaImage, kind: FilterKind, amount: f32) {
    let t = (amount / 100.0).clamp(0.0, 1.0);
    match kind {
        FilterKind::Blur => {
            let sigma = 0.5 + t * img.width().min(img.height()) as f32 / 60.0;
            *img = imageops::blur(img, sigma);
        }
        FilterKind::Sharpen => {
            *img = imageops::unsharpen(img, 1.2, (20.0 * (1.0 - t)) as i32);
        }
        FilterKind::Grayscale | FilterKind::Sepia => {
            for p in img.pixels_mut() {
                let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
                let l = lum(r, g, b);
                let target = if kind == FilterKind::Sepia {
                    [(l * 1.07).min(255.0), l * 0.74 + 20.0, l * 0.43 + 10.0]
                } else {
                    [l, l, l]
                };
                for (i, v) in [r, g, b].iter().enumerate() {
                    p[i] = (v + (target[i] - v) * t).clamp(0.0, 255.0) as u8;
                }
            }
        }
        FilterKind::Vignette => {
            let (w, h) = (img.width() as f32, img.height() as f32);
            let (cx, cy) = (w / 2.0, h / 2.0);
            let max = (cx * cx + cy * cy).sqrt();
            for (x, y, p) in img.enumerate_pixels_mut() {
                let d = (((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt() / max).clamp(0.0, 1.0);
                let k = 1.0 - t * 0.8 * ((d - 0.45).max(0.0) / 0.55).powi(2);
                for i in 0..3 {
                    p[i] = (p[i] as f32 * k) as u8;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brightness_and_grayscale() {
        let mut img = RgbaImage::from_pixel(4, 4, image::Rgba([100, 50, 200, 255]));
        apply(&mut img, &Adjust { brightness: 50.0, ..Default::default() });
        assert!(img.get_pixel(0, 0)[0] > 100);
        filter(&mut img, FilterKind::Grayscale, 100.0);
        let p = img.get_pixel(1, 1);
        assert!(p[0].abs_diff(p[1]) <= 1 && p[1].abs_diff(p[2]) <= 1);
    }

    #[test]
    fn zero_adjustment_changes_nothing() {
        let mut img = RgbaImage::from_pixel(2, 2, image::Rgba([12, 34, 56, 255]));
        apply(&mut img, &Adjust::default());
        assert_eq!(img.get_pixel(0, 0).0, [12, 34, 56, 255]);
    }
}
