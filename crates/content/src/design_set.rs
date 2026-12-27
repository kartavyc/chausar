//! One brief becomes a linked set of editable projects. The PNG jobs commit with the
//! projects, so closing the studio never leaves a half-created set.
use std::collections::BTreeMap;

use crate::assets::{self, AssetKind, AssetState};
use crate::brand;
use crate::image::{encode::ImageFormat, templates};
use crate::projects::{self, ProjectKind, ProjectSave};
use crate::renders::{self, Render};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DesignSet {
    template: String,
    slots: BTreeMap<String, String>,
    brand_id: Option<String>,
    /// Up to four different image presets. The first design groups the other sizes.
    presets: Vec<String>,
}

fn save(ctx: &Ctx, input: DesignSet) -> Result<Vec<Render>> {
    let ws = ctx.workspace()?;
    if !(1..=4).contains(&input.presets.len())
        || input.presets.iter().enumerate().any(|(i, p)| input.presets[..i].contains(p))
    {
        return Err(Error::invalid("Choose one to four different picture sizes."));
    }
    let title = input
        .slots
        .get("headline")
        .or_else(|| input.slots.get("quote"))
        .map(String::as_str)
        .unwrap_or_default();
    if input.slots.values().any(|v| v.len() > 4096) || input.slots.len() > 12 {
        return Err(Error::invalid("Use shorter text for this design."));
    }
    ctx.write(|tx| {
        let brand_id = brand::resolve(tx, ws, input.brand_id.as_deref())?.map(|b| b.id);
        let mut parent = None;
        let mut made = Vec::new();
        for preset in &input.presets {
            let size = crate::presets::find(preset)
                .filter(|s| s.media != "video")
                .ok_or_else(|| Error::invalid("Choose one to four different picture sizes."))?;
            let doc = templates::instantiate(&input.template, preset, &input.slots)?;
            if let Some(id) = doc.slots.get("photo") {
                let asset = assets::get(tx, ws, id)?;
                if asset.kind != AssetKind::Image || asset.state != AssetState::Active {
                    return Err(Error::invalid("Choose a photo in your library."));
                }
            }
            let p = projects::save(
                tx,
                ws,
                ProjectSave {
                    id: None,
                    kind: Some(ProjectKind::Design),
                    title: Some(format!(
                        "{} · {} × {}",
                        title.trim().chars().take(80).collect::<String>(),
                        size.width,
                        size.height
                    )),
                    body: serde_json::to_value(&doc)?,
                    version: None,
                    brand_id: brand_id.clone(),
                    parent_id: parent.clone(),
                    note: None,
                },
            )?;
            parent.get_or_insert(p.id.clone());
            made.push(renders::queue_picture(tx, ws, &p, ImageFormat::Png, Some(preset))?);
        }
        Ok(made)
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::write("content.design_set","Save designs and export PNGs").describe(
        "Save related editable designs from one template and brand, and start a local PNG export for each size. Follow each file with content.render_get. No posts are published."
    ), |c:Ctx,input:DesignSet| async move {save(&c,input)});
}
