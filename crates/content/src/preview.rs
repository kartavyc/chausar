//! A preview never creates an asset, a job or a project version. Use the export renderer,
//! at a bounded size, so that brand colours, text shaping and image crops match the file.
use crate::design::render_doc;
use crate::image::{Doc, Step, encode, render, templates};
use crate::video::FrameImage;
use base64::Engine as _;
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DesignPreview {
    /// A design body with layers, or a template, preset and slots before the first save.
    body: serde_json::Value,
    brand_id: Option<String>,
    /// Longest edge, in pixels. The default is 800, small layout thumbnails use less.
    max_edge: Option<u32>,
}

fn layout(input: &DesignPreview) -> Result<Doc> {
    let mut doc = Doc::parse(&input.body)?;
    if let Some(template) = &doc.template
        && input.body.get("steps").is_none()
    {
        doc = templates::instantiate(
            template,
            doc.preset.as_deref().unwrap_or("instagram_portrait"),
            &doc.slots,
        )?;
    }
    let unsupported =
        || Error::invalid("Use a design with up to 64 text, picture, shape or gradient layers.");
    if doc.source.is_some() || doc.steps.len() > 64 || input.body.to_string().len() > 65536 {
        return Err(unsupported());
    }
    for step in &doc.steps {
        let rect = match step {
            Step::Image { rect, .. }
            | Step::Text { rect, .. }
            | Step::Shape { rect, .. }
            | Step::Gradient { rect, .. } => rect,
            // The built-in thumbnail layout adjusts its source photo.
            Step::Adjust(_) => continue,
            _ => return Err(unsupported()),
        };
        if rect.x.abs() > 2.0
            || rect.y.abs() > 2.0
            || rect.w <= 0.0
            || rect.h <= 0.0
            || rect.w > 3.0
            || rect.h > 3.0
        {
            return Err(unsupported());
        }
    }
    let (w, h) = render::canvas_size(&doc, None);
    let edge = input.max_edge.unwrap_or(800).clamp(96, 800);
    let divisor = w.max(h).max(edge);
    doc.width = Some((u64::from(w) * u64::from(edge) / u64::from(divisor)).max(1) as u32);
    doc.height = Some((u64::from(h) * u64::from(edge) / u64::from(divisor)).max(1) as u32);
    Ok(doc)
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PicturePreview {
    id: String,
    version: i64,
    /// Replace the last markup layer for this preview only. Empty shows the layer underneath.
    marks: Vec<crate::image::markup::PictureMark>,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.picture_preview", "Preview picture marks without saving").ui_only(),
        |c: Ctx, i: PicturePreview| async move {
            let ws = c.workspace()?;
            let p = c.read(|db| crate::projects::get(db, ws, &i.id))?;
            if p.kind != crate::projects::ProjectKind::Image || p.version != i.version {
                return Err(Error::conflict("The picture changed. Reopen it before adding marks."));
            }
            let mut doc = Doc::parse(&p.body)?;
            if matches!(doc.steps.last(), Some(Step::Markup { .. })) {
                doc.steps.pop();
            }
            if !i.marks.is_empty() {
                doc.steps.push(Step::Markup { marks: i.marks });
                doc = Doc::parse(&serde_json::to_value(doc)?)?;
            }
            let image = render_doc(&c, doc, p.brand_id).await?;
            tokio::task::spawn_blocking(move || -> Result<FrameImage> {
                let image = if image.width().max(image.height()) > 1200 {
                    image::DynamicImage::ImageRgba8(image).thumbnail(1200, 1200).into_rgba8()
                } else {
                    image
                };
                let (width, height) = image.dimensions();
                let png = encode::png(&image)?;
                Ok(FrameImage {
                    proposed: false,
                    width,
                    height,
                    png_base64: base64::engine::general_purpose::STANDARD.encode(png),
                })
            })
            .await?
        },
    );

    s.ops.add(
        Op::read("content.design_preview", "Preview a design without saving it").describe(
            "Render a small PNG of a proposed design using its brand and layers. Nothing is saved or sent.",
        ),
        |c: Ctx, input: DesignPreview| async move {
            let doc = layout(&input)?;
            let image = render_doc(&c, doc, input.brand_id).await?;
            let (width, height) = image.dimensions();
            let png = tokio::task::spawn_blocking(move || encode::png(&image)).await??;
            Ok(FrameImage {
                proposed: false,
                width,
                height,
                png_base64: base64::engine::general_purpose::STANDARD.encode(png),
            })
        },
    );
}
