//! A live view reads only the consented visit's available Recall captions. It owns no saved words.
use super::{
    MeetingPhase, departure, owner,
    participant::{Session, session_at},
    phase, reply, streaming,
    transcript::{self, MeetingCaptions, MeetingTranscript},
};
use chausar_kernel::{Ctx, Error, Result};
use std::collections::HashSet;

const KEPT_LINES: usize = 80;
const KEPT_BYTES: usize = 48 * 1024;

fn changed() -> Error {
    Error::conflict("Check the participant again before viewing live captions.")
}

fn authorized(c: &Ctx, id: &str, review: &str) -> Result<(Session, u32)> {
    let ws = owner(c)?;
    c.read(|db| {
        let s = session_at(c, db, ws, id)?;
        let (attempt, leaving) = departure(db, ws, id)?;
        if s.review != review || !s.consented || s.terminal.is_some() || leaving || c.cancel.is_cancelled() {
            return Err(changed());
        }
        Ok((s, attempt))
    })
}

pub(super) async fn snapshot(c: &Ctx, id: &str, review: &str) -> Result<MeetingTranscript> {
    let (s, attempt) = authorized(c, id, review)?;
    if s.live_revoked {
        return Ok(transcript::empty_live(MeetingCaptions::Unavailable));
    }
    let bot = s.read(c, id).await?;
    if s.live_captions && matches!(phase(&bot), MeetingPhase::InCall | MeetingPhase::Recording) {
        return streaming::snapshot(c, id, review);
    }
    let state = match phase(&bot) {
        MeetingPhase::Recording => transcript::captions(&bot, false),
        MeetingPhase::InCall => MeetingCaptions::Pending,
        _ => return Err(changed()),
    };
    if authorized(c, id, review)?.1 != attempt {
        return Err(changed());
    }
    if !matches!(state, MeetingCaptions::Ready) {
        return Ok(MeetingTranscript { lines: Vec::new(), incomplete: false, live: Some(state) });
    }

    let mut words = transcript::fetch(&s.api, &bot, review).await?;
    bound(&mut words);
    // A slow signed download can finish after departure, denial, or replacement of the recording.
    if authorized(c, id, review)?.1 != attempt {
        return Err(changed());
    }
    let current = s.read(c, id).await?;
    let observed = phase(&current);
    if !matches!(observed, MeetingPhase::Recording | MeetingPhase::InCall)
        || authorized(c, id, review)?.1 != attempt
    {
        return Err(changed());
    }
    if observed != MeetingPhase::Recording || reply::status_context(&current) != reply::status_context(&bot) {
        return Ok(MeetingTranscript {
            lines: Vec::new(),
            incomplete: true,
            live: Some(MeetingCaptions::Pending),
        });
    }
    words.live = Some(MeetingCaptions::Ready);
    Ok(words)
}

fn bound(words: &mut MeetingTranscript) {
    words.lines.sort_by_key(|line| (line.recording, line.milliseconds));
    let mut seen = HashSet::new();
    let mut bytes = 0;
    let mut tail = Vec::new();
    for line in words.lines.drain(..).rev() {
        let line_bytes = line.text.len() + line.name.as_ref().map_or(0, String::len);
        if line_bytes > KEPT_BYTES {
            words.incomplete = true;
            continue;
        }
        // Without timing the provider gave us no way to distinguish identical repeated speech.
        if !seen.insert((line.recording, line.milliseconds, line.participant_id, line.text.clone())) {
            continue;
        }
        bytes += line_bytes;
        if tail.len() == KEPT_LINES || bytes > KEPT_BYTES {
            words.incomplete = true;
            break;
        }
        tail.push(line);
    }
    tail.reverse();
    words.lines = tail;
}

#[cfg(test)]
mod tests {
    use super::*;
    use transcript::MeetingLine;

    #[test]
    fn live_projection_keeps_a_recent_bounded_window() {
        let line = |ms, text| MeetingLine {
            recording: 1,
            participant_id: 7,
            name: None,
            seconds: Some(ms / 1000),
            text,
            ask: None,
            milliseconds: Some(ms),
        };
        let mut words = MeetingTranscript {
            lines: (0..90).rev().map(|i| line(i, "Ira".into())).collect(),
            incomplete: false,
            live: None,
        };
        bound(&mut words);
        assert_eq!(words.lines.len(), KEPT_LINES);
        assert_eq!(words.lines[0].milliseconds, Some(10));
        assert_eq!(words.lines.last().unwrap().milliseconds, Some(89));
        assert!(words.incomplete);

        words.lines =
            vec![line(1, "Earlier".into()), line(2, "Latest".into()), line(3, "x".repeat(KEPT_BYTES + 1))];
        words.incomplete = false;
        bound(&mut words);
        assert_eq!(words.lines.len(), 2);
        assert!(words.incomplete);
    }
}
