//! Review marks are part of the editable photo. Only the marks, never their
//! private notes, are painted into a flattened export.
use super::{
    render::{Env, paint},
    text::Layout,
};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tiny_skia::{FillRule, LineCap, LineJoin, Path, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PictureTool {
    Arrow,
    Box,
    Highlight,
    Cover,
    Pin,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PictureMark {
    pub kind: PictureTool,
    /// Fractions from the left and top edges. A pin is placed here.
    pub from: (f32, f32),
    /// Opposite corner or arrow tip. A pin ignores this point.
    pub to: (f32, f32),
    /// A note for project reviewers. Never printed on the image.
    #[serde(default)]
    pub note: String,
}
const INK: [u8; 4] = [207, 49, 37, 255];
const PAPER: [u8; 4] = [255, 255, 255, 255];

pub fn validate(marks: &[PictureMark]) -> Result<()> {
    if marks.is_empty() || marks.len() > 32 {
        return Err(Error::invalid("Use between 1 and 32 marks on a picture."));
    }
    for m in marks {
        let ((x, y), (u, v)) = (m.from, m.to);
        if ![x, y, u, v].iter().all(|n| (0.0..=1.).contains(n))
            || match m.kind {
                PictureTool::Pin => false,
                PictureTool::Arrow => (x - u).hypot(y - v) < 0.002,
                _ => (x - u).abs() < 0.002 || (y - v).abs() < 0.002,
            }
        {
            return Err(Error::invalid("Keep each mark inside the picture and give it some size."));
        }
        if m.note.chars().count() > 240 {
            return Err(Error::invalid("Keep each picture note to 240 characters or less."));
        }
    }
    Ok(())
}

fn outline(pm: &mut Pixmap, path: &Path, s: f32) {
    for (width, colour) in [(11., PAPER), (6., INK)] {
        let pen = Stroke {
            width: width * s,
            line_join: LineJoin::Round,
            line_cap: LineCap::Round,
            ..Default::default()
        };
        pm.stroke_path(path, &paint(colour), &pen, Transform::identity(), None);
    }
}

pub fn draw(pm: &mut Pixmap, marks: &[PictureMark], env: &Env) -> Result<()> {
    validate(marks)?;
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let s = w.min(h) / 1000.;
    let mut number = 0;
    for mark in marks {
        let ((x, y), (u, v)) = (mark.from, mark.to);
        let (x, y, u, v) = (x * w, y * h, u * w, v * h);
        let (l, t, r, b) = (x.min(u), y.min(v), x.max(u), y.max(v));
        let identity = Transform::identity();
        match mark.kind {
            PictureTool::Pin => {
                number += 1;
                let x = x.clamp(30. * s, w - 30. * s);
                let y = y.clamp(30. * s, h - 30. * s);
                for (radius, c) in [(30., PAPER), (26., INK)] {
                    if let Some(circle) = PathBuilder::from_circle(x, y, radius * s) {
                        pm.fill_path(&circle, &paint(c), FillRule::Winding, identity, None);
                    }
                }
                let mut layout = Layout::new(&env.fonts, None, 700)?;
                let text = number.to_string();
                let size = 29. * s;
                let width = layout.measure(&text, size);
                layout.draw_line(
                    &mut pm.as_mut(),
                    &text,
                    size,
                    x - width / 2.,
                    y + size * 0.35,
                    &paint(PAPER),
                    None,
                );
            }
            PictureTool::Arrow => {
                let mut path = PathBuilder::new();
                path.move_to(x, y);
                path.line_to(u, v);
                let theta = (v - y).atan2(u - x);
                let head = (32. * s).min((x - u).hypot(y - v) * 0.45);
                for a in [theta - 0.54, theta + 0.54] {
                    path.move_to(u, v);
                    path.line_to(u - head * a.cos(), v - head * a.sin());
                }
                if let Some(p) = path.finish() {
                    outline(pm, &p, s)
                }
            }
            PictureTool::Box | PictureTool::Highlight => {
                let rect =
                    Rect::from_ltrb(l, t, r, b).ok_or_else(|| Error::invalid("That shape has no size."))?;
                if mark.kind == PictureTool::Box {
                    outline(pm, &PathBuilder::from_rect(rect), s);
                } else {
                    pm.fill_rect(rect, &paint([255, 208, 0, 126]), identity, None);
                }
            }
            PictureTool::Cover => {
                // Outward rounding and no antialiasing: every touched pixel
                // must be replaced, even at fractional edges and on a PNG.
                let rect = Rect::from_ltrb(l.floor(), t.floor(), r.ceil(), b.ceil())
                    .ok_or_else(|| Error::invalid("That shape has no size."))?;
                let mut ink = paint([20, 22, 26, 255]);
                ink.anti_alias = false;
                pm.fill_rect(rect, &ink, identity, None);
            }
        }
    }
    Ok(())
}
