//! Video: timelines, captions, frames and renders through a separate FFmpeg process.

pub mod captions;
mod draft;
pub mod graph;
mod output;
mod proposed;
pub mod render_job;
mod retime;
pub mod timeline;

use crate::assets::{self, AssetKind, NewAsset};
use crate::projects::{self, Project, ProjectKind, ProjectSave};
use crate::rights::{Origin, Provenance, Rights};
use base64::Engine as _;
use captions::{CaptionStyle, Captions};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use timeline::{Clip, Edit, Frame, Lengths, Motion, Timeline, Track, TrackKind};

async fn lengths(ctx: &Ctx, t: &Timeline) -> Result<Lengths> {
    let ws = ctx.workspace()?.to_string();
    let ids: std::collections::BTreeSet<String> =
        t.tracks.iter().flat_map(|tr| tr.clips.iter()).filter_map(|c| c.asset_id.clone()).collect();
    ctx.read(|c| {
        Ok(ids
            .iter()
            .filter_map(|id| {
                assets::get(c, &ws, id).ok().and_then(|a| a.duration_ms.map(|d| (id.clone(), d)))
            })
            .collect())
    })
}

fn video_project(c: &rusqlite_conn::Conn, ws: &str, id: &str) -> Result<Project> {
    let p = projects::get(c, ws, id)?;
    if p.kind != ProjectKind::Video {
        return Err(Error::invalid("That project is not a video."));
    }
    Ok(p)
}
mod rusqlite_conn {
    pub type Conn = chausar_kernel::rusqlite::Connection;
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct VideoCreate {
    pub title: String,
    /// Frame size from a preset, such as `instagram_story`. Default 1080×1920.
    pub preset: Option<String>,
    /// Pictures and clips, in order. Pictures get a slow camera move.
    #[serde(default)]
    pub asset_ids: Vec<String>,
    /// Seconds each picture shows. Default 3.
    pub seconds_per_picture: Option<f32>,
    /// Crossfade between items, in milliseconds. 0 for hard cuts.
    pub crossfade_ms: Option<i64>,
    /// Background music from the library; it gets quieter under narration.
    pub music_asset_id: Option<String>,
    pub voiceover_asset_id: Option<String>,
    /// Aspect-ratio versions to offer, such as `1:1` and `16:9`.
    #[serde(default)]
    pub variants: Vec<String>,
    pub brand_id: Option<String>,
    pub parent_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct TimelineEdit {
    pub project_id: String,
    /// The version you edited; leave out to apply to the latest.
    pub version: Option<i64>,
    pub edits: Vec<Edit>,
    /// Opt in to moving captions with clips on this track. Requires version and a preview before saving.
    pub caption_track: Option<String>,
    /// The result reviewed through content.timeline_preview.
    pub expected_review: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct CaptionsImport {
    pub expected_version: Option<i64>,
    pub project_id: String,
    /// An SRT or VTT file in the library.
    pub asset_id: Option<String>,
    /// Or the SRT or VTT text itself.
    pub text: Option<String>,
    pub language: Option<String>,
    pub burn_in: Option<bool>,
    pub style: Option<CaptionStyle>,
    /// Split cues longer than this many characters. Default 42.
    pub max_chars: Option<usize>,
}
#[derive(Debug, Clone, Copy, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionFormat {
    Srt,
    Vtt,
}
#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct CaptionsExport {
    pub expected_version: Option<i64>,
    pub project_id: String,
    pub format: CaptionFormat,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CaptionsFile {
    pub text: String,
    pub asset: assets::Asset,
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct FrameAt {
    /// Replace saved captions for this preview only. Empty cues remove them.
    pub captions: Option<Captions>,
    /// Preview a proposed picture, logo or title. Requires the current saved
    /// version and editor access. Nothing is saved or added to the library.
    #[serde(default)]
    pub edits: Vec<Edit>,
    pub project_id: String,
    pub at_ms: i64,
    pub preset: Option<String>,
    pub variant: Option<String>,
    pub version: Option<i64>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FrameImage {
    /// True only if the requested unsaved edit was actually rendered.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proposed: bool,
    pub png_base64: String,
    pub width: u32,
    pub height: u32,
}

/// The variant for a shape name, at the size its usual preset uses.
pub fn variant_for(name: &str) -> Option<timeline::Variant> {
    let (w, h) = match name {
        "9:16" => (1080, 1920),
        "4:5" => (1080, 1350),
        "1:1" => (1080, 1080),
        "16:9" => (1920, 1080),
        _ => return None,
    };
    Some(timeline::Variant { name: name.into(), width: w, height: h, fit: crate::image::FitMode::Smart })
}

pub fn simple_timeline(ctx: &Ctx, i: &VideoCreate) -> Result<Timeline> {
    let ws = ctx.workspace()?.to_string();
    let (w, h) = match i.preset.as_deref() {
        Some(p) => crate::presets::find(p)
            .map(|p| (p.width, p.height))
            .ok_or_else(|| Error::invalid(format!("There is no preset called \"{p}\".")))?,
        None => (1080, 1920),
    };
    let still = (i.seconds_per_picture.unwrap_or(3.0).clamp(0.5, 60.0) * 1000.0) as i64;
    let fade = i.crossfade_ms.unwrap_or(400).max(0);
    let mut clips = Vec::new();
    let mut at = 0;
    for (n, id) in i.asset_ids.iter().enumerate() {
        let a = ctx.read(|c| assets::get(c, &ws, id))?;
        let len = match a.kind {
            AssetKind::Image => still,
            AssetKind::Video => a.duration_ms.ok_or_else(|| {
                Error::invalid(format!(
                    "Chausar does not know how long {} is yet. Try again in a moment.",
                    a.name
                ))
            })?,
            _ => return Err(Error::invalid(format!("{} is not a picture or a clip.", a.name))),
        };
        let start = if n > 0 && fade > 0 { at - fade } else { at };
        // Alternate gentle push-ins and pull-backs so a run of photos feels alive.
        // A design made in Chausar carries words to its edges: shown whole over a blurred copy of
        // itself and held still, never cropped to fill the frame.
        let design = a.kind == AssetKind::Image
            && (a.provenance.render_id.is_some() || a.provenance.project_id.is_some());
        let motion = (a.kind == AssetKind::Image && !design).then(|| {
            let (z0, z1) = if n % 2 == 0 { (1.0, 1.12) } else { (1.12, 1.0) };
            Motion { from: Frame { x: 0.5, y: 0.5, zoom: z0 }, to: Frame { x: 0.5, y: 0.5, zoom: z1 } }
        });
        clips.push(Clip {
            id: format!("c{}", n + 1),
            asset_id: Some(id.clone()),
            start_ms: start,
            duration_ms: (a.kind == AssetKind::Image).then_some(still),
            fit: design.then_some(crate::image::FitMode::ContainBlur),
            motion,
            transition: (n > 0 && fade > 0)
                .then_some(timeline::Transition { kind: timeline::TransitionKind::Crossfade, ms: fade }),
            ..Default::default()
        });
        at = start + len;
    }
    let mut tracks = vec![Track { id: "main".into(), kind: TrackKind::Video, clips, ..Default::default() }];
    if let Some(v) = &i.voiceover_asset_id {
        tracks.push(Track {
            id: "voice".into(),
            kind: TrackKind::Voiceover,
            clips: vec![Clip {
                id: "vo1".into(),
                asset_id: Some(v.clone()),
                start_ms: 300,
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    if let Some(m) = &i.music_asset_id {
        tracks.push(Track {
            id: "music".into(),
            kind: TrackKind::Music,
            duck: true,
            volume: Some(0.6),
            clips: vec![Clip {
                id: "m1".into(),
                asset_id: Some(m.clone()),
                start_ms: 0,
                out_ms: Some(at.max(1000)),
                fade_in_ms: 500,
                fade_out_ms: 1500,
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    let variants = i
        .variants
        .iter()
        .map(|v| {
            variant_for(v).ok_or_else(|| Error::invalid(format!("Use 9:16, 4:5, 1:1 or 16:9, not {v}.")))
        })
        .collect::<Result<_>>()?;
    let t = Timeline { width: w, height: h, tracks, variants, ..Default::default() };
    t.check()?;
    Ok(t)
}

pub fn register(s: &mut Setup) {
    draft::register(s);
    s.job(render_job::KIND, render_job::RenderVideo);
    let o = &mut s.ops;
    o.add(
        Op::write("content.video_create", "Start a video").describe(
            "Make a video project from pictures and clips in order, with optional music (ducked under narration), narration and aspect-ratio versions. Edit it further with content.timeline_edit, then content.render as mp4.",
        ),
        |c: Ctx, i: VideoCreate| async move {
            let ws = c.workspace()?.to_string();
            let t = simple_timeline(&c, &i)?;
            c.write(|tx| projects::save(tx, &ws, ProjectSave { id: None, kind: Some(ProjectKind::Video), title: Some(i.title.clone()), body: serde_json::to_value(&t)?, version: None, brand_id: i.brand_id.clone(), parent_id: i.parent_id.clone(), note: None }))
        },
    );
    o.add(
        Op::read("content.timeline_preview", "Review a timeline edit")
            .describe("Review timing changes and caption removals on the current saved video. Pass the review back as expected_review to save this exact change."),
        |c: Ctx, i: TimelineEdit| async move {
            let ws = c.workspace()?;
            let p = c.read(|db| video_project(db, ws, &i.project_id))?;
            if i.version != Some(p.version) {
                return Err(Error::conflict("The project changed. Review the latest version first."));
            }
            let mut t = Timeline::parse(&p.body)?;
            let l = lengths(&c, &t).await?;
            let preview = retime::apply(&mut t, &i, &l, p.version)?;
            c.read(|db| video_project(db, ws, &p.id)?.expect_version(Some(p.version)))?;
            Ok(preview)
        },
    );
    o.add(
        Op::write("content.timeline_edit", "Edit a video's timeline").describe(
            "Apply edits to a video: split, trim, move (optionally to another track), speed, volume, delete (with ripple), add a clip, set a transition (crossfade, fade_black, slide_left, slide_up) or snap to the nearest edge. Saved as a new version.",
        ),
        |c: Ctx, i: TimelineEdit| async move {
            let ws = c.workspace()?.to_string();
            let p = c.read(|db| video_project(db, &ws, &i.project_id))?;
            p.expect_version(i.version)?;
            if i.caption_track.is_some() && i.expected_review.is_none() {
                return Err(Error::invalid("Review the caption changes before saving this edit."));
            }
            let mut t = Timeline::parse(&p.body)?;
            let l = lengths(&c, &t).await?;
            retime::apply(&mut t, &i, &l, p.version)?;
            let note = format!("{} edit{}", i.edits.len(), if i.edits.len() == 1 { "" } else { "s" });
            c.write(|tx| projects::save(tx, &ws, ProjectSave { id: Some(p.id.clone()), kind: None, title: None, body: serde_json::to_value(&t)?, version: Some(p.version), brand_id: None, parent_id: None, note: Some(note) }))
        },
    );
    o.add(
        Op::write("content.captions_import", "Add captions to a video").describe("Read SRT or WebVTT (a library file or the text), split long lines, and set the caption style and whether they are burned into the picture."),
        |c: Ctx, i: CaptionsImport| async move {
            let ws = c.workspace()?.to_string();
            let p = c.read(|db| video_project(db, &ws, &i.project_id))?;
            p.expect_version(i.expected_version)?;
            let text = match (&i.text, &i.asset_id) {
                (Some(t), _) => t.clone(),
                (None, Some(a)) => String::from_utf8(assets::bytes(&c, a)?.1).map_err(|_| Error::invalid("That caption file is not text."))?,
                _ => return Err(Error::invalid("Give the caption file or its text.")),
            };
            let cues = captions::rebalance(&captions::parse(&text)?, i.max_chars.unwrap_or(42).max(8));
            let mut t = Timeline::parse(&p.body)?;
            let old = t.captions.take().unwrap_or_default();
            t.captions = Some(Captions { language: i.language.clone().or(old.language), cues, style: i.style.clone().unwrap_or(old.style), burn_in: i.burn_in.unwrap_or(old.burn_in) });
            c.write(|tx| projects::save(tx, &ws, ProjectSave { id: Some(p.id.clone()), kind: None, title: None, body: serde_json::to_value(&t)?, version: Some(p.version), brand_id: None, parent_id: None, note: Some("Captions added".into()) }))
        },
    );
    o.add(
        Op::write("content.captions_export", "Export a video's captions")
            .describe("Write the captions as SRT or WebVTT to the library."),
        |c: Ctx, i: CaptionsExport| async move {
            let ws = c.workspace()?.to_string();
            let p = c.read(|db| video_project(db, &ws, &i.project_id))?;
            p.expect_version(i.expected_version)?;
            let t = Timeline::parse(&p.body)?;
            let cues = t
                .captions
                .map(|c| c.cues)
                .filter(|c| !c.is_empty())
                .ok_or_else(|| Error::invalid("This video has no captions yet."))?;
            let (text, ext, mime) = match i.format {
                CaptionFormat::Srt => (captions::to_srt(&cues), "srt", "application/x-subrip"),
                CaptionFormat::Vtt => (captions::to_vtt(&cues), "vtt", "text/vtt"),
            };
            let asset = c.write(|tx| {
                video_project(tx, &ws, &p.id)?.expect_version(Some(p.version))?;
                let hash = crate::store::put(&c.k, text.as_bytes())?;
                let (asset, _) = assets::record(tx, &ws, &hash, text.len() as i64, NewAsset {
                    name: format!("{}.{ext}", p.title),
                    mime: mime.into(),
                    kind: Some(AssetKind::Document),
                    tags: vec!["captions".into()],
                    rights: Rights { licence: Some("owned".into()), ..Default::default() },
                    provenance: Provenance {
                        origin: Origin::Rendered,
                        project_id: Some(p.id.clone()),
                        ..Default::default()
                    },
                    ..Default::default()
                })?;
                if asset.state != assets::AssetState::Active {
                    return Err(Error::conflict("This file already exists in Content. Check the original asset and restore it if archived."));
                }
                Ok(asset)
            })?;
            Ok(CaptionsFile { text, asset })
        },
    );
    o.add(
        Op::read("content.frame", "See one frame of a video").describe("A PNG of the video at a moment, drawn by the same renderer as the export. Use it to check framing, text and captions."),
        |c: Ctx, i: FrameAt| async move {
            let ws = c.workspace()?.to_string();
            let p = c.read(|db| match i.version {
                Some(v) => projects::at_version(db, &ws, &i.project_id, v),
                None => projects::get(db, &ws, &i.project_id),
            })?;
            let proposed = !i.edits.is_empty() || i.captions.is_some();
            let png = if proposed { proposed::frame(&c,&p,&i).await? } else {
                render_job::frame(&c, &p, i.at_ms, i.preset.as_deref(), i.variant.as_deref()).await?
            };
            let img = crate::media::decode(&png)?;
            Ok(FrameImage { proposed, png_base64: base64::engine::general_purpose::STANDARD.encode(&png), width: img.width(), height: img.height() })
        },
    );
}
