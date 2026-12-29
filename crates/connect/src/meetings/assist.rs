//! Drafts from one visit's captions, each paid for by an explicit owner request. The owner reviews
//! the exact words and AI, and that review works once: the words are read again for the draft and
//! must be the same. `agents` owns the review and the model call, which gets no tools, saved notes or
//! chat. An answer returns to the ordinary reviewed reply, a summary to the owner's private notes.
use super::{
    MeetingPhase, departure, leaving, participant::Session, phase, reply, session, streaming, transcript,
};
use crate::content_hash;
use chausar_kernel::{Code, Ctx, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const REPLY_CHARS: usize = 1000;
const TRANSCRIPT_BYTES: usize = 48 * 1024;

/// The draft to review: one caption line, one pasted question or the summary.
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct MeetingAiRequest {
    id: String,
    line: Option<String>,
    pasted: Option<String>,
    /// The language of a summary.
    summary: Option<MeetingLanguage>,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct MeetingAi {
    provider: String,
    model: Option<String>,
    /// The meeting words this AI would receive.
    words: String,
    /// Works for one draft from exactly these words.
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

/// What one draft sends. It is built the same way for the review and the draft, never kept between.
struct Sends {
    about: String,
    instructions: String,
    outside: Value,
    words: String,
    incomplete: bool,
    answer_context: Option<reply::Context>,
}

impl Sends {
    fn request(&self) -> Value {
        json!({"about":self.about,"instructions":self.instructions,"outside":self.outside})
    }
}

fn pays(confirm_cost: bool) -> Result<()> {
    if confirm_cost {
        return Ok(());
    }
    Err(Error::new(Code::Denied, "Approve the AI charges for this draft."))
}

fn one_question() -> Error {
    Error::invalid("Choose one question, up to 2,000 characters.")
}

pub(super) async fn review(c: &Ctx, i: MeetingAiRequest) -> Result<MeetingAi> {
    let (s, sends, revision) = match &i.summary {
        None => {
            let s = session(c, &i.id)?;
            let sends = question(c, &s, &i.id, i.line.as_deref(), i.pasted.as_deref()).await?;
            (s, sends, None)
        }
        Some(language) if i.line.is_none() && i.pasted.is_none() => {
            let (s, revision) = transcript::authorized(c, &i.id)?;
            let sends = captions(c, &s, &i.id, language, revision).await?;
            (s, sends, Some(revision))
        }
        Some(_) => return Err(one_question()),
    };
    let ai = c.call("agents.temporary_ai", sends.request()).await;
    if let Some(revision) = revision {
        transcript::recheck(c, &i.id, &s.review, revision)?;
    } else {
        unchanged(c, &i.id, &s)?;
    }
    let ai = ai?;
    let text = |key: &str| ai[key].as_str().map(str::to_owned);
    Ok(MeetingAi {
        provider: text("provider").ok_or_else(unusable)?,
        model: text("model"),
        words: sends.words,
        review: text("review").ok_or_else(unusable)?,
    })
}

// The visit and its account must be as they were when the words left.
fn unchanged(c: &Ctx, id: &str, before: &Session) -> Result<()> {
    let now = session(c, id)?;
    if now.review != before.review || now.terminal.is_some() || leaving(c, id)? {
        return Err(Error::conflict("The meeting changed. The draft was discarded."));
    }
    Ok(())
}

async fn sample(c: &Ctx, review: &str, sends: &Sends) -> Result<(String, MeetingUsage)> {
    let out = c.call("agents.temporary_draft", json!({"review":review,"request":sends.request()})).await?;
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
fn heard(lines: &[transcript::MeetingLine], reference: &str) -> Result<(String, String)> {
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

async fn question(c: &Ctx, s: &Session, id: &str, line: Option<&str>, pasted: Option<&str>) -> Result<Sends> {
    let pasted = pasted.map(str::trim);
    if line.is_some() == pasted.is_some() || pasted.is_some_and(|q| q.is_empty() || q.chars().count() > 2000)
    {
        return Err(one_question());
    }
    // A reply needs a participant who is in the call now.
    let ws = c.workspace()?;
    let (leave_attempts, leaving) = c.read(|db| departure(db, ws, id))?;
    let bot = s.read(c, id).await?;
    if !matches!(phase(&bot), MeetingPhase::InCall | MeetingPhase::Recording) || leaving {
        return Err(Error::new(
            Code::NotAllowedNow,
            "Chausar can draft a reply only while it is in the call.",
        ));
    }
    let mut mention = None;
    let (words, outside, question_context, caption_context) = match (line, pasted) {
        (Some(reference), _) if s.live_captions => {
            let chat = streaming::mention(c, id, &s.review, reference)?;
            let question = spoken(&chat);
            let outside = json!([{"source":"public meeting chat","text":question}]);
            mention = Some(reference.to_owned());
            (question, outside, reference, None)
        }
        (Some(reference), _) => {
            let transcript = transcript::fetch(&s.api, &bot, &s.review).await?;
            let (nearby, question) = heard(&transcript.lines, reference)?;
            let captions = transcript::fingerprint(&bot, &transcript);
            let outside = json!([
                {"source":"meeting captions","text":nearby},
                {"source":"question to answer","text":question}
            ]);
            (nearby, outside, reference, Some(captions))
        }
        (None, Some(question)) => {
            (question.to_owned(), json!([{"source":"question to answer","text":question}]), question, None)
        }
        (None, None) => return Err(one_question()),
    };
    if c.read(|db| departure(db, ws, id))? != (leave_attempts, false) {
        return Err(Error::conflict("The meeting changed. The draft was discarded."));
    }
    let instructions = "Draft one short chat reply to the question put to Chausar in an online meeting. \
        The owner will check and edit it before anyone sees it. Reply in the question's language, \
        in plain text on one line. Never invent facts, figures, dates or promises. If the captions do \
        not answer it, say that you will check."
        .to_string();
    let context = reply::Context { status: reply::status_context(&bot), captions: caption_context, mention };
    let about =
        content_hash(&json!([s.review, context.status, leave_attempts, question_context, context.captions]));
    Ok(Sends { about, instructions, outside, words, incomplete: false, answer_context: Some(context) })
}

pub(super) async fn answer(
    c: &Ctx,
    replies: &reply::Reviews,
    i: MeetingAnswerRequest,
) -> Result<MeetingAnswer> {
    let s = session(c, &i.id)?;
    pays(i.confirm_cost)?;
    let sends = question(c, &s, &i.id, i.line.as_deref(), i.pasted.as_deref()).await?;
    // Status and captions can take a while. Confirm the same visit before paying.
    unchanged(c, &i.id, &s)?;
    let (text, usage) = sample(c, &i.ai_review, &sends).await?;
    unchanged(c, &i.id, &s)?;
    let current = question(c, &s, &i.id, i.line.as_deref(), i.pasted.as_deref()).await?;
    unchanged(c, &i.id, &s)?;
    if current.about != sends.about {
        return Err(Error::conflict("The meeting changed. The draft was discarded."));
    }
    let message = one_line(&text)?;
    if let Some(context) = sends.answer_context {
        replies.remember_answer(&s.review, &message, context)?;
    }
    Ok(MeetingAnswer { message, participant: s.review, usage })
}

async fn captions(
    c: &Ctx,
    s: &Session,
    id: &str,
    language: &MeetingLanguage,
    revision: i64,
) -> Result<Sends> {
    let bot = s.read(c, id).await?;
    if !phase(&bot).ended() {
        return Err(Error::new(Code::NotAllowedNow, "Summarize after Chausar has left the meeting."));
    }
    let check = || transcript::recheck(c, id, &s.review, revision);
    let transcript = transcript::fetch_guarded(&s.api, &bot, &s.review, check).await?;
    let about = content_hash(&json!([s.review, revision, transcript::fingerprint(&bot, &transcript)]));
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
    let language = match language {
        MeetingLanguage::En => "English",
        MeetingLanguage::Hi => "Hindi",
    };
    let instructions = format!(
        "Summarize one meeting for the owner's private notes, in {language}. Use short plain lines: \
         main points, decisions, open questions and agreed tasks. Include owners and deadlines only \
         when stated. Respect corrections and cancellations. A request alone is not a commitment. \
         Use only these captions. Never invent facts or decisions.{}",
        if incomplete { " The captions are only part of the meeting, so say so." } else { "" }
    );
    let outside = json!([{"source":"meeting captions","text":words}]);
    check()?;
    Ok(Sends { about, instructions, outside, words, incomplete, answer_context: None })
}

pub(super) async fn summarize(c: &Ctx, i: MeetingSummaryRequest) -> Result<MeetingSummary> {
    let (s, revision) = transcript::authorized(c, &i.id)?;
    pays(i.confirm_cost)?;
    let sends = captions(c, &s, &i.id, &i.language, revision).await?;
    let result = sample(c, &i.ai_review, &sends).await;
    transcript::recheck(c, &i.id, &s.review, revision)?;
    let (text, usage) = result?;
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 8000 {
        return Err(unusable());
    }
    Ok(MeetingSummary { text: text.into(), incomplete: sends.incomplete, usage })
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
