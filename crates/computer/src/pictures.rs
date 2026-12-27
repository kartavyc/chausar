//! Pictures that never show a password. Before a picture leaves the function that took it, every
//! password, code or card field of the app in it is painted over by its frame; the values are never
//! read. When the field that has the keyboard cannot be checked, no picture is given, and the agent
//! is told why. The same rule keeps a secret field's value out of every list.

use crate::keys;
use crate::platform::{App, Computer, Node, Window};
use chausar_kernel::{Code, Error, Result};
use image::{ImageFormat, Rgba, RgbaImage};

/// A list as it may leave: what a password field holds is never in it.
pub fn scrub(mut nodes: Vec<Node>) -> Vec<Node> {
    for n in nodes.iter_mut() {
        if keys::secret(n) {
            n.value = None;
        }
    }
    nodes
}

fn unchecked() -> Error {
    Error::new(
        Code::NotAllowedNow,
        "No picture was taken: it could not be checked whether a password field is in it.",
    )
    .recovery("Read the app's controls with computer.tree instead, or ask the owner to look.")
}

/// The frames, in screen points, of every secret field of `pid`. `Err` when they cannot be known.
pub fn secret_frames(c: &dyn Computer, pid: i32) -> Result<Vec<[f64; 4]>> {
    fields(c, pid, false)
}

fn fields(c: &dyn Computer, pid: i32, strict: bool) -> Result<Vec<[f64; 4]>> {
    let tree = c.tree(pid, 4000).map_err(|_| unchecked())?;
    if strict && (tree.len() >= 4000 || crate::listing::shows_nothing(&tree)) {
        return Err(unchecked());
    }
    let focus = c.focused(pid).map_err(|_| unchecked())?;
    let mut out: Vec<[f64; 4]> = vec![];
    for n in tree.iter().chain(focus.iter()) {
        if keys::secret(n) {
            // A secret field with no frame cannot be covered: no picture.
            let frame @ [x, y, w, h] = n.frame.ok_or_else(unchecked)?;
            if strict && (w <= 0. || h <= 0. || ![x, y, x + w, y + h].into_iter().all(f64::is_finite)) {
                return Err(unchecked());
            }
            out.push(frame);
        }
    }
    Ok(out)
}

/// Paint over `boxes` (screen points) in a PNG of the area `area` (screen points).
pub fn cover(png: &[u8], area: [f64; 4], boxes: &[[f64; 4]]) -> Result<Vec<u8>> {
    if boxes.is_empty() {
        return Ok(png.to_vec());
    }
    paint(png, area, boxes)
}

fn paint(png: &[u8], area: [f64; 4], boxes: &[[f64; 4]]) -> Result<Vec<u8>> {
    let mut img: RgbaImage =
        image::load_from_memory_with_format(png, ImageFormat::Png).map_err(|_| unchecked())?.to_rgba8();
    let (w, h) = (img.width() as f64, img.height() as f64);
    if area[2] <= 0.0 || area[3] <= 0.0 {
        return Err(unchecked());
    }
    let (sx, sy) = (w / area[2], h / area[3]);
    for [bx, by, bw, bh] in boxes {
        // A little wider than the field, so no edge of a dot shows.
        let x0 = (((bx - area[0]) * sx) - 2.0).floor().clamp(0.0, w) as u32;
        let y0 = (((by - area[1]) * sy) - 2.0).floor().clamp(0.0, h) as u32;
        let x1 = (((bx + bw - area[0]) * sx) + 2.0).ceil().clamp(0.0, w) as u32;
        let y1 = (((by + bh - area[1]) * sy) + 2.0).ceil().clamp(0.0, h) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, Rgba([40, 40, 40, 255]));
            }
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, ImageFormat::Png).map_err(|_| unchecked())?;
    Ok(out.into_inner())
}

/// A picture of `area` with the secret fields of `pid` covered, or no picture.
pub fn safe_picture(
    c: &dyn Computer,
    pid: i32,
    area: [f64; 4],
    take: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    screened(c, pid, area, false, take)
}

pub(crate) fn screened_window(
    c: &dyn Computer,
    app: &App,
    window: &Window,
    take: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    screened(c, app.pid, window.bounds, true, take)
}

fn screened(
    c: &dyn Computer,
    pid: i32,
    area: [f64; 4],
    strict: bool,
    take: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let before = fields(c, pid, strict)?;
    let png = take()?;
    // Read again after: a field that appeared while the picture was taken is covered too.
    let mut boxes = fields(c, pid, strict)?;
    boxes.extend(before);
    if strict {
        // Even without fields, decode and re-encode only pixels. Never pass
        // through malformed bytes, animation frames or private PNG metadata.
        paint(&png, area, &boxes)
    } else {
        cover(&png, area, &boxes)
    }
}

/// Always crop the allowed window's screened pixels. A desktop rectangle
/// could include an unrelated window floating above the selected one.
pub(crate) fn crop(png: &[u8], area: [f64; 4], [x, y, w, h]: [f64; 4]) -> Result<Vec<u8>> {
    let img = image::load_from_memory_with_format(png, ImageFormat::Png).map_err(|_| unchecked())?;
    let sx = f64::from(img.width()) / area[2];
    let sy = f64::from(img.height()) / area[3];
    let left = ((x - area[0]) * sx).ceil() as u32;
    let top = ((y - area[1]) * sy).ceil() as u32;
    let right = (((x + w - area[0]) * sx).floor() as u32).min(img.width());
    let bottom = (((y + h - area[1]) * sy).floor() as u32).min(img.height());
    if right <= left || bottom <= top {
        return Err(unchecked());
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.crop_imm(left, top, right - left, bottom - top)
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| unchecked())?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, ImageFormat::Png).unwrap();
        out.into_inner()
    }
    #[test]
    fn a_box_is_covered_at_double_density() {
        // A window at (100, 50), 200 by 100 points, pictured at 2 pixels a point.
        let out = cover(&png(400, 200), [100.0, 50.0, 200.0, 100.0], &[[150.0, 70.0, 50.0, 10.0]]).unwrap();
        let img = image::load_from_memory(&out).unwrap().to_rgba8();
        assert_eq!(img.get_pixel(150, 50).0, [40, 40, 40, 255], "inside the field");
        assert_eq!(img.get_pixel(90, 50).0, [255, 255, 255, 255], "left of it");
        assert_eq!(img.get_pixel(150, 100).0, [255, 255, 255, 255], "below it");
    }
}
