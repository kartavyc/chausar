//! Outside words are returned only to the owner's explicit review, never persisted or sent to a model.
use super::recall::Api;
use chausar_kernel::{Code, Error, Result};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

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
    recording: usize,
    participant_id: i64,
    name: Option<String>,
    seconds: Option<u64>,
    text: String,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingTranscript {
    lines: Vec<MeetingLine>,
    incomplete: bool,
}

fn unreadable() -> Error {
    Error::unavailable("Recall.ai returned a transcript that could not be read.")
}

pub(super) async fn fetch(api: &Api, bot: &Value) -> Result<MeetingTranscript> {
    let records = recordings(bot);
    let links: Vec<_> = records.iter().enumerate().filter_map(|(i, r)| link(r).map(|u| (i, u))).collect();
    if links.is_empty() {
        return Err(Error::new(Code::NotAllowedNow, "There is no transcript to review yet."));
    }
    let mut lines = vec![];
    let mut remaining = 2 * 1024 * 1024;
    let incomplete = links.len() != records.len() || links.len() > 8;
    for (index, url) in links.into_iter().take(8) {
        let data = api.download(url).await?;
        for segment in data.as_array().ok_or_else(unreadable)? {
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
            if bytes > remaining || lines.len() == 10000 {
                return Ok(MeetingTranscript { lines, incomplete: true });
            }
            remaining -= bytes;
            lines.push(MeetingLine {
                recording: index + 1,
                participant_id: speaker["id"].as_i64().ok_or_else(unreadable)?,
                name,
                seconds: words[0]["start_timestamp"]["relative"]
                    .as_f64()
                    .filter(|s| *s >= 0.0 && *s < 86400.0)
                    .map(|s| s as u64),
                text,
            });
        }
    }
    Ok(MeetingTranscript { lines, incomplete })
}
