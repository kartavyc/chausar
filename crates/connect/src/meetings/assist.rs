//! Drafts from one visit's captions, each paid for by an explicit owner request. `agents` owns
//! the model call, which gets no tools, saved notes or chat. Nothing here is kept or sent to the
//! meeting: an answer returns to the ordinary reviewed reply, a summary to the owner's private notes.
use super::{MeetingPhase, leaving, participant::Session, phase, session, transcript};
use crate::content_hash;
use chausar_kernel::{Code, Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const REPLY_CHARS: usize = 1000;
const TRANSCRIPT_BYTES: usize = 48 * 1024;

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingAi {
    provider: String,
    model: Option<String>,
    review: String,
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct MeetingAnswerRequest {
    id: String,
    ai_review: String,
    confirm_cost: bool,
    /// The reference of one caption line that names Chausar.
    line: Option<String>,
    /// Or a question the owner copied from the meeting.
    pasted: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum MeetingLanguage {
    En,
    Hi,
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct MeetingSummaryRequest {
    id: String,
    ai_review: String,
    confirm_cost: bool,
    language: MeetingLanguage,
}

/// What the provider counted. Missing figures were not reported, not zero.
#[derive(Deserialize, Serialize, JsonSchema)]
pub(super) struct MeetingUsage {
    tokens_in: Option<u64>,
    tokens_out: Option<u64>,
    cost_micros: Option<u64>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingAnswer {
    message: String,
    /// The participant review that `meetings.review_reply` expects.
    participant: String,
    usage: MeetingUsage,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingSummary {
    text: String,
    incomplete: bool,
    usage: MeetingUsage,
}

/// The usual AI, named before any meeting words leave, bound to this visit and account.
struct Chosen {
    ai: Value,
    review: String,
}

async fn choose(c: &Ctx, s: &Session) -> Result<Chosen> {
    let ai = c.call("agents.temporary_ai", json!({})).await?;
    let review = content_hash(&json!([s.review, ai["review"]]));
    Ok(Chosen { ai, review })
}

async fn approved(c: &Ctx, s: &Session, review: &str, confirm_cost: bool) -> Result<Chosen> {
    if !confirm_cost {
        return Err(Error::new(Code::Denied, "Approve the AI charges for this draft."));
    }
    let chosen = choose(c, s).await?;
    if chosen.review != review {
        return Err(Error::conflict("The AI or meeting account changed. Review it again."));
    }
    Ok(chosen)
}

pub(super) async fn review(c: &Ctx, id: &str) -> Result<MeetingAi> {
    let chosen = choose(c, &session(c, id)?).await?;
    let provider = chosen.ai["provider"].as_str().ok_or_else(unusable)?.to_owned();
    let model = chosen.ai["model"].as_str().map(str::to_owned);
    Ok(MeetingAi { provider, model, review: chosen.review })
}

// The visit and its account must be as they were when the words left.
fn unchanged(c: &Ctx, id: &str, before: &Session, live: bool) -> Result<()> {
    let now = session(c, id)?;
    if now.review != before.review || live && (now.terminal.is_some() || leaving(c, id)?) {
        return Err(Error::conflict("The meeting changed. The draft was discarded."));
    }
    Ok(())
}

async fn sample(
    c: &Ctx,
    chosen: Chosen,
    instructions: String,
    outside: Value,
) -> Result<(String, MeetingUsage)> {
    let out = c
        .call(
            "agents.temporary_draft",
            json!({"review":chosen.ai["review"],"instructions":instructions,"outside":outside}),
        )
        .await?;
    let text = out["text"].as_str().ok_or_else(unusable)?.to_owned();
    Ok((text, serde_json::from_value(out).map_err(|_| unusable())?))
}

fn unusable() -> Error {
    Error::unavailable("The AI did not return a usable draft.")
}

// Meet chat takes one line. Code, not the model, keeps it within what a reply allows.
fn one_line(text: &str) -> Result<String> {
    let clean: String =
        text.chars().filter(|c| !matches!(c, '<' | '>') && (!c.is_control() || c.is_whitespace())).collect();
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err(unusable());
    }
    if line.chars().count() <= REPLY_CHARS {
        return Ok(line);
    }
    let cut: String = line.chars().take(REPLY_CHARS - 1).collect();
    Ok(format!("{}…", cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head)))
}

fn spoken(line: &transcript::MeetingLine) -> String {
    let name = line.name.clone().unwrap_or_else(|| format!("Speaker {}", line.participant_id));
    format!("{name}: {}", line.text)
}

// The question and a little around it, all from one recording of this visit.
async fn heard(s: &Session, bot: &Value, reference: &str) -> Result<(String, String)> {
    let lines = transcript::fetch(&s.api, bot, &s.review).await?.lines;
    let at = lines.iter().position(|l| l.ask.as_deref() == Some(reference)).ok_or_else(|| {
        Error::conflict("That question is not in this meeting’s captions. Refresh the transcript.")
    })?;
    let recording = lines[at].recording;
    let nearby = lines[at.saturating_sub(6)..lines.len().min(at + 4)]
        .iter()
        .filter(|l| l.recording == recording)
        .map(spoken)
        .collect::<Vec<_>>()
        .join("\n");
    Ok((nearby, spoken(&lines[at])))
}

pub(super) async fn answer(c: &Ctx, i: MeetingAnswerRequest) -> Result<MeetingAnswer> {
    let s = session(c, &i.id)?;
    let chosen = approved(c, &s, &i.ai_review, i.confirm_cost).await?;
    let pasted = i.pasted.as_deref().map(str::trim);
    if i.line.is_some() == pasted.is_some()
        || pasted.is_some_and(|q| q.is_empty() || q.chars().count() > 2000)
    {
        return Err(Error::invalid("Choose one question, up to 2,000 characters."));
    }
    // A reply needs a participant who is in the call now.
    let bot = s.read(c, &i.id).await?;
    if !matches!(phase(&bot), MeetingPhase::InCall | MeetingPhase::Recording) || leaving(c, &i.id)? {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Chausar can draft a reply only while it is in the call.",
        ));
    }
    let outside = match (&i.line, pasted) {
        (Some(reference), _) => {
            let (nearby, question) = heard(&s, &bot, reference).await?;
            json!([{"source":"meeting captions","text":nearby},{"source":"question to answer","text":question}])
        }
        (None, Some(question)) => json!([{"source":"question to answer","text":question}]),
        (None, None) => return Err(unusable()),
    };
    let instructions = "Draft one short chat reply to the question put to Chausar in an online meeting. \
        The owner will check and edit it before anyone sees it. Reply in the question's language, \
        in plain text on one line. Never invent facts, figures, dates or promises. If the captions do \
        not answer it, say that you will check."
        .to_string();
    // Status and captions can take a while. Confirm the same visit before paying.
    unchanged(c, &i.id, &s, true)?;
    let (text, usage) = sample(c, chosen, instructions, outside).await?;
    unchanged(c, &i.id, &s, true)?;
    Ok(MeetingAnswer { message: one_line(&text)?, participant: s.review, usage })
}

pub(super) async fn summarize(c: &Ctx, i: MeetingSummaryRequest) -> Result<MeetingSummary> {
    let s = session(c, &i.id)?;
    let chosen = approved(c, &s, &i.ai_review, i.confirm_cost).await?;
    let bot = s.read(c, &i.id).await?;
    if !phase(&bot).ended() {
        return Err(Error::new(Code::NotAllowedNow, "Summarize after Chausar has left the meeting."));
    }
    let transcript = transcript::fetch(&s.api, &bot, &s.review).await?;
    let mut incomplete = transcript.incomplete;
    let mut words = String::new();
    for line in &transcript.lines {
        let line = spoken(line);
        if words.len() + line.len() + 1 > TRANSCRIPT_BYTES {
            incomplete = true;
            break;
        }
        words += &line;
        words.push('\n');
    }
    if words.is_empty() {
        return Err(Error::new(Code::NotAllowedNow, "There is no speech to summarize."));
    }
    let language = match i.language {
        MeetingLanguage::En => "English",
        MeetingLanguage::Hi => "Hindi",
    };
    let instructions = format!(
        "Summarize one meeting for the owner's private notes, in {language}. Use short plain lines: \
         main points, decisions, open questions and who said they would do what. Use only these \
         captions. Never invent facts or decisions.{}",
        if incomplete { " The captions are only part of the meeting, so say so." } else { "" }
    );
    let outside = json!([{"source":"meeting captions","text":words}]);
    unchanged(c, &i.id, &s, false)?;
    let (text, usage) = sample(c, chosen, instructions, outside).await?;
    unchanged(c, &i.id, &s, false)?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 8000 {
        return Err(unusable());
    }
    Ok(MeetingSummary { text: text.into(), incomplete, usage })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_is_always_a_sendable_single_line() {
        assert_eq!(one_line(" Yes,\n<b>Tuesday</b>.\u{7} ").unwrap(), "Yes, bTuesday/b.");
        assert!(one_line(" \n<> ").is_err());
        let long = one_line(&"planet ".repeat(400)).unwrap();
        assert!(long.chars().count() <= REPLY_CHARS && long.ends_with("planet…"));
    }
}
