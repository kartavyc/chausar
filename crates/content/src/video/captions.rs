//! Captions: SRT and WebVTT in and out, styles, and line breaking for burning in.

use crate::image::{Align, Rect, TextStyle, VAlign};
use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionLook {
    /// White words with a dark outline, low in the frame.
    #[default]
    Outline,
    /// White words on a dark box.
    Boxed,
    /// Large bold words in the middle, for reels.
    Bold,
    /// Brand colour box with light words.
    Brand,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct CaptionStyle {
    pub look: CaptionLook,
    /// Font family or `brand.body`.
    pub font: Option<String>,
    /// Size on a 1080-pixel frame.
    pub size: Option<f32>,
    pub uppercase: bool,
    /// Where on the frame: `bottom`, `middle` or `top`.
    pub position: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Captions {
    /// BCP 47 language, such as `en` or `hi`.
    pub language: Option<String>,
    pub cues: Vec<Cue>,
    pub style: CaptionStyle,
    /// Draw them into the picture. Otherwise they ship as a separate file.
    pub burn_in: bool,
}

impl CaptionStyle {
    /// Box and text style for the shared renderer.
    pub fn layout(&self) -> (Rect, TextStyle) {
        let pos = self.position.as_deref().unwrap_or(if self.look == CaptionLook::Bold {
            "middle"
        } else {
            "bottom"
        });
        let rect = match pos {
            "top" => Rect { x: 0.08, y: 0.08, w: 0.84, h: 0.18 },
            "middle" => Rect { x: 0.08, y: 0.40, w: 0.84, h: 0.2 },
            // Clear of platform buttons at the very bottom of vertical video.
            _ => Rect { x: 0.08, y: 0.68, w: 0.84, h: 0.16 },
        };
        let base = TextStyle {
            font: self.font.clone().or(Some("brand.body".into())),
            size: Some(self.size.unwrap_or(if self.look == CaptionLook::Bold { 76.0 } else { 54.0 })),
            weight: Some(if self.look == CaptionLook::Bold { 800 } else { 600 }),
            colour: Some("#FFFFFF".into()),
            align: Align::Centre,
            valign: match pos {
                "top" => VAlign::Top,
                "middle" => VAlign::Middle,
                _ => VAlign::Bottom,
            },
            uppercase: self.uppercase || self.look == CaptionLook::Bold,
            line_height: Some(1.2),
            ..Default::default()
        };
        let style = match self.look {
            CaptionLook::Outline | CaptionLook::Bold => {
                TextStyle { stroke: Some("#000000".into()), stroke_width: Some(7.0), shadow: true, ..base }
            }
            CaptionLook::Boxed => TextStyle {
                background: Some("#000000B3".into()),
                padding: Some(18.0),
                radius: Some(14.0),
                ..base
            },
            CaptionLook::Brand => TextStyle {
                background: Some("brand.primary".into()),
                colour: Some("brand.background".into()),
                padding: Some(18.0),
                radius: Some(14.0),
                ..base
            },
        };
        (rect, style)
    }
}

fn parse_time(s: &str) -> Option<i64> {
    // 00:01:02,345 or 01:02.345 or 00:01:02.345
    let s = s.trim().replace(',', ".");
    let (hms, ms) = s.split_once('.').unwrap_or((&s, "0"));
    if !(1..=3).contains(&ms.len()) || !ms.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let parts: Vec<i64> = hms.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    let (h, m, sec) = match parts.as_slice() {
        [h, m, s] => (*h, *m, *s),
        [m, s] => (0, *m, *s),
        _ => return None,
    };
    if !(0..=999).contains(&h) || !(0..60).contains(&m) || !(0..60).contains(&sec) {
        return None;
    }
    let ms: i64 = format!("{ms:0<3}").parse().ok()?;
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

/// Read SRT or WebVTT. Styling tags are dropped; line breaks kept.
pub fn parse(text: &str) -> Result<Vec<Cue>> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let malformed =
        || Error::invalid("Check each caption’s start, end and text. Leave a blank line between captions.");
    let mut cues = Vec::new();
    let mut input = text.lines();
    while let Some(first) = input.next() {
        if first.trim().is_empty() {
            continue;
        }
        let mut lines = vec![first];
        lines.extend(input.by_ref().take_while(|l| !l.trim().is_empty()));
        let meta = matches!(first.split_whitespace().next(), Some("WEBVTT" | "NOTE" | "STYLE" | "REGION"));
        if meta && !lines.iter().any(|l| l.contains("-->")) {
            continue;
        }
        let ti = usize::from(!first.contains("-->"));
        let (a, b) = lines.get(ti).and_then(|l| l.split_once("-->")).ok_or_else(malformed)?;
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start_ms), Some(end_ms)) = (parse_time(a), parse_time(b)) else {
            return Err(Error::invalid(format!("Cannot read the time \"{}\".", lines[ti].trim())));
        };
        let body = lines[ti + 1..].join("\n");
        let clean = strip_tags(&body).replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
        if end_ms <= start_ms || clean.trim().is_empty() || body.contains("-->") || body.contains('\0') {
            return Err(malformed());
        }
        cues.push(Cue { start_ms, end_ms, text: clean });
    }
    if cues.is_empty() {
        return Err(
            Error::invalid("No captions were found in that file.").recovery("Use an SRT or WebVTT file.")
        );
    }
    cues.sort_by_key(|c| c.start_ms);
    Ok(cues)
}
fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    // Keep literal comparisons (including a trailing "<") in plain SRT.
    // Only remove recognised formatting, voice, class and timing tags.
    for part in s.split_inclusive('>') {
        if let Some((prefix, tag)) = part.strip_suffix('>').and_then(|p| p.rsplit_once('<')) {
            let name = tag.trim_start_matches('/').split([' ', '.', '\t']).next().unwrap_or("");
            if matches!(
                name.to_ascii_lowercase().as_str(),
                "b" | "i" | "u" | "c" | "v" | "font" | "ruby" | "rt" | "lang"
            ) || parse_time(tag).is_some()
            {
                out.push_str(prefix);
                continue;
            }
        }
        out.push_str(part);
    }
    out
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn stamp(ms: i64, sep: char) -> String {
    let ms = ms.max(0);
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}
pub fn to_srt(cues: &[Cue]) -> String {
    cues.iter()
        .enumerate()
        .map(|(i, c)| {
            format!(
                "{}\n{} --> {}\n{}\n",
                i + 1,
                stamp(c.start_ms, ','),
                stamp(c.end_ms, ','),
                escaped(&c.text)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn to_vtt(cues: &[Cue]) -> String {
    let body: Vec<String> = cues
        .iter()
        .map(|c| format!("{} --> {}\n{}\n", stamp(c.start_ms, '.'), stamp(c.end_ms, '.'), escaped(&c.text)))
        .collect();
    format!("WEBVTT\n\n{}", body.join("\n"))
}

/// Split long cues so each shows at most `max_chars` characters, sharing time by length.
pub fn rebalance(cues: &[Cue], max_chars: usize) -> Vec<Cue> {
    let mut out = Vec::new();
    for c in cues {
        if c.text.chars().count() <= max_chars {
            out.push(c.clone());
            continue;
        }
        let words: Vec<&str> = c.text.split_whitespace().collect();
        let mut chunks: Vec<String> = Vec::new();
        let mut cur = String::new();
        for w in words {
            if !cur.is_empty() && cur.chars().count() + 1 + w.chars().count() > max_chars {
                chunks.push(std::mem::take(&mut cur));
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(w);
        }
        if !cur.is_empty() {
            chunks.push(cur);
        }
        let total: usize = chunks.iter().map(|s| s.chars().count()).sum::<usize>().max(1);
        let span = c.end_ms - c.start_ms;
        // Never invent a zero-length cue to satisfy a line-length preference.
        if span < chunks.len() as i64 {
            out.push(c.clone());
            continue;
        }
        let mut t = c.start_ms;
        for (i, ch) in chunks.iter().enumerate() {
            let end = if i + 1 == chunks.len() {
                c.end_ms
            } else {
                let share = (span as i128 * ch.chars().count() as i128 / total as i128) as i64;
                let remaining = (chunks.len() - i - 1) as i64;
                (t + share.max(1)).min(c.end_ms - remaining)
            };
            out.push(Cue { start_ms: t, end_ms: end, text: ch.clone() });
            t = end;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_and_vtt_round_trip() {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\nHello <i>there</i>\n\n2\n00:00:03,000 --> 00:00:04,000\nनमस्ते\n";
        let cues = parse(srt).unwrap();
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0], Cue { start_ms: 1000, end_ms: 2500, text: "Hello there".into() });
        assert_eq!(parse(&to_srt(&cues)).unwrap(), cues);
        assert_eq!(parse(&to_vtt(&cues)).unwrap(), cues);
        let vtt = "WEBVTT\n\n00:05.250 --> 00:06.000 align:start\nShort form\n";
        assert_eq!(parse(vtt).unwrap()[0].start_ms, 5250);
    }

    #[test]
    fn a_bad_block_cannot_silently_drop_half_the_captions() {
        let good = "00:00.100 --> 00:01.000\nनमस्ते\n";
        for wrong in [
            "00:01.1न --> 00:02.000\nbad",
            "9223372036854775807:00:00,000 --> 00:01:00,000\nbad",
            "00:04.000 --> 00:02.000\nbackwards",
            "00:01.000 --> 00:02.000\n",
            "00:02.000 --> 00:03.000\nA\n00:03.000 --> 00:04.000\nB",
            "2\nbroken timing\nother",
        ] {
            assert!(parse(&format!("{good}\n{wrong}")).is_err(), "{wrong}");
        }
        assert_eq!(strip_tags("x < y & y > z <v A>नमस्ते</v> < 5"), "x < y & y > z नमस्ते < 5");
        let original =
            vec![Cue { start_ms: 100, end_ms: 1000, text: "नमस्ते\nx < y & y > z".into() }];
        assert_eq!(parse(&to_srt(&original)).unwrap(), original);
        assert_eq!(parse(&to_vtt(&original)).unwrap(), original);
        assert_eq!(rebalance(&original, 42), original);
        assert_eq!(parse(&format!("{good} \t\n{good}")).unwrap().len(), 2);
    }

    #[test]
    fn rebalance_splits_long_lines() {
        let c =
            vec![Cue { start_ms: 0, end_ms: 4000, text: "one two three four five six seven eight".into() }];
        let r = rebalance(&c, 16);
        assert!(r.len() >= 3);
        assert_eq!(r.first().unwrap().start_ms, 0);
        assert_eq!(r.last().unwrap().end_ms, 4000);
        assert!(r.iter().all(|c| c.text.chars().count() <= 16));
    }
}
