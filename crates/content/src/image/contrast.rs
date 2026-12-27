//! Keeping a logo readable: measure the logo against what is underneath it, try the brand's other
//! logos, and when none stands out put it on a plate in a colour that does.

use image::{Rgba, RgbaImage};

/// WCAG relative luminance of an sRGB colour.
pub fn luminance(c: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// WCAG contrast ratio, 1 to 21.
pub fn ratio(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Graphics need 3:1 against their background to be told apart (WCAG 1.4.11).
pub const ENOUGH: f32 = 3.0;

/// How well a logo placed at (`ox`, `oy`) stands out from `canvas`, 0 to 1: along the logo's
/// outline, each pixel's contrast with the pixel beneath it, counted up to [`ENOUGH`]. A logo
/// whose whole outline reaches 3:1 scores 1; one that melts into its background scores near 0.3.
pub fn legibility(canvas: &RgbaImage, logo: &RgbaImage, ox: i64, oy: i64) -> f32 {
    let (mut sum, mut all) = (0.0f32, 0.0f32);
    for (x, y, p) in logo.enumerate_pixels() {
        let a = p[3] as f32 / 255.0;
        // Only pixels on the logo's outline decide whether its shape can be seen.
        if a < 0.5 || !on_edge(logo, x, y) {
            continue;
        }
        let (cx, cy) = (ox + x as i64, oy + y as i64);
        if cx < 0 || cy < 0 || cx >= canvas.width() as i64 || cy >= canvas.height() as i64 {
            continue;
        }
        let under = canvas.get_pixel(cx as u32, cy as u32);
        all += a;
        sum += a * ratio([p[0], p[1], p[2]], [under[0], under[1], under[2]]).min(ENOUGH) / ENOUGH;
    }
    if all == 0.0 { 0.0 } else { sum / all }
}

fn on_edge(img: &RgbaImage, x: u32, y: u32) -> bool {
    let (w, h) = (img.width() as i64, img.height() as i64);
    for (dx, dy) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
        let (nx, ny) = (x as i64 + dx, y as i64 + dy);
        if nx < 0 || ny < 0 || nx >= w || ny >= h || img.get_pixel(nx as u32, ny as u32)[3] < 128 {
            return true;
        }
    }
    false
}

/// The score at which a logo is placed as it is.
pub const LEGIBLE: f32 = 0.9;

/// The plate colour, from `choices`, the logo reads best on, with that score.
pub fn plate_for(logo: &RgbaImage, choices: &[[u8; 4]]) -> ([u8; 4], f32) {
    choices
        .iter()
        .map(|c| (*c, legibility(&RgbaImage::from_pixel(logo.width(), logo.height(), Rgba(*c)), logo, 0, 0)))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or(([255, 255, 255, 255], 0.0))
}

/// A solid rounded plate of `w`×`h` for a logo to sit on.
pub fn plate(w: u32, h: u32, c: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(w, h, Rgba(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratios_match_wcag() {
        assert!((ratio([0, 0, 0], [255, 255, 255]) - 21.0).abs() < 0.01);
        assert!(ratio([232, 137, 28], [232, 137, 28]) < 1.01);
    }

    #[test]
    fn orange_logo_on_orange_needs_a_plate() {
        let mut logo = RgbaImage::new(40, 40);
        for (x, y, p) in logo.enumerate_pixels_mut() {
            if (x as i32 - 20).pow(2) + (y as i32 - 20).pow(2) < 300 {
                *p = Rgba([232, 137, 28, 255]);
            }
        }
        let orange = RgbaImage::from_pixel(100, 100, Rgba([232, 137, 28, 255]));
        assert!(legibility(&orange, &logo, 30, 30) < 0.4);
        let cream = RgbaImage::from_pixel(100, 100, Rgba([255, 246, 232, 255]));
        assert!(legibility(&cream, &logo, 30, 30) < LEGIBLE, "orange on cream is under 3:1");
        let dark = RgbaImage::from_pixel(100, 100, Rgba([43, 26, 18, 255]));
        assert!(legibility(&dark, &logo, 30, 30) >= LEGIBLE);
        let (p, score) = plate_for(&logo, &[[255, 246, 232, 255], [43, 26, 18, 255]]);
        assert_eq!(p, [43, 26, 18, 255]);
        assert!(score >= LEGIBLE);
    }
}
