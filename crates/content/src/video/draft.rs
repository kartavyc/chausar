//! A private, short-lived window on the saved timeline. A browser can always play JPEGs with
//! PCM sound, including machines whose FFmpeg has no browser-compatible movie encoder.
use super::{graph, render_job as render, timeline::TrackKind, video_project};
use crate::{brand, media, tools};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VideoPreview {
    project_id: String,
    version: i64,
    at_ms: i64,
    /// Replace saved captions for this preview only. Empty cues remove them.
    captions: Option<super::Captions>,
}

#[derive(Serialize, JsonSchema)]
struct DraftSegment {
    start_ms: i64,
    end_ms: i64,
    total_ms: i64,
    fps: u32,
    frames: Vec<String>,
    wav: String,
}

fn too_large() -> Error {
    Error::invalid("This edit is too large for quick playback. Check individual frames or export the video.")
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.video_preview", "Play a draft video with sound").ui_only(),
        |c: Ctx, i: VideoPreview| async move { segment(&c, i).await },
    );
}

async fn segment(ctx: &Ctx, i: VideoPreview) -> Result<DraftSegment> {
    let ws = ctx.workspace()?;
    let current = || {
        ctx.read(|db| {
            let p = video_project(db, ws, &i.project_id)?;
            if p.version != i.version {
                return Err(Error::conflict("The project changed. Review the latest version first."));
            }
            let kit = brand::resolve(db, ws, p.brand_id.as_deref())?;
            Ok((p, kit))
        })
    };
    let (p, kit) = current()?;
    let stamp = |b: &Option<brand::Brand>| b.as_ref().map(|b| (b.id.clone(), b.version));
    let expected = stamp(&kit);
    let mut t = render::timeline_for(ctx, &p, None, None).await?;
    if let Some(captions) = i.captions {
        super::proposed::replace_captions(ctx, &mut t, captions)?;
    }
    check_size(&t)?;
    let ff = tools::need_ffmpeg(&ctx.k)?;
    let (media, _, synthetic, staged) = render::gather(ctx, &t, &ff.probe).await?;
    let lengths = media.iter().filter_map(|(id, m)| m.duration_ms.map(|d| (id.clone(), d))).collect();
    let total = t.duration(&lengths);
    if total <= 0 {
        return Err(Error::invalid("This video is empty. Add a clip first."));
    }
    if total > 7_200_000 {
        return Err(too_large());
    }
    let at = i.at_ms.clamp(0, total - 1);
    let (start, end) =
        graph::chunks(&t, total, 6000).into_iter().find(|&(a, b)| a <= at && at < b).ok_or_else(too_large)?;
    if end - start > 12_000 {
        return Err(too_large());
    }
    t.fps = t.fps.min(12);
    if let Some(caps) = &mut t.captions {
        caps.cues.retain(|c| c.start_ms < end && c.end_ms > start);
    }
    let mut cards = t.captions.as_ref().map_or(0, |c| c.cues.len());
    for tr in &mut t.tracks {
        if tr.kind == TrackKind::Text {
            tr.clips.retain(|c| c.start_ms < end && c.start_ms + c.length(None) > start);
            cards += tr.clips.len();
        }
    }
    if cards > 48 {
        return Err(too_large());
    }
    // The temporary directory owns the cards, scratch frames and sound on every exit,
    // including cancellation. Nothing enters Files, the library, or export history.
    let dir = tempfile::Builder::new().prefix("chausar-draft-").tempdir()?;
    let label = if t.labelled_in_place {
        t.disclosure.clone()
    } else {
        render::disclosure_text(&t, synthetic, staged)
    };
    let cards = render::cards(ctx, &t, kit.map(|b| b.kit), label, dir.path()).await?;
    let picture = graph::picture_args(
        &t,
        &media,
        &cards,
        total,
        start,
        end,
        graph::Picture::Draft,
        &dir.path().join("%04d.jpg").to_string_lossy(),
    );
    let track = dir.path().join("mix.wav");
    let sound = graph::soundtrack(&t, &media, end, &track.to_string_lossy(), Some(start));
    for args in [picture, sound] {
        media::run_for(&ff.path, &args, &ctx.cancel, Duration::from_secs(20)).await?;
    }
    let mut frames = Vec::new();
    let mut size = 0;
    for n in 1..=144 {
        let file = dir.path().join(format!("{n:04}.jpg"));
        if !file.exists() {
            break;
        }
        let bytes = std::fs::read(file)?;
        size += bytes.len();
        if size > 10 * 1024 * 1024 {
            return Err(too_large());
        }
        frames.push(STANDARD.encode(bytes));
    }
    if frames.is_empty() {
        return Err(Error::invalid("The video program could not finish this."));
    }
    let wav = STANDARD.encode(std::fs::read(&track)?);
    if stamp(&current()?.1) != expected {
        return Err(Error::conflict("The project changed. Review the latest version first."));
    }
    Ok(DraftSegment { start_ms: start, end_ms: end, total_ms: total, fps: t.fps, frames, wav })
}

pub(super) fn check_size(t: &super::Timeline) -> Result<()> {
    // Bound the graph before seeking or allocating full-resolution title cards.
    let clips = t.tracks.iter().flat_map(|tr| &tr.clips);
    if clips.clone().count() > 256
        || t.width.max(t.height) > 4096
        || clips.clone().any(|c| {
            c.start_ms > 7_200_000
                || c.in_ms > 86_400_000
                || c.out_ms.is_some_and(|ms| ms > 86_400_000)
                || c.duration_ms.is_some_and(|ms| ms > 7_200_000)
                || c.transition.is_some_and(|v| !(0..=6000).contains(&v.ms))
        })
    {
        return Err(too_large());
    }
    Ok(())
}
