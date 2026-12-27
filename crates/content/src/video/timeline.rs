//! Our own timeline document: tracks of clips with trims, speed, transitions, text, captions,
//! sound levels, ducking and aspect-ratio variants. Times are integer milliseconds.

use super::captions::Captions;
use crate::image::{FitMode, Rect, TextStyle};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackKind {
    /// The main picture. Clips play one after another.
    #[default]
    Video,
    /// Pictures and clips over the main picture: logos, picture-in-picture, stickers.
    Overlay,
    /// Titles and lower thirds.
    Text,
    /// Sound effects and other audio.
    Audio,
    /// Narration. Music tracks marked `duck` get quieter while it plays.
    Voiceover,
    Music,
}
impl TrackKind {
    pub fn visual(self) -> bool {
        matches!(self, TrackKind::Video | TrackKind::Overlay | TrackKind::Text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    /// Blend from the previous clip.
    Crossfade,
    /// Through black.
    FadeBlack,
    /// Push in from the right.
    SlideLeft,
    /// Push in from the bottom.
    SlideUp,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Transition {
    pub kind: TransitionKind,
    pub ms: i64,
}

/// A camera position on a still: centre as fractions and zoom (1 shows the whole frame).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Frame {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}
/// A slow camera move over a still, from one frame to another.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Motion {
    pub from: Frame,
    pub to: Frame,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Clip {
    pub id: String,
    /// Video, picture or sound from the library.
    pub asset_id: Option<String>,
    /// Words for a text track.
    pub text: Option<String>,
    pub style: Option<TextStyle>,
    /// Where it starts on the timeline.
    pub start_ms: i64,
    /// Trim: where in the source it starts.
    pub in_ms: i64,
    /// Trim: where in the source it ends. Leave out for the end of the source.
    pub out_ms: Option<i64>,
    /// Length on the timeline for pictures and text.
    pub duration_ms: Option<i64>,
    /// 0.25 to 4. Default 1.
    pub speed: Option<f32>,
    /// Sound level, 0 to 2. Default 1.
    pub volume: Option<f32>,
    pub fade_in_ms: i64,
    pub fade_out_ms: i64,
    pub transition: Option<Transition>,
    /// Placement on overlay and text tracks, as fractions of the frame.
    pub rect: Option<Rect>,
    /// How the main picture fills the frame.
    pub fit: Option<FitMode>,
    pub motion: Option<Motion>,
    pub opacity: Option<f32>,
    /// Leave this clip's own sound out.
    pub mute: bool,
}
impl Clip {
    pub fn speed(&self) -> f64 {
        self.speed.unwrap_or(1.0).clamp(0.25, 4.0) as f64
    }
    /// Length on the timeline, given the source length for media.
    pub fn length(&self, source_ms: Option<i64>) -> i64 {
        if let Some(d) = self.duration_ms {
            return d.max(1);
        }
        let out = self.out_ms.or(source_ms).unwrap_or(self.in_ms + 5_000);
        (((out - self.in_ms).max(1)) as f64 / self.speed()).round() as i64
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Track {
    pub id: String,
    pub kind: TrackKind,
    pub name: Option<String>,
    pub clips: Vec<Clip>,
    /// 0 to 2. Default 1.
    pub volume: Option<f32>,
    pub muted: bool,
    /// Music only: lower it while narration plays.
    pub duck: bool,
}

/// Another frame shape of the same timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Variant {
    /// Such as `9:16`, `1:1`, `16:9`.
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub fit: FitMode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Timeline {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub background: String,
    pub tracks: Vec<Track>,
    pub captions: Option<Captions>,
    pub variants: Vec<Variant>,
    /// Shown at the end when anything in it was generated or virtually staged. Filled in by Chausar.
    pub disclosure: Option<String>,
    /// The clips that need a label already carry their own (a walkthrough labels each staged room),
    /// so no label for the whole video is added.
    pub labelled_in_place: bool,
}
impl Default for Timeline {
    fn default() -> Self {
        Timeline {
            width: 1080,
            height: 1920,
            fps: 30,
            background: "#000000".into(),
            tracks: vec![],
            captions: None,
            variants: vec![],
            disclosure: None,
            labelled_in_place: false,
        }
    }
}

/// Source lengths, looked up by the caller (from the library) when needed.
pub type Lengths = std::collections::HashMap<String, i64>;

impl Timeline {
    pub fn parse(v: &Value) -> Result<Timeline> {
        serde_json::from_value(v.clone()).map_err(|e| Error::invalid(e.to_string()))
    }
    pub fn check(&self) -> Result<()> {
        if self.width < 16
            || self.height < 16
            || self.width > 7680
            || self.height > 7680
            || self.width % 2 == 1
            || self.height % 2 == 1
        {
            return Err(Error::invalid("Frame sides must be even and between 16 and 7,680 pixels."));
        }
        if !(1..=60).contains(&self.fps) {
            return Err(Error::invalid("Use between 1 and 60 frames a second."));
        }
        let mut ids = std::collections::HashSet::new();
        for t in &self.tracks {
            for c in &t.clips {
                if c.id.is_empty() || !ids.insert(c.id.clone()) {
                    return Err(Error::invalid("Every clip needs its own id."));
                }
                if c.start_ms < 0 || c.in_ms < 0 || c.out_ms.is_some_and(|o| o <= c.in_ms) {
                    return Err(Error::invalid(format!(
                        "Clip {} has a trim that ends before it starts.",
                        c.id
                    )));
                }
                if c.asset_id.is_none() && c.text.is_none() {
                    return Err(Error::invalid(format!("Clip {} needs a picture, sound or text.", c.id)));
                }
                if t.kind == TrackKind::Text && c.text.is_none() {
                    return Err(Error::invalid(format!("Clip {} is on a text track but has no text.", c.id)));
                }
            }
        }
        for v in &self.variants {
            if v.width % 2 == 1 || v.height % 2 == 1 || v.width < 16 || v.height < 16 {
                return Err(Error::invalid(format!("Variant {} needs even sides.", v.name)));
            }
        }
        Ok(())
    }
    /// Where the timeline ends.
    pub fn duration(&self, lengths: &Lengths) -> i64 {
        let clips = self
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .map(|c| c.start_ms + c.length(c.asset_id.as_ref().and_then(|a| lengths.get(a)).copied()));
        let caps = self.captions.iter().flat_map(|c| c.cues.iter().map(|q| q.end_ms));
        clips.chain(caps).max().unwrap_or(0)
    }
    pub fn find(&mut self, clip_id: &str) -> Result<(usize, usize)> {
        for (ti, t) in self.tracks.iter().enumerate() {
            if let Some(ci) = t.clips.iter().position(|c| c.id == clip_id) {
                return Ok((ti, ci));
            }
        }
        Err(Error::invalid(format!("There is no clip {clip_id} in this timeline.")))
    }
    /// The same timeline at another frame size; positions are fractions so only fit changes.
    pub fn variant(&self, name: Option<&str>, preset: Option<&crate::presets::Preset>) -> Result<Timeline> {
        let mut t = self.clone();
        let (w, h, fit) = match (name, preset) {
            (Some(n), _) => {
                let v = self
                    .variants
                    .iter()
                    .find(|v| v.name == n)
                    .ok_or_else(|| Error::invalid(format!("This video has no {n} version.")))?;
                (v.width, v.height, Some(v.fit))
            }
            (None, Some(p)) => (p.width, p.height, None),
            (None, None) => return Ok(t),
        };
        let reshaped = (w, h) != (self.width, self.height);
        t.width = w;
        t.height = h;
        if let Some(fps) = preset.map(|p| p.fps) {
            t.fps = fps.min(self.fps.max(fps));
        }
        if reshaped {
            for track in t.tracks.iter_mut().filter(|tr| tr.kind == TrackKind::Video) {
                for c in &mut track.clips {
                    c.fit = Some(c.fit.or(fit).unwrap_or_default());
                }
            }
        }
        Ok(t)
    }
}

/// An edit a person makes with the mouse or keyboard, or an agent makes by name.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "edit", rename_all = "snake_case")]
pub enum Edit {
    /// Cut a clip in two at a timeline time.
    Split {
        clip_id: String,
        at_ms: i64,
    },
    /// Change where a clip starts or ends in its source.
    Trim {
        clip_id: String,
        in_ms: Option<i64>,
        out_ms: Option<i64>,
        duration_ms: Option<i64>,
    },
    /// Move a clip in time, optionally to another track.
    Move {
        clip_id: String,
        start_ms: i64,
        track_id: Option<String>,
    },
    Speed {
        clip_id: String,
        speed: f32,
    },
    Volume {
        clip_id: Option<String>,
        track_id: Option<String>,
        volume: f32,
    },
    /// Remove a clip; `ripple` closes the gap on its track.
    Delete {
        clip_id: String,
        #[serde(default)]
        ripple: bool,
    },
    /// Add a clip to a track (made if missing, with the given kind).
    Add {
        track_id: String,
        #[serde(default)]
        kind: Option<TrackKind>,
        clip: Box<Clip>,
    },
    Transition {
        clip_id: String,
        transition: Option<Transition>,
    },
    /// Snap a clip's start to the nearest clip edge within `within_ms`.
    Snap {
        clip_id: String,
        within_ms: i64,
    },
}

/// Clip edges on other clips: where a dragged clip may snap.
pub fn edges(t: &Timeline, lengths: &Lengths, except: &str) -> Vec<i64> {
    let mut out = vec![0];
    for c in t.tracks.iter().flat_map(|t| t.clips.iter()).filter(|c| c.id != except) {
        out.push(c.start_ms);
        out.push(c.start_ms + c.length(c.asset_id.as_ref().and_then(|a| lengths.get(a)).copied()));
    }
    out
}

pub fn apply(t: &mut Timeline, e: &Edit, lengths: &Lengths) -> Result<()> {
    let len_of = |c: &Clip| c.length(c.asset_id.as_ref().and_then(|a| lengths.get(a)).copied());
    match e {
        Edit::Split { clip_id, at_ms } => {
            let (ti, ci) = t.find(clip_id)?;
            let c = t.tracks[ti].clips[ci].clone();
            let len = len_of(&c);
            let cut = at_ms - c.start_ms;
            if cut <= 0 || cut >= len {
                return Err(Error::invalid("Split inside the clip, not at its edge."));
            }
            let mut a = c.clone();
            let mut b = c.clone();
            b.id = format!("{}-b", c.id);
            while t.tracks.iter().flat_map(|t| t.clips.iter()).any(|x| x.id == b.id) {
                b.id.push('b');
            }
            b.start_ms = *at_ms;
            b.transition = None;
            a.fade_out_ms = 0;
            b.fade_in_ms = 0;
            if c.duration_ms.is_some() {
                a.duration_ms = Some(cut);
                b.duration_ms = Some(len - cut);
            } else {
                let src_cut = c.in_ms + (cut as f64 * c.speed()).round() as i64;
                a.out_ms = Some(src_cut);
                b.in_ms = src_cut;
            }
            t.tracks[ti].clips[ci] = a;
            t.tracks[ti].clips.insert(ci + 1, b);
        }
        Edit::Trim { clip_id, in_ms, out_ms, duration_ms } => {
            let (ti, ci) = t.find(clip_id)?;
            let c = &mut t.tracks[ti].clips[ci];
            if let Some(i) = in_ms {
                c.in_ms = (*i).max(0);
            }
            if out_ms.is_some() {
                c.out_ms = *out_ms;
            }
            if duration_ms.is_some() {
                c.duration_ms = *duration_ms;
            }
            if c.out_ms.is_some_and(|o| o <= c.in_ms) {
                return Err(Error::invalid("The trim would leave nothing of the clip."));
            }
        }
        Edit::Move { clip_id, start_ms, track_id } => {
            let (ti, ci) = t.find(clip_id)?;
            let mut c = t.tracks[ti].clips.remove(ci);
            c.start_ms = (*start_ms).max(0);
            let dest = match track_id {
                Some(id) => t
                    .tracks
                    .iter()
                    .position(|tr| &tr.id == id)
                    .ok_or_else(|| Error::invalid(format!("There is no track {id}.")))?,
                None => ti,
            };
            let clips = &mut t.tracks[dest].clips;
            let at = clips.iter().position(|x| x.start_ms > c.start_ms).unwrap_or(clips.len());
            clips.insert(at, c);
        }
        Edit::Speed { clip_id, speed } => {
            if !(0.25..=4.0).contains(speed) {
                return Err(Error::invalid("Speed goes from 0.25 to 4 times."));
            }
            // Later clips on the track move with the clip's new end, so no gap or overlap opens.
            let (ti, ci) = t.find(clip_id)?;
            let old = len_of(&t.tracks[ti].clips[ci]);
            let end = t.tracks[ti].clips[ci].start_ms + old;
            t.tracks[ti].clips[ci].speed = Some(*speed);
            let delta = len_of(&t.tracks[ti].clips[ci]) - old;
            for x in t.tracks[ti].clips.iter_mut().filter(|x| x.start_ms >= end) {
                x.start_ms += delta;
            }
        }
        Edit::Volume { clip_id, track_id, volume } => {
            let v = Some(volume.clamp(0.0, 2.0));
            match (clip_id, track_id) {
                (Some(c), _) => {
                    let (ti, ci) = t.find(c)?;
                    t.tracks[ti].clips[ci].volume = v;
                }
                (None, Some(tid)) => {
                    t.tracks
                        .iter_mut()
                        .find(|tr| &tr.id == tid)
                        .ok_or_else(|| Error::invalid(format!("There is no track {tid}.")))?
                        .volume = v;
                }
                _ => return Err(Error::invalid("Say which clip or track.")),
            }
        }
        Edit::Delete { clip_id, ripple } => {
            let (ti, ci) = t.find(clip_id)?;
            let c = t.tracks[ti].clips.remove(ci);
            if *ripple {
                let gap = len_of(&c);
                for x in t.tracks[ti].clips.iter_mut().filter(|x| x.start_ms >= c.start_ms) {
                    x.start_ms -= gap;
                }
            }
        }
        Edit::Add { track_id, kind, clip } => {
            if t.tracks.iter().flat_map(|t| t.clips.iter()).any(|x| x.id == clip.id) {
                return Err(Error::invalid(format!("There is already a clip {}.", clip.id)));
            }
            let pos = match t.tracks.iter().position(|tr| &tr.id == track_id) {
                Some(p) => p,
                None => {
                    t.tracks.push(Track {
                        id: track_id.clone(),
                        kind: kind.unwrap_or_default(),
                        ..Default::default()
                    });
                    t.tracks.len() - 1
                }
            };
            let clips = &mut t.tracks[pos].clips;
            let at = clips.iter().position(|x| x.start_ms > clip.start_ms).unwrap_or(clips.len());
            clips.insert(at, (**clip).clone());
        }
        Edit::Transition { clip_id, transition } => {
            let (ti, ci) = t.find(clip_id)?;
            t.tracks[ti].clips[ci].transition = *transition;
        }
        Edit::Snap { clip_id, within_ms } => {
            let candidates = edges(t, lengths, clip_id);
            let (ti, ci) = t.find(clip_id)?;
            let c = &mut t.tracks[ti].clips[ci];
            if let Some(best) = candidates.into_iter().min_by_key(|e| (e - c.start_ms).abs())
                && (best - c.start_ms).abs() <= *within_ms
            {
                c.start_ms = best;
            }
        }
    }
    t.check()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: &str, start: i64, out: i64) -> Clip {
        Clip {
            id: id.into(),
            asset_id: Some("ast_x".into()),
            start_ms: start,
            out_ms: Some(out),
            ..Default::default()
        }
    }
    fn tl() -> Timeline {
        Timeline {
            tracks: vec![Track {
                id: "v".into(),
                clips: vec![clip("a", 0, 4000), clip("b", 4000, 3000)],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn split_keeps_total_length_and_source_continuity() {
        let mut t = tl();
        let l = Lengths::new();
        apply(&mut t, &Edit::Split { clip_id: "a".into(), at_ms: 1500 }, &l).unwrap();
        let c = &t.tracks[0].clips;
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].out_ms, c[1].in_ms, c[1].start_ms), (Some(1500), 1500, 1500));
        assert_eq!(t.duration(&l), 7000);
    }

    #[test]
    fn speed_changes_length_and_ripple_delete_closes_gap() {
        let mut t = tl();
        let l = Lengths::new();
        apply(&mut t, &Edit::Speed { clip_id: "a".into(), speed: 2.0 }, &l).unwrap();
        assert_eq!(t.tracks[0].clips[0].length(None), 2000);
        assert_eq!(t.tracks[0].clips[1].start_ms, 2000, "the next clip follows");
        apply(&mut t, &Edit::Delete { clip_id: "a".into(), ripple: true }, &l).unwrap();
        assert_eq!(t.tracks[0].clips[0].start_ms, 0);
    }

    #[test]
    fn snapping_and_bad_trims() {
        let mut t = tl();
        let l = Lengths::new();
        apply(&mut t, &Edit::Move { clip_id: "b".into(), start_ms: 4120, track_id: None }, &l).unwrap();
        apply(&mut t, &Edit::Snap { clip_id: "b".into(), within_ms: 200 }, &l).unwrap();
        assert_eq!(t.tracks[0].clips[1].start_ms, 4000);
        assert!(
            apply(
                &mut t,
                &Edit::Trim { clip_id: "b".into(), in_ms: Some(3500), out_ms: None, duration_ms: None },
                &l
            )
            .is_err()
        );
    }
}
