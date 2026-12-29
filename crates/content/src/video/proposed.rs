//! A still of one unsaved visual change. Use the same edit and render path
//! as the saved project. No arbitrary timeline or source path is accepted.
use super::{
    Captions, Clip, Edit, FrameAt, Project, Timeline, TrackKind, draft, lengths, render_job, timeline,
    video_project,
};
use crate::{
    assets::{self, AssetKind, AssetState},
    brand,
};
use chausar_kernel::{Actor, Code, Ctx, Error, Result, Role};

fn invalid() -> Error {
    Error::invalid("Check the picture, title and timing before previewing this change.")
}

fn bounded(c: &Clip) -> bool {
    c.id.len() <= 160
        && c.text.as_deref().is_none_or(|s| !s.trim().is_empty() && s.chars().count() <= 400)
        && c.rect.is_none_or(|r| {
            r.w > 0. && r.h > 0. && r.x >= 0. && r.y >= 0. && r.x + r.w <= 1.0001 && r.y + r.h <= 1.0001
        })
        && c.motion.is_none_or(|m| {
            [m.from, m.to].iter().all(|f| {
                (0.0..=1.).contains(&f.x) && (0.0..=1.).contains(&f.y) && (1.0..=4.).contains(&f.zoom)
            })
        })
        && c.style.as_ref().is_none_or(|s| {
            s.size.is_none_or(|v| (8.0..=240.).contains(&v))
                && s.padding.is_none_or(|v| (0.0..=200.).contains(&v))
                && s.radius.is_none_or(|v| (0.0..=200.).contains(&v))
                && s.stroke_width.is_none_or(|v| (0.0..=32.).contains(&v))
                && s.line_height.is_none_or(|v| (0.5..=3.).contains(&v))
        })
}

pub(super) async fn frame(ctx: &Ctx, base: &Project, input: &FrameAt) -> Result<Vec<u8>> {
    if !matches!(ctx.actor, Actor::Owner | Actor::Person { role: Role::Member, .. }) {
        return Err(Error::new(Code::Denied, "Only an editor can preview unsaved video changes."));
    }
    if input.variant.is_some() || input.preset.is_some() || input.version != Some(base.version) {
        return Err(invalid());
    }
    if let Some(captions) = &input.captions {
        if !input.edits.is_empty() {
            return Err(invalid());
        }
        let mut t = Timeline::parse(&base.body)?;
        replace_captions(ctx, &mut t, captions.clone())?;
        draft::check_size(&t)?;
        let stamp = || {
            let ws = ctx.workspace()?;
            ctx.read(|db| {
                video_project(db, ws, &base.id)?.expect_version(Some(base.version))?;
                Ok(brand::resolve(db, ws, base.brand_id.as_deref())?.map(|b| (b.id, b.version)))
            })
        };
        let before = stamp()?;
        let mut proposed = base.clone();
        proposed.body = serde_json::to_value(&t)?;
        let png = render_job::frame(ctx, &proposed, input.at_ms, None, None).await?;
        if stamp()? != before {
            return Err(Error::conflict("The project changed. Review the latest version first."));
        }
        return Ok(png);
    }
    let (track, kind, clip) = match input.edits.as_slice() {
        [Edit::Delete { clip_id, ripple: false }, Edit::Add { track_id, kind: Some(kind), clip }]
            if clip_id == &clip.id =>
        {
            (track_id, *kind, clip)
        }
        [Edit::Add { track_id, kind: Some(kind), clip }]
            if matches!(kind, TrackKind::Text | TrackKind::Overlay) =>
        {
            (track_id, *kind, clip)
        }
        _ => return Err(invalid()),
    };
    if !kind.visual()
        || !bounded(clip)
        || track.len() > 160
        || (kind == TrackKind::Text) != clip.text.is_some()
        || (kind == TrackKind::Text) == clip.asset_id.is_some()
    {
        return Err(invalid());
    }
    let ws = ctx.workspace()?;
    let stamp = || {
        ctx.read(|db| {
            let p = video_project(db, ws, &base.id)?;
            if p.version != base.version {
                return Err(Error::conflict("The project changed. Review the latest version first."));
            }
            let kit = brand::resolve(db, ws, p.brand_id.as_deref())?.map(|b| (b.id, b.version));
            let source = if let Some(id) = &clip.asset_id {
                let a = assets::get(db, ws, id)?;
                if a.state != AssetState::Active || a.kind != AssetKind::Image {
                    return Err(invalid());
                }
                Some((a.sha256, a.updated_at))
            } else {
                None
            };
            Ok((kit, source))
        })
    };
    let original = stamp()?;
    let mut t = Timeline::parse(&base.body)?;
    if t.tracks.iter().any(|tr| &tr.id == track && tr.kind != kind)
        || (input.edits.len() == 2
            && !t.tracks.iter().any(|tr| {
                &tr.id == track
                    && tr.clips.iter().any(|old| {
                        old.id == clip.id && (kind != TrackKind::Video || old.asset_id == clip.asset_id)
                    })
            }))
    {
        return Err(invalid());
    }
    let duration = lengths(ctx, &t).await?;
    for edit in &input.edits {
        timeline::apply(&mut t, edit, &duration)?;
    }
    draft::check_size(&t)?;
    if t.duration(&duration) > 7_200_000 {
        return Err(invalid());
    }
    // Only the visible text is relevant to this single frame. Bound the
    // allocation for full-size transparent title cards.
    let at = input.at_ms;
    let mut count = 0;
    for tr in &mut t.tracks {
        if tr.kind == TrackKind::Text {
            tr.clips.retain(|c| c.start_ms <= at && at < c.start_ms + c.length(None));
            count += tr.clips.len();
        }
    }
    if let Some(captions) = &mut t.captions {
        captions.cues.retain(|c| c.start_ms <= at && at < c.end_ms);
        count += captions.cues.len();
    }
    if count > 48 || at < 0 || at >= t.duration(&duration) {
        return Err(invalid());
    }
    let mut proposed = base.clone();
    proposed.body = serde_json::to_value(&t)?;
    let png = render_job::frame(ctx, &proposed, at, None, None).await?;
    if stamp()? != original {
        return Err(Error::conflict("The project changed. Review the latest version first."));
    }
    Ok(png)
}

// The editor sends a caption document, never arbitrary tracks or source assets.
// A proposed gap or separate SRT must also remove the previous burned-in words.
pub(super) fn replace_captions(ctx: &Ctx, t: &mut Timeline, caps: Captions) -> Result<()> {
    if !matches!(ctx.actor, Actor::Owner | Actor::Person { role: Role::Member, .. }) {
        return Err(Error::new(Code::Denied, "Only an editor can preview unsaved video changes."));
    }
    let mut end = 0;
    if caps.cues.len() > 6_000
        || caps.style.size.is_some_and(|v| !(8.0..=240.0).contains(&v))
        || caps.style.font.as_ref().is_some_and(|s| s.len() > 256)
        || caps.cues.iter().any(|q| {
            let bad = q.start_ms < end
                || q.end_ms <= q.start_ms
                || q.end_ms > 7_200_000
                || q.text.trim().is_empty()
                || q.text.contains('\0')
                || q.text.chars().count() > 320;
            end = q.end_ms;
            bad
        })
    {
        return Err(Error::invalid("Check the caption text, size and timing before previewing."));
    }
    t.captions = (!caps.cues.is_empty()).then_some(caps);
    Ok(())
}
