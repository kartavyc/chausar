//! Captions normally stay on the project clock. When an editor explicitly ties
//! them to a track, use clip identity and source time, never a file name or words.
use super::{Clip, Edit, Lengths, Timeline, TimelineEdit, Track, TrackKind, captions::Cue, timeline};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize, JsonSchema)]
pub(super) struct CaptionChange {
    /// Position in the original captions, starting at one.
    line: usize,
    before: Cue,
    /// Missing when the entire line is being removed.
    after: Option<Cue>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct TimelinePreview {
    version: i64,
    changes: Vec<CaptionChange>,
    /// Includes the known source durations, edits and resulting captions.
    review: String,
}

fn ambiguous() -> Error {
    Error::invalid("This change crosses a caption or overlaps another clip.")
        .recovery("Adjust the caption boundaries first, or keep the current caption times.")
}

fn track<'a>(t: &'a Timeline, id: &str) -> Result<&'a Track> {
    let mut tracks = t.tracks.iter().filter(|tr| tr.id == id);
    let tr = tracks.next().ok_or_else(ambiguous)?;
    if tracks.next().is_some()
        || !matches!(tr.kind, TrackKind::Audio | TrackKind::Video | TrackKind::Voiceover)
    {
        return Err(ambiguous());
    }
    Ok(tr)
}

fn length(c: &Clip, durations: &Lengths) -> Result<i64> {
    let duration = c.asset_id.as_ref().and_then(|id| durations.get(id)).copied();
    if c.duration_ms.is_none() && c.out_ms.is_none() && duration.is_none() {
        return Err(Error::invalid("Wait for the clip length before moving its captions."));
    }
    Ok(c.length(duration))
}

// Only lines touched by the old or new position of a changed clip need an
// owner. An earlier split across a caption must not block editing a later shot.
fn changed_spans(before: &Track, after: &Track, durations: &Lengths) -> Result<Vec<(i64, i64)>> {
    let mut spans = Vec::new();
    let mut include = |c: &Clip| -> Result<()> {
        let end = c.start_ms.checked_add(length(c, durations)?).ok_or_else(ambiguous)?;
        spans.push((c.start_ms, end));
        Ok(())
    };
    for old in &before.clips {
        let next = after.clips.iter().find(|c| c.id == old.id);
        if Some(old) != next {
            include(old)?;
            if let Some(c) = next {
                include(c)?;
            }
        }
    }
    Ok(spans)
}

// A line may follow exactly one clip. Independent lines in gaps stay put.
// A partial line cannot safely be shortened without knowing which words it contains.
fn owner<'a>(track: &'a Track, q: &Cue, durations: &Lengths) -> Result<Option<&'a Clip>> {
    let mut found = None;
    for clip in &track.clips {
        if clip.start_ms >= q.end_ms {
            continue;
        }
        let end = clip.start_ms.checked_add(length(clip, durations)?).ok_or_else(ambiguous)?;
        if end <= q.start_ms {
            continue;
        }
        if found.is_some() || q.start_ms < clip.start_ms || q.end_ms > end {
            return Err(ambiguous());
        }
        found = Some(clip);
    }
    Ok(found)
}

fn mapped(q: &Cue, old: &Clip, next: &Clip, durations: &Lengths) -> Result<Option<Cue>> {
    let old_len = length(old, durations)?;
    let next_len = length(next, durations)?;
    let relative = |when: i64| {
        let local = when - old.start_ms;
        // Keep the exact ends of clips even after fractional playback speeds are rounded.
        if local == old_len
            && old.in_ms == next.in_ms
            && old.out_ms == next.out_ms
            && old.duration_ms == next.duration_ms
        {
            return next_len;
        }
        if old.in_ms == next.in_ms && old.speed() == next.speed() {
            return local;
        }
        ((local as f64 * old.speed() + (old.in_ms - next.in_ms) as f64) / next.speed()).round() as i64
    };
    let start = relative(q.start_ms);
    let end = relative(q.end_ms);
    if end <= 0 || start >= next_len {
        return Ok(None);
    }
    if start < 0 || end > next_len || end <= start {
        return Err(ambiguous());
    }
    Ok(Some(Cue {
        start_ms: next.start_ms.checked_add(start).ok_or_else(ambiguous)?,
        end_ms: next.start_ms.checked_add(end).ok_or_else(ambiguous)?,
        text: q.text.clone(),
    }))
}

fn follow(
    before: &Track,
    after: &Track,
    cues: &[Cue],
    durations: &Lengths,
) -> Result<(Vec<Cue>, Vec<CaptionChange>)> {
    let mut result = Vec::with_capacity(cues.len());
    let mut changes = Vec::new();
    let mut last = 0;
    let spans = changed_spans(before, after, durations)?;
    for (idx, q) in cues.iter().enumerate() {
        if q.start_ms < last || q.end_ms <= q.start_ms {
            return Err(ambiguous());
        }
        last = q.end_ms;
        if !spans.iter().any(|&(a, b)| a < q.end_ms && b > q.start_ms) {
            result.push(q.clone());
            continue;
        }
        let from = owner(before, q, durations)?;
        let updated = match from {
            None => Some(q.clone()),
            Some(old) => match after.clips.iter().find(|c| c.id == old.id) {
                None => None,
                Some(next) => mapped(q, old, next, durations)?,
            },
        };
        if updated.as_ref() != Some(q) {
            changes.push(CaptionChange { line: idx + 1, before: q.clone(), after: updated.clone() });
        }
        if let Some(new) = updated {
            if owner(after, &new, durations)?.map(|c| &c.id) != from.map(|c| &c.id) {
                return Err(ambiguous());
            }
            result.push(new);
        }
    }
    result.sort_by_key(|q| q.start_ms);
    if result.windows(2).any(|pair| pair[0].end_ms > pair[1].start_ms) {
        return Err(ambiguous());
    }
    Ok((result, changes))
}

// Preview and save both take this path. An older engine cannot produce a review.
pub(super) fn apply(
    t: &mut Timeline,
    input: &TimelineEdit,
    durations: &Lengths,
    version: i64,
) -> Result<TimelinePreview> {
    let target = input.caption_track.as_deref().map(|id| track(t, id).cloned()).transpose()?;
    if let Some(before) = &target {
        if input.version != Some(version) {
            return Err(ambiguous());
        }
        for edit in &input.edits {
            let clip_id = match edit {
                Edit::Trim { clip_id, .. }
                | Edit::Speed { clip_id, .. }
                | Edit::Move { clip_id, track_id: None, .. }
                | Edit::Delete { clip_id, .. }
                | Edit::Transition { clip_id, .. } => clip_id,
                _ => return Err(ambiguous()),
            };
            if !before.clips.iter().any(|c| &c.id == clip_id) {
                return Err(ambiguous());
            }
        }
    }
    for edit in &input.edits {
        timeline::apply(t, edit, durations)?;
    }
    t.check()?;
    let mut changes = Vec::new();
    if let Some(before) = target {
        let after = track(t, &before.id)?;
        if let Some(captions) = &t.captions {
            let (cues, diff) = follow(&before, after, &captions.cues, durations)?;
            changes = diff;
            t.captions.as_mut().unwrap().cues = cues;
        }
    }
    let review = crate::store::sha256(&serde_json::to_vec(&(
        version,
        &input.project_id,
        &input.caption_track,
        &input.edits,
        durations.iter().collect::<BTreeMap<_, _>>(),
        t,
        &changes,
    ))?);
    if input.expected_review.as_ref().is_some_and(|s| s != &review) {
        return Err(Error::conflict("The project changed. Review the latest version first."));
    }
    Ok(TimelinePreview { version, changes, review })
}
