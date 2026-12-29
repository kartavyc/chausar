//! Turning a timeline into FFmpeg arguments. Pure functions: what to run is decided here, the
//! render job only runs it. Video is built per time window (so renders resume chunk by chunk) and
//! sound for the whole timeline at once (so it has no seams).

use super::timeline::{Clip, Timeline, TrackKind, TransitionKind};
use crate::image::FitMode;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Image,
    Audio,
}
#[derive(Debug, Clone)]
pub struct Media {
    pub path: PathBuf,
    pub kind: MediaKind,
    pub duration_ms: Option<i64>,
    pub has_audio: bool,
    /// Where the interesting part is, as fractions, for cropping to another shape.
    pub focus: (f32, f32),
}

/// Pictures prepared by the shared renderer: text clips, caption cues, the disclosure label.
#[derive(Debug, Clone, Default)]
pub struct Cards {
    pub text: HashMap<String, PathBuf>,
    pub cues: Vec<(i64, i64, PathBuf)>,
    pub disclosure: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct Encoder {
    /// `h264_videotoolbox`, `libopenh264`, `mpeg4`...
    pub video: String,
    pub kbps: u32,
}
impl Encoder {
    fn args(&self) -> Vec<String> {
        let mut a = vec!["-c:v".to_string(), self.video.clone()];
        match self.video.as_str() {
            "mpeg4" => a.extend(["-q:v", "2"].map(String::from)),
            v => {
                a.extend([
                    "-b:v".to_string(),
                    format!("{}k", self.kbps),
                    "-maxrate".to_string(),
                    format!("{}k", self.kbps * 3 / 2),
                    "-bufsize".to_string(),
                    format!("{}k", self.kbps * 2),
                ]);
                if v.contains("videotoolbox") {
                    a.extend(["-profile:v", "high", "-allow_sw", "1"].map(String::from));
                }
            }
        }
        a.extend(["-pix_fmt", "yuv420p"].map(String::from));
        a
    }
}

fn secs(ms: i64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

struct Layer<'a> {
    clip: Option<&'a Clip>,
    track: TrackKind,
    start: i64,
    end: i64,
    /// What fades out at the end, because the next clip fades in from black.
    fade_out_black: i64,
    card: Option<PathBuf>,
}

/// Visual layers bottom to top with their timeline spans.
fn layers<'a>(t: &'a Timeline, media: &HashMap<String, Media>, cards: &Cards, total: i64) -> Vec<Layer<'a>> {
    let mut out = Vec::new();
    for track in t.tracks.iter().filter(|tr| tr.kind.visual()) {
        for (i, c) in track.clips.iter().enumerate() {
            let src = c.asset_id.as_ref().and_then(|a| media.get(a));
            if track.kind != TrackKind::Text && src.is_none_or(|m| m.kind == MediaKind::Audio) {
                continue;
            }
            let len = c.length(src.and_then(|m| m.duration_ms));
            let next_black = track
                .clips
                .get(i + 1)
                .and_then(|n| n.transition)
                .filter(|tr| tr.kind == TransitionKind::FadeBlack)
                .map_or(0, |tr| tr.ms);
            let card = if track.kind == TrackKind::Text { cards.text.get(&c.id).cloned() } else { None };
            if track.kind == TrackKind::Text && card.is_none() {
                continue;
            }
            out.push(Layer {
                clip: Some(c),
                track: track.kind,
                start: c.start_ms,
                end: c.start_ms + len,
                fade_out_black: next_black,
                card,
            });
        }
    }
    for (s, e, p) in &cards.cues {
        out.push(Layer {
            clip: None,
            track: TrackKind::Text,
            start: *s,
            end: *e,
            fade_out_black: 0,
            card: Some(p.clone()),
        });
    }
    if let Some(p) = &cards.disclosure {
        out.push(Layer {
            clip: None,
            track: TrackKind::Text,
            start: 0,
            end: total,
            fade_out_black: 0,
            card: Some(p.clone()),
        });
    }
    out
}

/// Chunk boundaries every `every` ms, moved so none falls inside a transition.
pub fn chunks(t: &Timeline, total: i64, every: i64) -> Vec<(i64, i64)> {
    let busy: Vec<(i64, i64)> = t
        .tracks
        .iter()
        .flat_map(|tr| tr.clips.iter())
        .filter_map(|c| c.transition.map(|tr| (c.start_ms - 1, c.start_ms + tr.ms + 1)))
        .collect();
    let mut out = Vec::new();
    let mut a = 0;
    while a < total {
        let mut b = (a + every).min(total);
        while b < total
            && let Some(&(_, e)) = busy.iter().find(|(s, e)| *s < b && b < *e)
        {
            b = e.min(total);
        }
        out.push((a, b));
        a = b;
    }
    out
}

pub(super) enum Picture<'a> {
    Video(&'a Encoder),
    Still,
    Draft,
}

/// Arguments for the picture of `[a, b)` written to `out`.
#[allow(clippy::too_many_arguments)]
pub fn video_args(
    t: &Timeline,
    media: &HashMap<String, Media>,
    cards: &Cards,
    total: i64,
    a: i64,
    b: i64,
    enc: &Encoder,
    out: &str,
    still: bool,
) -> Vec<String> {
    let mode = if still { Picture::Still } else { Picture::Video(enc) };
    picture_args(t, media, cards, total, a, b, mode, out)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn picture_args(
    t: &Timeline,
    media: &HashMap<String, Media>,
    cards: &Cards,
    total: i64,
    a: i64,
    b: i64,
    mode: Picture<'_>,
    out: &str,
) -> Vec<String> {
    let (w, h, fps) = (t.width, t.height, t.fps.max(1));
    // When scrubbing through an entrance, start its filters at the same
    // instant as playback. Seeking directly to the midpoint restarts a fade.
    let cursor = a;
    let a = if matches!(mode, Picture::Still) {
        t.tracks
            .iter()
            .filter(|tr| tr.kind.visual())
            .flat_map(|tr| &tr.clips)
            .filter(|c| {
                c.start_ms < a && c.transition.is_some_and(|tr| a - c.start_ms < tr.ms && tr.ms <= 6000)
            })
            .map(|c| c.start_ms)
            .min()
            .unwrap_or(a)
    } else {
        a
    };
    let span = (b - a).max(1);
    let bg = t.background.trim_start_matches('#');
    let bg = bg.get(..6).filter(|s| s.bytes().all(|c| c.is_ascii_hexdigit())).unwrap_or("000000");
    let mut args: Vec<String> =
        ["-hide_banner", "-nostdin", "-y", "-f", "lavfi", "-i"].map(String::from).to_vec();
    args.push(format!("color=c=0x{bg}:s={w}x{h}:r={fps}:d={}", secs(span)));
    let mut filters: Vec<String> = Vec::new();
    let mut last = "0:v".to_string();
    let mut n = 0usize;
    for l in layers(t, media, cards, total).iter().filter(|l| l.start < b && l.end > a) {
        n += 1;
        let (ls, le) = (l.start.max(a) - a, l.end.min(b) - a);
        let into = l.start.max(a) - l.start; // how far into the layer the window starts
        let seg = le - ls;
        let frames = ((seg as f64) * fps as f64 / 1000.).ceil().max(1.) as i64;
        let mut eof = "repeat";
        let mut chain: Vec<String> = Vec::new();
        let (mut x, mut y) = ("0".to_string(), "0".to_string());
        if let Some(card) = &l.card {
            args.extend(["-loop", "1", "-framerate"].map(String::from));
            args.extend([
                fps.to_string(),
                "-t".into(),
                secs(seg),
                "-i".into(),
                card.to_string_lossy().into(),
            ]);
            chain.push("format=rgba".into());
        } else if let Some(c) = l.clip {
            let m = &media[c.asset_id.as_ref().expect("media clip")];
            let speed = c.speed();
            match m.kind {
                MediaKind::Video => {
                    eof = "pass";
                    let from = c.in_ms + (into as f64 * speed).round() as i64;
                    args.extend([
                        "-ss".into(),
                        secs(from),
                        "-t".into(),
                        secs((seg as f64 * speed).ceil() as i64 + 100),
                        "-i".into(),
                        m.path.to_string_lossy().into(),
                    ]);
                    chain.push(format!("setpts=(PTS-STARTPTS)/{speed}"));
                    chain.push(format!("fps={fps}"));
                }
                MediaKind::Image | MediaKind::Audio => {
                    args.extend(["-i".into(), m.path.to_string_lossy().into()]);
                }
            }
            let full_frame = l.track == TrackKind::Video;
            let (bw, bh) = match (full_frame, c.rect) {
                (false, Some(r)) => {
                    let (rx, ry, rw, rh) = r.px(w, h);
                    x = format!("{}", rx.round() as i64);
                    y = format!("{}", ry.round() as i64);
                    ((rw.round() as u32).max(2) & !1, (rh.round() as u32).max(2) & !1)
                }
                _ => (w, h),
            };
            let hold = m.kind == MediaKind::Image
                && (l.track == TrackKind::Overlay || c.fit == Some(FitMode::ContainBlur));
            if m.kind == MediaKind::Image && !hold {
                // One decode, then a camera move made of `frames` output frames.
                let total_frames = (((l.end - l.start) as f64) * fps as f64 / 1000.0).round().max(1.0);
                let offset = ((into as f64) * fps as f64 / 1000.0).round();
                let mo = c.motion.unwrap_or(super::timeline::Motion {
                    from: super::timeline::Frame { x: m.focus.0, y: m.focus.1, zoom: 1.0 },
                    to: super::timeline::Frame { x: m.focus.0, y: m.focus.1, zoom: 1.0 },
                });
                let p = format!("((on+{offset})/{total_frames})");
                let lerp = |a: f32, b: f32| format!("({a}+({b}-{a})*{p})");
                let (sw, sh) = (bw * 2, bh * 2);
                chain.push(format!("scale={sw}:{sh}:force_original_aspect_ratio=increase"));
                chain.push(format!(
                    "crop={sw}:{sh}:'max(0,min(iw-ow,{}*iw-ow/2))':'max(0,min(ih-oh,{}*ih-oh/2))'",
                    m.focus.0, m.focus.1
                ));
                chain.push(format!(
                    "zoompan=z='{}':x='max(0,min(iw-iw/zoom,{}*iw-iw/zoom/2))':y='max(0,min(ih-ih/zoom,{}*ih-ih/zoom/2))':d={frames}:s={bw}x{bh}:fps={fps}",
                    lerp(mo.from.zoom.max(1.0), mo.to.zoom.max(1.0)),
                    lerp(mo.from.x, mo.to.x),
                    lerp(mo.from.y, mo.to.y)
                ));
            } else {
                match (full_frame, c.fit.unwrap_or_default()) {
                    (true, FitMode::ContainBlur) => {
                        let blur = (bw.min(bh) / 8).clamp(1, 24);
                        chain.push(format!("split[cb{n}a][cb{n}b];[cb{n}a]scale={bw}:{bh}:force_original_aspect_ratio=increase,crop={bw}:{bh},gblur=sigma={blur}:steps=2[cb{n}bg];[cb{n}b]scale={bw}:{bh}:force_original_aspect_ratio=decrease[cb{n}fg];[cb{n}bg][cb{n}fg]overlay=(W-w)/2:(H-h)/2"));
                    }
                    (true, mode) => {
                        let (fx, fy) = if mode == FitMode::Centre { (0.5, 0.5) } else { m.focus };
                        chain.push(format!("scale={bw}:{bh}:force_original_aspect_ratio=increase"));
                        chain.push(format!(
                            "crop={bw}:{bh}:'max(0,min(iw-ow,{fx}*iw-ow/2))':'max(0,min(ih-oh,{fy}*ih-oh/2))'"
                        ));
                    }
                    (false, _) => chain.push(format!("scale={bw}:{bh}:force_original_aspect_ratio=decrease")),
                }
                if hold {
                    // Hold the fitted image, including transparent logos, for
                    // the exact same number of frames as a moving photo.
                    if frames > 1 {
                        chain.push(format!("loop=loop={}:size=1:start=0,settb=1/{fps},setpts=N", frames - 1));
                    }
                }
            }
            chain.push("setsar=1".into());
            chain.push("format=yuva420p".into());
            if let Some(o) = c.opacity.filter(|o| *o < 1.0) {
                chain.push(format!("colorchannelmixer=aa={o}"));
            }
            if let Some(tr) = c.transition.filter(|tr| into < tr.ms) {
                let st = secs(-into.min(0));
                let d = secs(tr.ms);
                match tr.kind {
                    TransitionKind::Crossfade => chain.push(format!("fade=t=in:st={st}:d={d}:alpha=1")),
                    TransitionKind::FadeBlack => chain.push(format!("fade=t=in:st={st}:d={d}")),
                    TransitionKind::SlideLeft => {
                        x = format!("'if(lt(t,{s}+{d}),W-W*(t-{s})/{d},{x})'", s = secs(ls))
                    }
                    TransitionKind::SlideUp => {
                        y = format!("'if(lt(t,{s}+{d}),H-H*(t-{s})/{d},{y})'", s = secs(ls))
                    }
                }
            }
            if l.fade_out_black > 0 && l.end <= b {
                chain.push(format!(
                    "fade=t=out:st={}:d={}",
                    secs(seg - l.fade_out_black),
                    secs(l.fade_out_black)
                ));
            }
        }
        // A newly placed still can begin between output frames. Keep it
        // through its final partial frame, but never past its exclusive end.
        chain.push(format!("settb=AVTB,setpts=PTS-STARTPTS+{}/TB", secs(ls)));
        filters.push(format!("[{n}:v]{}[l{n}]", chain.join(",")));
        filters.push(format!(
            "[{last}][l{n}]overlay=x={x}:y={y}:eval=frame:eof_action={eof}:enable='gte(t,{})*lt(t,{})'[o{n}]",
            secs(ls),
            secs(le)
        ));
        last = format!("o{n}");
    }
    // Compose before scaling so text sizes, crops, and overlay positions match the export.
    if matches!(mode, Picture::Draft) {
        filters.push(format!("[{last}]scale=512:512:force_original_aspect_ratio=decrease:force_divisible_by=2,format=yuvj420p[out]"));
    } else {
        filters.push(format!("[{last}]format=yuv420p[out]"));
    }
    args.extend(["-filter_complex".into(), filters.join(";"), "-map".into(), "[out]".into(), "-an".into()]);
    if matches!(mode, Picture::Still) {
        if cursor > a {
            // A title or logo placed exactly at the cursor may start
            // between two samples. The preceding frame cannot show it.
            let frame = ((cursor - a) * fps as i64 + 999) / 1000;
            args.extend(["-ss".into(), secs(frame * 1000 / fps as i64)]);
        }
        args.extend(["-frames:v", "1", "-f", "image2", "-c:v", "png"].map(String::from));
    } else if let Picture::Video(enc) = mode {
        args.extend(enc.args());
        args.extend([
            "-r".into(),
            fps.to_string(),
            "-g".into(),
            (fps * 2).to_string(),
            "-t".into(),
            secs(span),
            "-progress".into(),
            "pipe:1".into(),
            "-nostats".into(),
        ]);
    } else {
        args.extend(["-c:v", "mjpeg", "-q:v", "6", "-threads", "2", "-f", "image2"].map(String::from));
    }
    args.push(out.into());
    args
}

/// Arguments for the whole soundtrack, written as AAC to `out`.
pub fn audio_args(t: &Timeline, media: &HashMap<String, Media>, total: i64, out: &str) -> Vec<String> {
    soundtrack(t, media, total, out, None)
}

/// Trim the mixed track only after applying fades, voice ducking and level limiting.
pub(super) fn soundtrack(
    t: &Timeline,
    media: &HashMap<String, Media>,
    total: i64,
    out: &str,
    draft_from: Option<i64>,
) -> Vec<String> {
    let mut args: Vec<String> = ["-hide_banner", "-nostdin", "-y"].map(String::from).to_vec();
    let voice: Vec<(i64, i64)> = t
        .tracks
        .iter()
        .filter(|tr| tr.kind == TrackKind::Voiceover && !tr.muted && tr.volume.unwrap_or(1.) > 0.)
        .flat_map(|tr| tr.clips.iter())
        .filter(|c| {
            !c.mute
                && c.volume.unwrap_or(1.) > 0.
                && c.asset_id.as_ref().and_then(|a| media.get(a)).is_some_and(|m| m.has_audio)
        })
        .map(|c| {
            (
                c.start_ms,
                c.start_ms
                    + c.length(c.asset_id.as_ref().and_then(|a| media.get(a)).and_then(|m| m.duration_ms)),
            )
        })
        .collect();
    let mut filters = Vec::new();
    let mut n = 0usize;
    for tr in t.tracks.iter().filter(|tr| !tr.muted && tr.kind != TrackKind::Text) {
        for c in tr.clips.iter().filter(|c| !c.mute) {
            let Some(m) = c.asset_id.as_ref().and_then(|a| media.get(a)) else { continue };
            if !m.has_audio || (tr.kind == TrackKind::Overlay && m.kind != MediaKind::Audio) {
                continue;
            }
            let speed = c.speed();
            let len = c.length(m.duration_ms);
            args.extend([
                "-ss".into(),
                secs(c.in_ms),
                "-t".into(),
                secs((len as f64 * speed).ceil() as i64),
                "-i".into(),
                m.path.to_string_lossy().into(),
            ]);
            let mut chain = vec![
                "aresample=48000".to_string(),
                "aformat=channel_layouts=stereo".into(),
                "asetpts=PTS-STARTPTS".into(),
            ];
            // atempo takes 0.5 to 2 per stage; chain stages for the rest.
            let mut s = speed;
            while s > 2.0 {
                chain.push("atempo=2".into());
                s /= 2.0;
            }
            while s < 0.5 {
                chain.push("atempo=0.5".into());
                s /= 0.5;
            }
            if (s - 1.0).abs() > 1e-3 {
                chain.push(format!("atempo={s:.4}"));
            }
            let vol = c.volume.unwrap_or(1.0).clamp(0.0, 2.0) * tr.volume.unwrap_or(1.0).clamp(0.0, 2.0);
            if (vol - 1.0).abs() > 1e-3 {
                chain.push(format!("volume={vol:.3}"));
            }
            if c.fade_in_ms > 0 {
                chain.push(format!("afade=t=in:st=0:d={}", secs(c.fade_in_ms)));
            }
            if c.fade_out_ms > 0 {
                chain.push(format!(
                    "afade=t=out:st={}:d={}",
                    secs((len - c.fade_out_ms).max(0)),
                    secs(c.fade_out_ms)
                ));
            }
            chain.push(format!("atrim=0:{}", secs(len)));
            chain.push(format!("adelay={}:all=1", c.start_ms));
            if tr.kind == TrackKind::Music && tr.duck && !voice.is_empty() {
                let during: Vec<String> = voice
                    .iter()
                    .map(|(a, b)| format!("between(t,{},{})", secs(a - 150), secs(b + 150)))
                    .collect();
                chain.push(format!("volume='if(gt({},0),0.25,1)':eval=frame", during.join("+")));
            }
            // Every input padded to the full length with a finite pad: an endless pad after the
            // mix can spin forever in FFmpeg's filter thread.
            chain.push(format!("apad=whole_dur={}", secs(total)));
            filters.push(format!("[{n}:a]{}[a{n}]", chain.join(",")));
            n += 1;
        }
    }
    if n == 0 {
        args.extend(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo"].map(String::from));
        filters.push(format!("[0:a]atrim=0:{}[mix]", secs(total)));
    } else {
        let ins: String = (0..n).map(|i| format!("[a{i}]")).collect();
        filters.push(format!(
            "{ins}amix=inputs={n}:normalize=0:duration=longest,atrim=0:{},alimiter=limit=0.97[mix]",
            secs(total)
        ));
    }
    args.extend(["-filter_complex".into(), filters.join(";"), "-map".into(), "[mix]".into()]);
    if let Some(from) = draft_from {
        args.extend(["-ss".into(), secs(from)]);
        args.extend(["-c:a", "pcm_s16le", "-ar", "24000"].map(String::from));
    } else {
        args.extend(["-c:a", "aac", "-b:a", "160k"].map(String::from));
    }
    args.extend(["-t".into(), secs(total - draft_from.unwrap_or(0)), out.into()]);
    args
}

#[cfg(test)]
mod tests {
    use super::super::timeline::{Track, Transition};
    use super::*;

    #[test]
    fn muted_narration_does_not_lower_music_in_the_draft_or_export() {
        let clip = Clip { id: "voice".into(), asset_id: Some("audio".into()), ..Default::default() };
        let mut t = Timeline {
            tracks: vec![
                Track { kind: TrackKind::Voiceover, clips: vec![clip.clone()], ..Default::default() },
                Track {
                    kind: TrackKind::Music,
                    duck: true,
                    clips: vec![Clip { id: "music".into(), ..clip }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let media = HashMap::from([(
            "audio".into(),
            Media {
                path: "tone.wav".into(),
                kind: MediaKind::Audio,
                has_audio: true,
                duration_ms: Some(1200),
                focus: (0.5, 0.5),
            },
        )]);
        for from in [None, Some(200)] {
            let ducked =
                |t: &Timeline| soundtrack(t, &media, 1200, "mix", from).join(" ").contains("between(t");
            t.tracks[0].volume = Some(1.);
            t.tracks[0].clips[0].mute = false;
            assert!(ducked(&t));
            t.tracks[0].clips[0].mute = true;
            assert!(!ducked(&t));
            t.tracks[0].clips[0].mute = false;
            t.tracks[0].volume = Some(0.);
            assert!(!ducked(&t));
        }
    }

    #[test]
    fn chunks_avoid_transitions_and_cover_everything() {
        let t = Timeline {
            tracks: vec![Track {
                id: "v".into(),
                clips: vec![Clip {
                    id: "b".into(),
                    asset_id: Some("x".into()),
                    start_ms: 9_800,
                    transition: Some(Transition { kind: TransitionKind::Crossfade, ms: 500 }),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        };
        // A transition at the very end must not hold the last chunk open forever.
        assert_eq!(chunks(&t, 10_300, 10_000), [(0, 10_300)]);
        let c = chunks(&t, 25_000, 10_000);
        assert_eq!(c.first().unwrap().0, 0);
        assert_eq!(c.last().unwrap().1, 25_000);
        assert!(c.windows(2).all(|w| w[0].1 == w[1].0));
        assert!(c.iter().all(|(_, b)| !(*b > 9_799 && *b < 10_301)), "{c:?}");
    }
}
