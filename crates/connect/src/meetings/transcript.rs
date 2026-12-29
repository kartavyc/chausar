//! Outside words are never persisted. They reach a model only through the owner's explicit
//! draft request in `assist`.
use super::{
    live, owner,
    participant::{Session, session_at},
    recall::Api,
    streaming,
};
use crate::content_hash;
use chausar_kernel::{Code, Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum MeetingCaptions {
    Pending,
    Unavailable,
    Ready,
}

fn recordings(bot: &Value) -> &[Value] {
    bot["recordings"].as_array().map_or(&[], Vec::as_slice)
}

fn media(record: &Value) -> &Value {
    &record["media_shortcuts"]["transcript"]
}

fn link(record: &Value) -> Option<&str> {
    let transcript = media(record);
    if let Some(status) = transcript["status"]["code"].as_str()
        && status != "done"
    {
        return None;
    }
    transcript["data"]["download_url"].as_str().filter(|s| !s.is_empty())
}

// Signed URLs can rotate while the recording, transcript and its contents stay the same.
pub(super) fn recording_context(bot: &Value) -> Vec<Value> {
    recordings(bot)
        .iter()
        .map(|record| {
            let transcript = media(record);
            json!([record["id"], transcript["id"], transcript["status"]["code"], link(record).is_some()])
        })
        .collect()
}

pub(super) fn fingerprint(bot: &Value, transcript: &MeetingTranscript) -> String {
    content_hash(&json!([recording_context(bot), transcript]))
}

pub(super) fn captions(bot: &Value, finished: bool) -> MeetingCaptions {
    let records = recordings(bot);
    if records.iter().any(|r| link(r).is_some()) {
        MeetingCaptions::Ready
    } else if records
        .iter()
        .any(|r| matches!(media(r)["status"]["code"].as_str(), Some("failed" | "deleted")))
        || finished && records.iter().all(|r| media(r).is_null())
    {
        MeetingCaptions::Unavailable
    } else {
        MeetingCaptions::Pending
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingLine {
    pub recording: usize,
    /// Public meeting chat, never part of a downloaded transcript.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chat: bool,
    pub participant_id: i64,
    pub name: Option<String>,
    pub(super) seconds: Option<u64>,
    pub text: String,
    /// Set when this line names Chausar. It identifies the line within this visit only.
    pub ask: Option<String>,
    /// Streaming lines expire after this many milliseconds at snapshot time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_for_ms: Option<u64>,
    #[serde(skip)]
    pub milliseconds: Option<u64>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingTranscript {
    pub lines: Vec<MeetingLine>,
    pub incomplete: bool,
    /// Present only when the caller requested a guarded live view.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<MeetingCaptions>,
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct MeetingTranscriptRequest {
    id: String,
    /// Only return live captions for this verified participant.
    live_review: Option<String>,
}

pub(super) fn empty_live(state: MeetingCaptions) -> MeetingTranscript {
    MeetingTranscript { lines: Vec::new(), incomplete: false, live: Some(state) }
}

pub(super) fn stored_caption_review(streaming: bool) -> Result<()> {
    if streaming {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Streaming captions are available only during the meeting.",
        ));
    }
    Ok(())
}

// A summary must meet the same access checks as opening the transcript. Bind the review to
// this workspace revision so a hold followed by a restore cannot revive an earlier approval.
pub(super) fn authorized(c: &Ctx, id: &str) -> Result<(Session, i64)> {
    let workspace = owner(c)?;
    if c.cancel.is_cancelled() || c.k.stopping().is_cancelled() {
        return Err(Error::new(Code::Cancelled, "Stopped."));
    }
    c.read(|db| {
        let s = session_at(c, db, workspace, id)?;
        stored_caption_review(s.live_captions)?;
        check_consent(s.consented)?;
        let revision = streaming::workspace_revision(db, workspace)?.ok_or_else(live::changed)?;
        Ok((s, revision))
    })
}

pub(super) fn recheck(c: &Ctx, id: &str, review: &str, revision: i64) -> Result<()> {
    let (current, current_revision) = authorized(c, id)?;
    if current.review != review {
        return Err(Error::conflict("Reconnect the original Recall.ai account to check this meeting."));
    }
    if current_revision != revision {
        return Err(live::changed());
    }
    Ok(())
}

pub(super) async fn review(c: &Ctx, i: MeetingTranscriptRequest) -> Result<MeetingTranscript> {
    if let Some(review) = i.live_review {
        return live::snapshot(c, &i.id, &review).await;
    }
    let (s, revision) = authorized(c, &i.id)?;
    let check = || recheck(c, &i.id, &s.review, revision);
    let data = s.read(c, &i.id).await?;
    let words = fetch_guarded(&s.api, &data, &s.review, check).await?;
    check()?;
    Ok(words)
}

fn check_consent(consented: bool) -> Result<()> {
    if !consented {
        return Err(Error::new(
            Code::Denied,
            "Get everyone’s permission and approve Recall.ai charges for this meeting.",
        ));
    }
    Ok(())
}

// Code decides who is addressed: the name as a whole word, in either script.
fn addressed(speaker: Option<&str>, text: &str) -> bool {
    !speaker.is_some_and(|name| name.starts_with("Chausar ("))
        && text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| word == "chausar" || word == "चौसर")
}

fn unreadable() -> Error {
    Error::unavailable("Recall.ai returned a transcript that could not be read.")
}

pub(super) async fn fetch(api: &Api, bot: &Value, visit: &str) -> Result<MeetingTranscript> {
    fetch_guarded(api, bot, visit, || Ok(())).await
}

pub(super) async fn fetch_guarded(
    api: &Api,
    bot: &Value,
    visit: &str,
    check: impl Fn() -> Result<()>,
) -> Result<MeetingTranscript> {
    let records = recordings(bot);
    let links: Vec<_> = records.iter().enumerate().filter_map(|(i, r)| link(r).map(|u| (i, u))).collect();
    if links.is_empty() {
        check()?;
        return Err(Error::new(Code::NotAllowedNow, "There is no transcript to review yet."));
    }
    let mut lines = vec![];
    let mut remaining = 2 * 1024 * 1024;
    let incomplete = links.len() != records.len() || links.len() > 8;
    for (index, url) in links.into_iter().take(8) {
        check()?;
        let data = api.download(url).await?;
        let record = &records[index];
        let recording = record["id"].as_str().map_or_else(|| json!(index), |id| json!(id));
        let mut timed = HashSet::new();
        for (position, segment) in data.as_array().ok_or_else(unreadable)?.iter().enumerate() {
            let words = segment["words"].as_array().ok_or_else(unreadable)?;
            let text = words
                .iter()
                .map(|w| w["text"].as_str().ok_or_else(unreadable))
                .collect::<Result<Vec<_>>>()?
                .join(" ");
            if text.trim().is_empty() {
                continue;
            }
            let speaker = &segment["participant"];
            let name = speaker["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
            let bytes = name.as_ref().map_or(0, String::len) + text.len();
            let participant_id = speaker["id"].as_i64().ok_or_else(unreadable)?;
            let milliseconds = words[0]["start_timestamp"]["relative"]
                .as_f64()
                .filter(|s| *s >= 0.0 && *s < 86400.0)
                .map(|s| (s * 1000.0) as u64);
            // Timing identifies repeat deliveries while keeping a later repeat of the same words.
            let position = if let Some(ms) = milliseconds {
                if !timed.insert((participant_id, ms, text.clone())) {
                    continue;
                }
                json!(["time", ms])
            } else {
                json!(["position", position])
            };
            if bytes > remaining || lines.len() == 10000 {
                return Ok(MeetingTranscript { lines, incomplete: true, live: None });
            }
            remaining -= bytes;
            let seconds = milliseconds.map(|ms| ms / 1000);
            let ask = addressed(name.as_deref(), &text).then(|| {
                content_hash(&json!([visit, recording, media(record)["id"], position, participant_id, text]))
            });
            lines.push(MeetingLine {
                recording: index + 1,
                chat: false,
                participant_id,
                name,
                seconds,
                text,
                ask,
                milliseconds,
                valid_for_ms: None,
            });
        }
    }
    Ok(MeetingTranscript { lines, incomplete, live: None })
}

#[cfg(test)]
mod tests {
    use super::addressed;

    #[test]
    fn only_the_name_as_a_word_addresses_chausar() {
        for text in ["Chausar, when do they arrive?", "और चौसर?", "What about CHAUSAR's notes"] {
            assert!(addressed(Some("Ira"), text), "{text}");
        }
        for text in ["When do they arrive?", "Chausarland opens today", "चौसरिया जी आए हैं"]
        {
            assert!(!addressed(None, text), "{text}");
        }
        assert!(!addressed(Some("Chausar (taking notes)"), "Chausar here"));
    }
}
