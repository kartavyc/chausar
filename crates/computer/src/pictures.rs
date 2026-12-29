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
    masks(tree.iter().chain(focus.iter()), strict)
}

fn masks<'a>(nodes: impl Iterator<Item = &'a Node>, strict: bool) -> Result<Vec<[f64; 4]>> {
    let mut out: Vec<[f64; 4]> = vec![];
    for n in nodes {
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

/// A temporary question never inspects another window to make its masks.
pub(crate) fn reviewed(
    bounds: [f64; 4],
    read: impl Fn() -> Result<Vec<Node>>,
    take: impl FnOnce() -> Result<Vec<u8>>,
) -> Result<Vec<u8>> {
    let mut boxes = masks(read()?.iter(), true)?;
    let png = take()?;
    boxes.extend(masks(read()?.iter(), true)?);
    paint(&png, bounds, &boxes)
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

/// An owner-selected region is a crop of one identified window. A centre
/// point alone does not authorize any other app's pixels or accessibility text.
pub(crate) fn region(c: &dyn Computer, region: [f64; 4]) -> Result<(Vec<u8>, Vec<Node>)> {
    use crate::ops::inside;
    use crate::task::window::changed;
    let [x, y, w, h] = region;
    let observe = || {
        crate::capability::picture(&c.permissions())?;
        let pid = c.owner_at(x + w / 2., y + h / 2.).ok().flatten().ok_or_else(changed)?;
        let app = c
            .open_app(pid)
            .ok()
            .flatten()
            .filter(|app| crate::safety::blocked(app).is_none())
            .ok_or_else(changed)?;
        let wins = c.windows().map_err(|_| changed())?;
        let mut matches = wins.iter().filter(|win| win.belongs_to(&app) && inside(region, win.bounds));
        let win = matches.next().filter(|win| win.unique_in(&wins)).ok_or_else(changed)?;
        // Window order is front to back. A partly obscured selection
        // could otherwise reveal pixels the owner never saw.
        if matches.next().is_some()
            || wins.iter().take_while(|w| w.id != win.id).any(|above| {
                let [ax, ay, aw, ah] = above.bounds;
                ax < x + w && ay < y + h && x < ax + aw && y < ay + ah
            })
        {
            return Err(changed());
        }
        Ok((app, win.clone(), c.process_start(pid)))
    };
    let target = observe()?;
    let (app, win, _) = &target;
    let check = || if observe()? == target { Ok(()) } else { Err(changed()) };
    let bytes = screened_window(c, app, win, || {
        check()?;
        crate::capability::capture(c, crate::platform::Capture::Window(app, win))
    })?;
    check()?;
    // Never attach the text of a partly selected field or of a sibling
    // window at the same coordinates. Without a window reader omit text.
    let nodes = if let Some(reader) = c.window_reader(win) {
        let nodes = reader.nodes().map_err(|_| changed())?;
        if !reader.current() {
            return Err(changed());
        }
        scrub(nodes)
            .into_iter()
            .filter(|n| !keys::secret(n) && n.frame.is_some_and(|f| inside(f, region)))
            .collect()
    } else {
        vec![]
    };
    let png = crop(&bytes, win.bounds, region)?;
    check()?;
    Ok((png, nodes))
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
