//! Image edits and designs as operations: edit a photo, start from a template, make variations,
//! and render them through the one renderer.

use crate::assets::{self, NewAsset};
use crate::brand::{self, BrandKit};
use crate::image::encode::{self, ImageFormat};
use crate::image::render::{self, Env};
use crate::image::text::Fonts;
use crate::image::{Doc, Step, matte, templates};
use crate::projects::{self, Project, ProjectKind, ProjectSave};
use crate::rights::{Origin, Provenance};
use crate::tools;
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use image::RgbaImage;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Render a document with its brand kit, off the async threads.
pub async fn render_doc(ctx: &Ctx, doc: Doc, brand_id: Option<String>) -> Result<RgbaImage> {
    let ws = ctx.workspace()?.to_string();
    let kit: Option<BrandKit> = ctx.read(|c| brand::resolve(c, &ws, brand_id.as_deref()))?.map(|b| b.kit);
    let fonts = Fonts::system();
    for f in kit.iter().flat_map(|k| k.fonts.iter()) {
        if let Some(id) = &f.asset_id {
            let (_, bytes) = assets::bytes(ctx, id)?;
            fonts.add(id, bytes)?;
        }
    }
    let model = tools::installed(&ctx.k, "model:u2netp")?;
    let c = ctx.clone();
    tokio::task::spawn_blocking(move || {
        let env = Env {
            asset: Box::new(|id| assets::bytes(&c, id).map(|(_, b)| b)),
            brand: kit,
            fonts,
            matte: model.map(|p| {
                Box::new(move |img: &RgbaImage| matte::matte(&p, img))
                    as Box<dyn Fn(&RgbaImage) -> Result<image::GrayImage>>
            }),
        };
        render::render(&doc, &env)
    })
    .await?
}

/// Assets a document draws on, for provenance.
pub fn sources(doc: &Doc) -> Vec<String> {
    let mut out: Vec<String> = doc.source.iter().cloned().collect();
    for s in &doc.steps {
        if let Step::Image { asset_id: Some(id), .. } = s {
            let id = if id.starts_with("{{") {
                doc.slots.get(id.trim_matches(|c| c == '{' || c == '}')).cloned().unwrap_or_default()
            } else {
                id.clone()
            };
            if id.starts_with("ast_") {
                out.push(id);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Fit a project's document to a preset: designs re-lay out, photo edits reframe at the end.
pub fn for_preset(kind: ProjectKind, mut doc: Doc, preset: Option<&str>) -> Result<Doc> {
    let Some(p) = preset else { return Ok(doc) };
    if crate::presets::find(p).is_none() {
        return Err(Error::invalid(format!("There is no preset called \"{p}\".")));
    }
    match kind {
        ProjectKind::Design => {
            // Fresh layouts have art direction per size. Rebuild their geometry, but never
            // overwrite layers the user has edited, moved or added.
            if let (Some(id), Some(from)) = (&doc.template, &doc.preset)
                && p != from
                && let Ok(original) = templates::instantiate(id, from, &doc.slots)
                && serde_json::to_value(&original.steps)? == serde_json::to_value(&doc.steps)?
            {
                doc.steps = templates::instantiate(id, p, &doc.slots)?.steps;
            }
            doc.preset = Some(p.into());
            doc.width = None;
            doc.height = None;
        }
        _ => doc.steps.push(Step::Format {
            preset: Some(p.into()),
            width: None,
            height: None,
            mode: Default::default(),
            focus: None,
        }),
    }
    Ok(doc)
}

/// Render a project version to an asset in the library.
pub async fn render_to_asset(
    ctx: &Ctx,
    p: &Project,
    format: ImageFormat,
    preset: Option<&str>,
    quality: u8,
    render_id: &str,
) -> Result<assets::Asset> {
    let ws = ctx.workspace()?.to_string();
    let doc = for_preset(p.kind, Doc::parse(&p.body)?, preset)?;
    let srcs = sources(&doc);
    let synthetic = ctx.read(|c| {
        Ok(srcs.iter().filter_map(|id| assets::get(c, &ws, id).ok()).any(|a| a.provenance.needs_disclosure()))
    })?;
    let staged = ctx.read(|c| {
        Ok(srcs.iter().filter_map(|id| assets::get(c, &ws, id).ok()).any(|a| a.provenance.virtually_staged))
    })?;
    let dpi = preset.and_then(crate::presets::find).map_or(72, |p| p.dpi);
    let img = render_doc(ctx, doc, p.brand_id.clone()).await?;
    let (w, h) = (img.width(), img.height());
    let bytes = tokio::task::spawn_blocking(move || encode::encode(&img, format, quality, dpi)).await??;
    let name =
        format!("{}{}.{}", p.title, preset.map(|p| format!(" ({p})")).unwrap_or_default(), format.ext());
    assets::save_made(
        &ctx.k,
        &ws,
        &ctx.actor.to_string(),
        &bytes,
        NewAsset {
            name,
            mime: format.mime().into(),
            tags: vec!["render".into()],
            rights: crate::rights::Rights { licence: Some("owned".into()), ..Default::default() },
            provenance: Provenance {
                origin: Origin::Rendered,
                project_id: Some(p.id.clone()),
                render_id: Some(render_id.into()),
                derived_from: srcs,
                synthetic,
                virtually_staged: staged,
                ..Default::default()
            },
            width: Some(w as i64),
            height: Some(h as i64),
            ..Default::default()
        },
    )
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct ImageEdit {
    /// The photo to edit.
    pub asset_id: String,
    /// Steps to apply in order: crop, resize, format (social sizes with smart framing), rotate, flip,
    /// adjust (brightness, contrast, saturation, exposure, warmth, highlights, shadows, vibrance from
    /// -100 to 100), filter (blur, sharpen, grayscale, sepia, vignette), image (place a picture or brand
    /// logo), text, shape, gradient, markup, remove_background, upscale. Positions are fractions of the canvas.
    pub ops: Vec<Step>,
    /// Keep editing an existing image project instead of starting one.
    pub project_id: Option<String>,
    pub title: Option<String>,
    pub brand_id: Option<String>,
    /// The image version being edited. A newer saved version rejects the edit.
    pub version: Option<i64>,
    /// Also render it to the library in this format.
    pub export: Option<ImageFormat>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Edited {
    pub project: Project,
    /// The rendered result, when `export` was given.
    pub asset: Option<assets::Asset>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct FromTemplate {
    pub template: String,
    /// Export preset that sets the size, such as `instagram_portrait`.
    pub preset: String,
    /// Text for the template's slots, and `photo` as an asset id.
    pub slots: BTreeMap<String, String>,
    pub brand_id: Option<String>,
    pub title: Option<String>,
    /// Campaign or project this belongs to.
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Variations {
    /// The design to vary.
    pub project_id: String,
    /// One entry per variation: slot values that differ from the original (headline, photo, cta...).
    pub variants: Vec<BTreeMap<String, String>>,
    /// Also make each variation in these presets.
    #[serde(default)]
    pub presets: Vec<String>,
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::write("content.image_edit", "Edit a picture").describe(
            "Edit a photo without changing the original: the steps are saved as a project you can change later. Pass export to also render it to the library.",
        ),
        |c: Ctx, i: ImageEdit| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| assets::get(db, &ws, &i.asset_id))?;
            let project = match &i.project_id {
                Some(id) => {
                    let old = c.read(|db| projects::get(db, &ws, id))?;
                    let mut doc = Doc::parse(&old.body)?;
                    doc.source = Some(i.asset_id.clone());
                    doc.steps = i.ops.clone();
                    c.write(|tx| {
                        projects::save(tx, &ws, ProjectSave { id: Some(id.clone()), kind: None, title: i.title.clone(), body: serde_json::to_value(&doc)?, version: Some(i.version.unwrap_or(old.version)), brand_id: i.brand_id.clone(), parent_id: None, note: Some("Edited".into()) })
                    })?
                }
                None => {
                    let doc = Doc { source: Some(i.asset_id.clone()), steps: i.ops.clone(), ..Default::default() };
                    c.write(|tx| {
                        projects::save(tx, &ws, ProjectSave { id: None, kind: Some(ProjectKind::Image), title: i.title.clone(), body: serde_json::to_value(&doc)?, version: None, brand_id: i.brand_id.clone(), parent_id: None, note: None })
                    })?
                }
            };
            let asset = match i.export {
                Some(f) => Some(crate::renders::render_now(&c, &project, f, None).await?.1),
                None => None,
            };
            Ok(Edited { project, asset })
        },
    );
    o.add(
        Op::read("content.templates", "List design templates")
            .describe("Built-in layouts that take a brand kit and slot values, in any preset size."),
        |_c: Ctx, _: chausar_kernel::Empty| async move { Result::Ok(templates::list()) },
    );
    o.add(
        Op::write("content.design_from_template", "Start a design from a template").describe(
            "Make a design project from a template, a preset size and slot values (headline, subline, cta, photo as an asset id, and so on). Colours, fonts and logo come from the brand kit.",
        ),
        |c: Ctx, i: FromTemplate| async move {
            let ws = c.workspace()?.to_string();
            let doc = templates::instantiate(&i.template, &i.preset, &i.slots)?;
            let title = i.title.clone().unwrap_or_else(|| i.slots.get("headline").cloned().unwrap_or_else(|| "Design".into()));
            c.write(|tx| {
                projects::save(tx, &ws, ProjectSave { id: None, kind: Some(ProjectKind::Design), title: Some(title), body: serde_json::to_value(&doc)?, version: None, brand_id: i.brand_id.clone(), parent_id: i.parent_id.clone(), note: Some(format!("From template {}", i.template)) })
            })
        },
    );
    o.add(
        Op::write("content.variations", "Make variations of a design").describe(
            "Copy a design once per variant, changing only the given slots (headline, photo, cta...), optionally in more presets. Each variation is its own project linked to the original.",
        ),
        |c: Ctx, i: Variations| async move {
            let ws = c.workspace()?.to_string();
            let base = c.read(|db| projects::get(db, &ws, &i.project_id))?;
            if base.kind != ProjectKind::Design {
                return Err(Error::invalid("Variations are made from designs."));
            }
            let doc = Doc::parse(&base.body)?;
            let presets: Vec<Option<String>> = if i.presets.is_empty() { vec![None] } else { i.presets.iter().cloned().map(Some).collect() };
            let mut out = Vec::new();
            c.write(|tx| {
                for (n, v) in i.variants.iter().enumerate() {
                    for p in &presets {
                        let mut d = doc.clone();
                        d.slots.extend(v.clone());
                        if let Some(p) = p {
                            d = for_preset(ProjectKind::Design, d, Some(p))?;
                        }
                        let title = format!("{} · variation {}{}", base.title, n + 1, p.as_ref().map(|p| format!(" · {p}")).unwrap_or_default());
                        out.push(projects::save(tx, &ws, ProjectSave { id: None, kind: Some(ProjectKind::Design), title: Some(title), body: serde_json::to_value(&d)?, version: None, brand_id: base.brand_id.clone(), parent_id: Some(base.parent_id.clone().unwrap_or(base.id.clone())), note: Some(format!("Variation of {}", base.id)) })?);
                    }
                }
                Ok(out)
            })
        },
    );
}
