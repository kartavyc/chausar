//! A single post with an ordered set of slides. It uses campaign proofs and jobs so a
//! restart, a changed design and a rejected proof behave like every other export.
pub(crate) mod review;

use crate::assets::{self, AssetKind, AssetState};
use crate::campaign::{Brief, Campaign, Piece, PieceKind, Produced};
use crate::image::{encode::ImageFormat, templates};
use crate::projects::{self, ProjectKind, ProjectSave};
use crate::{brand, renders};
use chausar_kernel::{Ctx, Error, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct CarouselCopy {
    pub caption: String,
    /// Descriptions stay with the slide even if it is moved.
    pub alt: BTreeMap<String, String>,
}

fn invalid() -> Error {
    Error::invalid("Use two to ten different slides, all in the same size.")
}

impl CarouselCopy {
    pub fn validate(&self, pieces: &[Piece]) -> Result<()> {
        if !(2..=10).contains(&pieces.len()) || self.alt.len() != pieces.len() {
            return Err(invalid());
        }
        let [size] = pieces[0].formats.as_slice() else { return Err(invalid()) };
        if !matches!(size.as_str(), "instagram_portrait" | "instagram_square" | "linkedin_landscape") {
            return Err(invalid());
        }
        let mut seen = BTreeSet::new();
        for p in pieces {
            if p.kind != PieceKind::Image
                || p.formats != pieces[0].formats
                || p.projects.len() != 1
                || !seen.insert(p.projects.get(size).ok_or_else(invalid)?)
                || !self.alt.contains_key(&p.id)
            {
                return Err(invalid());
            }
        }
        if self.caption.chars().count() > 2200 || self.alt.values().any(|text| text.chars().count() > 500) {
            return Err(Error::invalid(
                "Use up to 2,200 characters for the caption and 500 for each image description.",
            ));
        }
        Ok(())
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CarouselSlide {
    /// horizon, orbit, bloom, announcement or photo_headline.
    template: String,
    headline: String,
    #[serde(default)]
    subline: String,
    #[serde(default)]
    alt: String,
    photo: Option<String>,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CarouselCreate {
    title: String,
    /// instagram_portrait, instagram_square or linkedin_landscape.
    preset: String,
    brand_id: Option<String>,
    brand_version: Option<i64>,
    #[serde(default)]
    caption: String,
    slides: Vec<CarouselSlide>,
}

fn create(ctx: &Ctx, input: CarouselCreate) -> Result<Produced> {
    let ws = ctx.workspace()?;
    if !(2..=10).contains(&input.slides.len()) {
        return Err(invalid());
    }
    let title = input.title.trim();
    if title.is_empty() || title.chars().count() > 160 {
        return Err(Error::invalid("Give the carousel a title of up to 160 characters."));
    }
    let size = input.preset;
    let channel = if size.starts_with("linkedin") { "linkedin" } else { "instagram" };
    ctx.write(|tx| {
        let brand = brand::resolve(tx, ws, input.brand_id.as_deref())?;
        if input.brand_version.is_some_and(|v| brand.as_ref().map(|b| b.version) != Some(v)) {
            return Err(Error::conflict("The brand kit changed. Review the slides before saving again."));
        }
        let brand_id = brand.map(|b| b.id);
        let mut copy = CarouselCopy { caption: input.caption, alt: BTreeMap::new() };
        let mut brief =
            Brief { goal: title.to_owned(), channels: vec![channel.to_owned()], ..Default::default() };
        let mut designs = Vec::new();
        let mut pieces = Vec::new();
        for (index, slide) in input.slides.into_iter().enumerate() {
            let headline = slide.headline.trim();
            if headline.is_empty() || headline.chars().count() > 120 || slide.subline.chars().count() > 240 {
                return Err(Error::invalid(
                    "Each slide needs a headline of up to 120 characters and a second line of up to 240.",
                ));
            }
            if !matches!(
                slide.template.as_str(),
                "horizon" | "orbit" | "bloom" | "announcement" | "photo_headline"
            ) || (slide.template == "photo_headline") != slide.photo.is_some()
            {
                return Err(Error::invalid("Choose a slide style and add a picture for each photo slide."));
            }
            let mut slots = BTreeMap::from([
                ("headline".to_owned(), headline.to_owned()),
                ("subline".to_owned(), slide.subline),
            ]);
            if let Some(id) = slide.photo {
                let a = assets::get(tx, ws, &id)?;
                if a.kind != AssetKind::Image || a.state != AssetState::Active {
                    return Err(Error::invalid("Choose a photo in your library."));
                }
                if !brief.asset_ids.contains(&id) {
                    brief.asset_ids.push(id.clone());
                }
                slots.insert("photo".into(), id);
            }
            let id = new_id("slide");
            copy.alt.insert(id.clone(), slide.alt);
            let doc = templates::instantiate(&slide.template, &size, &slots)?;
            let child = new_id("prj");
            let name = format!("{:02} · {}", index + 1, headline.chars().take(80).collect::<String>());
            pieces.push(Piece {
                id,
                title: name.clone(),
                template: Some(slide.template),
                slots,
                formats: vec![size.clone()],
                channel: Some(channel.into()),
                projects: BTreeMap::from([(size.clone(), child.clone())]),
                ..Default::default()
            });
            designs.push((child, name, serde_json::to_value(doc)?));
        }
        let body = Campaign { brief, pieces, carousel: Some(copy), ..Default::default() };
        let project = projects::save(
            tx,
            ws,
            ProjectSave {
                id: None,
                kind: Some(ProjectKind::Campaign),
                title: Some(title.to_owned()),
                body: serde_json::to_value(body)?,
                version: None,
                brand_id: brand_id.clone(),
                parent_id: None,
                note: None,
            },
        )?;
        let mut renders = Vec::new();
        for (child, name, body) in designs {
            let slide = projects::create(
                tx,
                ws,
                child,
                ProjectSave {
                    id: None,
                    kind: Some(ProjectKind::Design),
                    title: Some(name),
                    body,
                    version: None,
                    brand_id: brand_id.clone(),
                    parent_id: Some(project.id.clone()),
                    note: None,
                },
            )?;
            renders.push(renders::queue_picture(tx, ws, &slide, ImageFormat::Jpeg, Some(&size))?);
        }
        Ok(Produced { project, renders, assets: vec![], notes: vec![] })
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::write("content.carousel_create","Create an editable carousel").describe(
      "Save two to ten ordered slides, one caption and a description per slide. Local JPEG exports start together. Use content.campaign_calendar to review and content.campaign_pack for the approved files. Nothing is posted."
    ), |c:Ctx, input:CarouselCreate| async move { create(&c,input) });
}
