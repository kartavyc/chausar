//! The one renderer for image edits and designs. Previews and exports both come from here.

use super::text::{Fonts, Layout};
use super::{Align, Doc, Fit, FitMode, Rect, Shape, Step, TextStyle, VAlign, adjust, contrast, smart};
use crate::brand::BrandKit;
use chausar_kernel::{Error, Result};
use image::{GrayImage, Rgba, RgbaImage, imageops, imageops::FilterType};
use std::sync::Arc;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, SpreadMode, Transform,
};

/// What a render may reach: library bytes, the brand kit, fonts and the local cut-out model.
pub type AssetFn<'a> = Box<dyn Fn(&str) -> Result<Vec<u8>> + 'a>;
pub type MatteFn<'a> = Box<dyn Fn(&RgbaImage) -> Result<GrayImage> + 'a>;
pub struct Env<'a> {
    pub asset: AssetFn<'a>,
    pub brand: Option<BrandKit>,
    pub fonts: Arc<Fonts>,
    pub matte: Option<MatteFn<'a>>,
}

/// Parse `#RRGGBB[AA]`, a few names, or a `brand.*` token.
pub fn colour(spec: &str, brand: Option<&BrandKit>) -> Result<[u8; 4]> {
    let s = spec.trim();
    let resolved = if let Some(key) = s.strip_prefix("brand.") {
        // Without a kit (or a colour for this role) templates still work in neutral colours.
        match (brand.and_then(|b| b.colour(key)), key) {
            (Some(c), _) => c.to_string(),
            (None, "background") => "#FFFFFF".into(),
            (None, "text") => "#111827".into(),
            (None, "primary") => "#1F2937".into(),
            (None, "secondary") => "#4B5563".into(),
            (None, "accent") => "#F59E0B".into(),
            (None, _) => {
                return Err(Error::invalid(format!("The brand kit has no {key} colour."))
                    .recovery("Add it to the brand kit, or use a colour code."));
            }
        }
    } else {
        s.to_string()
    };
    match resolved.to_ascii_lowercase().as_str() {
        "white" => return Ok([255, 255, 255, 255]),
        "black" => return Ok([0, 0, 0, 255]),
        "transparent" | "none" => return Ok([0, 0, 0, 0]),
        _ => {}
    }
    let h = resolved.trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("zz"), 16);
    match h.len() {
        6 | 8 => {
            let a = if h.len() == 8 { byte(6) } else { Ok(255) };
            match (byte(0), byte(2), byte(4), a) {
                (Ok(r), Ok(g), Ok(b), Ok(a)) => Ok([r, g, b, a]),
                _ => Err(Error::invalid(format!("\"{spec}\" is not a colour."))),
            }
        }
        _ => Err(Error::invalid(format!("\"{spec}\" is not a colour. Use a code like #1F6FEB."))),
    }
}

pub(super) fn paint(c: [u8; 4]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], c[3]);
    p.anti_alias = true;
    p
}

fn to_pixmap(img: &RgbaImage) -> Pixmap {
    let mut pm = Pixmap::new(img.width(), img.height()).expect("non-empty canvas");
    for (dst, src) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        *dst = tiny_skia::ColorU8::from_rgba(src[0], src[1], src[2], src[3]).premultiply();
    }
    pm
}
fn from_pixmap(pm: &Pixmap) -> RgbaImage {
    let mut img = RgbaImage::new(pm.width(), pm.height());
    for (dst, src) in img.pixels_mut().zip(pm.pixels()) {
        let c = src.demultiply();
        *dst = Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    img
}

/// Canvas size of a doc before steps run.
pub fn canvas_size(doc: &Doc, source: Option<(u32, u32)>) -> (u32, u32) {
    if let (Some(w), Some(h)) = (doc.width, doc.height) {
        return (w, h);
    }
    if let Some(p) = doc.preset.as_deref().and_then(crate::presets::find) {
        return (p.width, p.height);
    }
    source.unwrap_or((1080, 1080))
}

pub fn render(doc: &Doc, env: &Env) -> Result<RgbaImage> {
    let source =
        doc.source.as_deref().map(|id| (env.asset)(id).and_then(|b| crate::media::decode(&b))).transpose()?;
    let (w, h) = canvas_size(doc, source.as_ref().map(|s| (s.width(), s.height())));
    let mut canvas = match source {
        Some(src) => {
            let src = src.to_rgba8();
            if (src.width(), src.height()) == (w, h) {
                src
            } else {
                reframe(&src, w, h, FitMode::Smart, None)
            }
        }
        None => {
            let bg = colour(doc.background.as_deref().unwrap_or("#FFFFFF"), env.brand.as_ref())?;
            RgbaImage::from_pixel(w, h, Rgba(bg))
        }
    };
    if doc.source.is_some()
        && let Some(bg) = &doc.background
    {
        // A background under a photo shows through transparent parts (after a cut-out, say).
        let c = colour(bg, env.brand.as_ref())?;
        let mut base = RgbaImage::from_pixel(canvas.width(), canvas.height(), Rgba(c));
        imageops::overlay(&mut base, &canvas, 0, 0);
        canvas = base;
    }
    for step in &doc.steps {
        canvas = run(canvas, step, doc, env)?;
    }
    Ok(canvas)
}

/// Reframe to exactly `w`×`h`.
pub fn reframe(src: &RgbaImage, w: u32, h: u32, mode: FitMode, focus: Option<(f32, f32)>) -> RgbaImage {
    match mode {
        FitMode::ContainBlur => {
            let mut back = cover(src, w, h, None);
            back = imageops::blur(&back, (w.min(h) as f32 / 30.0).max(2.0));
            adjust::apply(&mut back, &super::Adjust { brightness: -25.0, ..Default::default() });
            let fore = contain(src, w, h);
            let (x, y) = ((w - fore.width()) / 2, (h - fore.height()) / 2);
            imageops::overlay(&mut back, &fore, x as i64, y as i64);
            back
        }
        FitMode::Centre => cover(src, w, h, Some((0.5, 0.5))),
        FitMode::Smart => cover(src, w, h, focus),
    }
}
fn cover(src: &RgbaImage, w: u32, h: u32, focus: Option<(f32, f32)>) -> RgbaImage {
    let (x, y, cw, ch) = smart::crop_window(src, w, h, focus);
    let cropped = imageops::crop_imm(src, x, y, cw, ch).to_image();
    imageops::resize(&cropped, w, h, FilterType::Lanczos3)
}
fn contain(src: &RgbaImage, w: u32, h: u32) -> RgbaImage {
    let s = (w as f32 / src.width() as f32).min(h as f32 / src.height() as f32);
    let (nw, nh) =
        (((src.width() as f32 * s).round() as u32).max(1), ((src.height() as f32 * s).round() as u32).max(1));
    imageops::resize(src, nw.min(w), nh.min(h), FilterType::Lanczos3)
}

/// Pixels on a 1080-pixel reference scaled to this canvas.
fn unit(canvas: &RgbaImage, v: f32) -> f32 {
    v * canvas.width().min(canvas.height()) as f32 / 1080.0
}

fn run(mut canvas: RgbaImage, step: &Step, doc: &Doc, env: &Env) -> Result<RgbaImage> {
    let (cw, ch) = (canvas.width(), canvas.height());
    Ok(match step {
        Step::Markup { marks } => {
            let mut pm = to_pixmap(&canvas);
            super::markup::draw(&mut pm, marks, env)?;
            from_pixmap(&pm)
        }
        Step::Crop { rect } => {
            let (x, y, w, h) = rect.px(cw, ch);
            let (x, y) = (x.clamp(0.0, cw as f32 - 1.0) as u32, y.clamp(0.0, ch as f32 - 1.0) as u32);
            let (w, h) = ((w as u32).clamp(1, cw - x), (h as u32).clamp(1, ch - y));
            imageops::crop_imm(&canvas, x, y, w, h).to_image()
        }
        Step::Resize { width, height, fit } => {
            let h = height.unwrap_or(((*width as f32) * ch as f32 / cw as f32).round().max(1.0) as u32);
            match fit {
                Fit::Fill => imageops::resize(&canvas, *width, h, FilterType::Lanczos3),
                Fit::Cover => cover(&canvas, *width, h, Some((0.5, 0.5))),
                Fit::Contain => {
                    let inner = contain(&canvas, *width, h);
                    let mut out = RgbaImage::new(*width, h);
                    imageops::overlay(
                        &mut out,
                        &inner,
                        ((*width - inner.width()) / 2) as i64,
                        ((h - inner.height()) / 2) as i64,
                    );
                    out
                }
            }
        }
        Step::Format { preset, width, height, mode, focus } => {
            let (w, h) = match (preset.as_deref().and_then(crate::presets::find), width, height) {
                (Some(p), _, _) => (p.width, p.height),
                (None, Some(w), Some(h)) => (*w, *h),
                _ => return Err(Error::invalid("Say which format: a preset name, or a width and height.")),
            };
            reframe(&canvas, w, h, *mode, *focus)
        }
        Step::Rotate { quarter_turns } => match quarter_turns.rem_euclid(4) {
            1 => imageops::rotate90(&canvas),
            2 => imageops::rotate180(&canvas),
            3 => imageops::rotate270(&canvas),
            _ => canvas,
        },
        Step::Flip { horizontal, vertical } => {
            if *horizontal {
                imageops::flip_horizontal_in_place(&mut canvas);
            }
            if *vertical {
                imageops::flip_vertical_in_place(&mut canvas);
            }
            canvas
        }
        Step::Adjust(a) => {
            adjust::apply(&mut canvas, a);
            canvas
        }
        Step::Filter { kind, amount } => {
            adjust::filter(&mut canvas, *kind, *amount);
            canvas
        }
        Step::Image { asset_id, logo, rect, fit, opacity, radius, remove_background, adjust: adj } => {
            let id = match (asset_id, logo) {
                (Some(id), _) if id.starts_with("{{") => {
                    let key = id.trim_matches(|c| c == '{' || c == '}');
                    doc.slots
                        .get(key)
                        .cloned()
                        .ok_or_else(|| Error::invalid(format!("Choose a picture for \"{key}\".")))?
                }
                (Some(id), _) => id.clone(),
                (None, Some(name)) => {
                    // No logo in the kit yet: leave the space empty rather than fail the design.
                    let Some(brand) = env.brand.as_ref() else { return Ok(canvas) };
                    let want = if name.is_empty() || name == "primary" { None } else { Some(name.as_str()) };
                    let Some(first) = brand.logo(want) else { return Ok(canvas) };
                    let mut ids = vec![first.to_string()];
                    ids.extend(brand.logos.iter().map(|l| l.asset_id.clone()).filter(|i| i != first));
                    place_logo(&mut canvas, &ids, rect, *fit, *opacity, env)?;
                    return Ok(canvas);
                }
                _ => return Err(Error::invalid("Say which picture to place.")),
            };
            let mut img = crate::media::decode(&(env.asset)(&id)?)?.to_rgba8();
            if *remove_background {
                img = cut_out(img, env)?;
            }
            if let Some(a) = adj {
                adjust::apply(&mut img, a);
            }
            let (x, y, w, h) = rect.px(cw, ch);
            let (bw, bh) = ((w.round() as u32).max(1), (h.round() as u32).max(1));
            let placed = match fit {
                Fit::Cover => cover(&img, bw, bh, None),
                Fit::Fill => imageops::resize(&img, bw, bh, FilterType::Lanczos3),
                Fit::Contain => contain(&img, bw, bh),
            };
            let (ox, oy) = (x + (bw - placed.width()) as f32 / 2.0, y + (bh - placed.height()) as f32 / 2.0);
            let r = unit(&canvas, *radius);
            blend(&mut canvas, &placed, ox.round() as i64, oy.round() as i64, *opacity, r);
            canvas
        }
        Step::Text { text, rect, style } => {
            let filled = fill_text(text, doc, env.brand.as_ref());
            draw_text(&mut canvas, &filled, rect, style, env)?;
            canvas
        }
        Step::Shape { shape, rect, fill, stroke, stroke_width, radius, opacity } => {
            let mut pm = to_pixmap(&canvas);
            let (x, y, w, h) = rect.px(cw, ch);
            let path = match shape {
                Shape::Rect => rounded(x, y, w, h, unit(&canvas, *radius)),
                Shape::Ellipse => {
                    tiny_skia::Rect::from_xywh(x, y, w.max(1.0), h.max(1.0)).and_then(PathBuilder::from_oval)
                }
                Shape::Line => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(x, y);
                    pb.line_to(x + w, y + h);
                    pb.finish()
                }
            }
            .ok_or_else(|| Error::invalid("That shape has no size."))?;
            let alpha = |mut c: [u8; 4]| {
                c[3] = (c[3] as f32 * opacity.clamp(0.0, 1.0)) as u8;
                c
            };
            if let Some(f) = fill
                && *shape != Shape::Line
            {
                pm.fill_path(
                    &path,
                    &paint(alpha(colour(f, env.brand.as_ref())?)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            if let Some(s) = stroke {
                let st =
                    tiny_skia::Stroke { width: unit(&canvas, stroke_width.max(1.0)), ..Default::default() };
                pm.stroke_path(
                    &path,
                    &paint(alpha(colour(s, env.brand.as_ref())?)),
                    &st,
                    Transform::identity(),
                    None,
                );
            }
            from_pixmap(&pm)
        }
        Step::Gradient { rect, from, to, angle } => {
            let mut pm = to_pixmap(&canvas);
            let (x, y, w, h) = rect.px(cw, ch);
            let (a, b) = (colour(from, env.brand.as_ref())?, colour(to, env.brand.as_ref())?);
            let rad = angle.to_radians();
            let (cx, cy, half) =
                (x + w / 2.0, y + h / 2.0, (w.abs() * rad.cos().abs() + h.abs() * rad.sin().abs()) / 2.0);
            let (dx, dy) = (rad.cos() * half, rad.sin() * half);
            let shader = LinearGradient::new(
                Point::from_xy(cx - dx, cy - dy),
                Point::from_xy(cx + dx, cy + dy),
                vec![
                    GradientStop::new(0.0, Color::from_rgba8(a[0], a[1], a[2], a[3])),
                    GradientStop::new(1.0, Color::from_rgba8(b[0], b[1], b[2], b[3])),
                ],
                SpreadMode::Pad,
                Transform::identity(),
            )
            .ok_or_else(|| Error::invalid("That fade has no size."))?;
            let p = Paint { shader, anti_alias: true, ..Default::default() };
            if let Some(r) = tiny_skia::Rect::from_xywh(x, y, w, h) {
                pm.fill_rect(r, &p, Transform::identity(), None);
            }
            from_pixmap(&pm)
        }
        Step::RemoveBackground {} => cut_out(canvas, env)?,
        Step::Upscale { factor } => {
            let big = imageops::resize(&canvas, cw * factor, ch * factor, FilterType::Lanczos3);
            imageops::unsharpen(&big, 0.8, 4)
        }
    })
}

/// Place a brand logo where it can be seen: the first of the kit's logos whose outline stands out
/// from what is underneath, or else the best one on a plate in the brand colour that contrasts most.
fn place_logo(
    canvas: &mut RgbaImage,
    ids: &[String],
    rect: &Rect,
    fit: Fit,
    opacity: f32,
    env: &Env,
) -> Result<()> {
    let (x, y, w, h) = rect.px(canvas.width(), canvas.height());
    let (bw, bh) = ((w.round() as u32).max(1), (h.round() as u32).max(1));
    let mut best: Option<(f32, RgbaImage, i64, i64)> = None;
    for id in ids {
        let img = crate::media::decode(&(env.asset)(id)?)?.to_rgba8();
        let placed = match fit {
            Fit::Cover => cover(&img, bw, bh, None),
            Fit::Fill => imageops::resize(&img, bw, bh, FilterType::Lanczos3),
            Fit::Contain => contain(&img, bw, bh),
        };
        // Keep the logo on the rect's leading edge so it lines up with the text beside it.
        let ox = x.round() as i64;
        let oy = (y + (bh - placed.height()) as f32 / 2.0).round() as i64;
        let share = contrast::legibility(canvas, &placed, ox, oy);
        if share >= contrast::LEGIBLE {
            blend(canvas, &placed, ox, oy, opacity, 0.0);
            return Ok(());
        }
        if best.as_ref().is_none_or(|b| share > b.0) {
            best = Some((share, placed, ox, oy));
        }
    }
    let Some((score, logo, ox, oy)) = best else { return Ok(()) };
    let mut choices: Vec<[u8; 4]> = env
        .brand
        .as_ref()
        .map(|b| b.colours.iter().filter_map(|c| colour(&c.hex, None).ok()).collect())
        .unwrap_or_default();
    choices.extend([[255, 255, 255, 255], [17, 17, 17, 255]]);
    let (colour, on_plate) = contrast::plate_for(&logo, &choices);
    // A plate only where it makes the logo clearly easier to see; on the brand's own background
    // the logo stays as the brand draws it.
    if on_plate < score + 0.1 {
        blend(canvas, &logo, ox, oy, opacity, 0.0);
        return Ok(());
    }
    let pad = (logo.height().min(logo.width()) as f32 * 0.22).round() as i64;
    let plate = contrast::plate(logo.width() + 2 * pad as u32, logo.height() + 2 * pad as u32, colour);
    let radius = plate.height().min(plate.width()) as f32 * 0.25;
    blend(canvas, &plate, ox, oy - pad, opacity, radius);
    blend(canvas, &logo, ox + pad, oy, opacity, 0.0);
    Ok(())
}

fn cut_out(mut img: RgbaImage, env: &Env) -> Result<RgbaImage> {
    let matte = env.matte.as_ref().ok_or_else(|| {
        Error::missing("model:u2netp", "Background removal needs its model on this computer.")
            .recovery("Agree to fetch the background removal model in Content settings, then try again.")
    })?;
    let mask = matte(&img)?;
    for (p, m) in img.pixels_mut().zip(mask.pixels()) {
        p[3] = ((p[3] as u16 * m[0] as u16) / 255) as u8;
    }
    Ok(img)
}

fn fill_text(text: &str, doc: &Doc, brand: Option<&BrandKit>) -> String {
    let mut out = text.to_string();
    for (k, v) in &doc.slots {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    match brand {
        Some(b) => b.fill(&out),
        None => out,
    }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    if r < 0.5 {
        return tiny_skia::Rect::from_xywh(x, y, w, h).map(PathBuilder::from_rect);
    }
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

/// Straight-alpha "over" with opacity and rounded corners.
fn blend(dst: &mut RgbaImage, src: &RgbaImage, ox: i64, oy: i64, opacity: f32, radius: f32) {
    let (sw, sh) = (src.width() as f32, src.height() as f32);
    for (sx, sy, p) in src.enumerate_pixels() {
        let (dx, dy) = (ox + sx as i64, oy + sy as i64);
        if dx < 0 || dy < 0 || dx >= dst.width() as i64 || dy >= dst.height() as i64 {
            continue;
        }
        let mut a = p[3] as f32 / 255.0 * opacity.clamp(0.0, 1.0);
        if radius > 0.5 {
            let (fx, fy) = (sx as f32 + 0.5, sy as f32 + 0.5);
            let cx = fx.clamp(radius, sw - radius);
            let cy = fy.clamp(radius, sh - radius);
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt();
            a *= (radius - d + 0.5).clamp(0.0, 1.0);
        }
        if a <= 0.0 {
            continue;
        }
        let d = dst.get_pixel_mut(dx as u32, dy as u32);
        let da = d[3] as f32 / 255.0;
        let oa = a + da * (1.0 - a);
        for i in 0..3 {
            let v = (p[i] as f32 * a + d[i] as f32 * da * (1.0 - a)) / oa.max(1e-6);
            d[i] = v.round().clamp(0.0, 255.0) as u8;
        }
        d[3] = (oa * 255.0).round() as u8;
    }
}

fn draw_text(canvas: &mut RgbaImage, text: &str, rect: &Rect, style: &TextStyle, env: &Env) -> Result<()> {
    let text = if style.uppercase { text.to_uppercase() } else { text.to_string() };
    if text.trim().is_empty() {
        return Ok(());
    }
    let brand = env.brand.as_ref();
    let (family, brand_weight) = match style.font.as_deref() {
        Some(f) if f.starts_with("brand.") => {
            let bf = brand.and_then(|b| b.font(&f["brand.".len()..]));
            (
                bf.map(|bf| bf.asset_id.clone().unwrap_or_else(|| bf.family.clone())),
                bf.and_then(|bf| bf.weight),
            )
        }
        Some(f) => (Some(f.to_string()), None),
        None => (
            brand
                .and_then(|b| b.font("body"))
                .map(|bf| bf.asset_id.clone().unwrap_or_else(|| bf.family.clone())),
            None,
        ),
    };
    let weight = style.weight.or(brand_weight).unwrap_or(400);
    let mut layout = Layout::new(&env.fonts, family.as_deref(), weight)?;
    let (cw, ch) = (canvas.width(), canvas.height());
    let (x, y, w, h) = rect.px(cw, ch);
    let pad = unit(canvas, style.padding.unwrap_or(if style.background.is_some() { 24.0 } else { 0.0 }));
    let (iw, ih) = ((w - 2.0 * pad).max(1.0), (h - 2.0 * pad).max(1.0));
    let lh = style.line_height.unwrap_or(1.25);
    let mut size = unit(canvas, style.size.unwrap_or(64.0));
    let shrink = style.shrink_to_fit.unwrap_or(true);
    let mut lines = layout.wrap(&text, size, iw);
    while shrink && size > 6.0 {
        let tall = lines.len() as f32 * size * lh > ih;
        let wide = lines.iter().any(|l| layout.measure(l, size) > iw);
        if !tall && !wide {
            break;
        }
        size *= 0.93;
        lines = layout.wrap(&text, size, iw);
    }
    let (ascent, descent) = layout.metrics(size);
    let line_px = size * lh;
    let block_h = line_px * (lines.len() as f32 - 1.0) + ascent + descent;
    let top = match style.valign {
        VAlign::Top => y + pad,
        VAlign::Middle => y + (h - block_h) / 2.0,
        VAlign::Bottom => y + h - pad - block_h,
    };
    let widths: Vec<f32> = lines.iter().map(|l| layout.measure(l, size)).collect();
    let line_x = |lw: f32| match style.align {
        Align::Left => x + pad,
        Align::Centre => x + (w - lw) / 2.0,
        Align::Right => x + w - pad - lw,
    };
    let mut pm = to_pixmap(canvas);
    if let Some(bg) = &style.background {
        let maxw = widths.iter().cloned().fold(0.0, f32::max);
        let bx = line_x(maxw) - pad;
        let path = rounded(
            bx,
            top - pad,
            maxw + 2.0 * pad,
            block_h + 2.0 * pad,
            unit(canvas, style.radius.unwrap_or(12.0)),
        );
        if let Some(path) = path {
            pm.fill_path(&path, &paint(colour(bg, brand)?), FillRule::Winding, Transform::identity(), None);
        }
    }
    let fg = match style.colour.as_deref() {
        Some("auto") => {
            let under = match &style.background {
                Some(bg) => colour(bg, brand)?,
                None => mean(canvas, x, y, w, h),
            };
            paint(readable_on(under, brand))
        }
        c => paint(colour(c.unwrap_or("#111111"), brand)?),
    };
    let stroke = match &style.stroke {
        Some(s) => Some((paint(colour(s, brand)?), unit(canvas, style.stroke_width.unwrap_or(4.0)))),
        None => None,
    };
    for (i, line) in lines.iter().enumerate() {
        let baseline = top + ascent + i as f32 * line_px;
        let lx = line_x(widths[i]);
        if style.shadow {
            let off = (size * 0.05).max(1.0);
            layout.draw_line(
                &mut pm.as_mut(),
                line,
                size,
                lx + off,
                baseline + off,
                &paint([0, 0, 0, 110]),
                None,
            );
        }
        layout.draw_line(
            &mut pm.as_mut(),
            line,
            size,
            lx,
            baseline,
            &fg,
            stroke.as_ref().map(|(p, w)| (p, *w)),
        );
    }
    *canvas = from_pixmap(&pm);
    Ok(())
}

/// The average colour of part of the canvas.
fn mean(canvas: &RgbaImage, x: f32, y: f32, w: f32, h: f32) -> [u8; 4] {
    let (x0, y0) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let (x1, y1) = (((x + w) as u32).min(canvas.width()), ((y + h) as u32).min(canvas.height()));
    let (mut s, mut n) = ([0u64; 3], 0u64);
    for yy in (y0..y1).step_by(2) {
        for xx in (x0..x1).step_by(2) {
            let p = canvas.get_pixel(xx, yy);
            for i in 0..3 {
                s[i] += p[i] as u64;
            }
            n += 1;
        }
    }
    if n == 0 {
        return [255, 255, 255, 255];
    }
    [(s[0] / n) as u8, (s[1] / n) as u8, (s[2] / n) as u8, 255]
}

/// The text colour for a background: the brand's own text or background colour when it reads at
/// 4.5:1, otherwise whichever of white and near black reads best.
pub fn readable_on(under: [u8; 4], brand: Option<&BrandKit>) -> [u8; 4] {
    let u = [under[0], under[1], under[2]];
    let own: Vec<[u8; 4]> = ["brand.text", "brand.background"]
        .iter()
        .filter(|t| brand.and_then(|b| b.colour(&t["brand.".len()..])).is_some())
        .filter_map(|t| colour(t, brand).ok())
        .collect();
    let best = |list: &[[u8; 4]]| {
        list.iter().copied().max_by(|a, b| {
            contrast::ratio(u, [a[0], a[1], a[2]]).total_cmp(&contrast::ratio(u, [b[0], b[1], b[2]]))
        })
    };
    match best(&own) {
        Some(c) if contrast::ratio(u, [c[0], c[1], c[2]]) >= 4.5 => c,
        _ => best(&[[255, 255, 255, 255], [17, 17, 17, 255]]).unwrap_or([17, 17, 17, 255]),
    }
}

/// Render a single text card (captions, titles) on a transparent canvas of `w`×`h`.
pub fn text_card(w: u32, h: u32, text: &str, rect: &Rect, style: &TextStyle, env: &Env) -> Result<RgbaImage> {
    let mut canvas = RgbaImage::new(w, h);
    draw_text(&mut canvas, text, rect, style, env)?;
    Ok(canvas)
}
