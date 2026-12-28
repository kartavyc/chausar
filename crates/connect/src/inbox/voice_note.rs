//! Incoming Telegram voice notes. With the owner's yes for that bot, the original is kept with the
//! message's attachments and written down on this computer. The file stays when writing fails.
//!
//! `inbox.received` waits for this, so whoever it wakes can read the words. The wait is bounded:
//! at most three tries, each within a time budget, then the message goes on as a file.
//!
//! This module decodes no audio itself. `voice.decode_local {audio}` turns the file into the WAV
//! that `voice.hear_local` takes, and without it the note stays a file.

mod ops;

use super::{Direction, ingest, pairing, rules};
use crate::adapters::telegram::{self, VOICE_FACT};
use crate::connection::{self, Connection};
use crate::connector::Inbound;
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::rusqlite::{Connection as Db, OptionalExtension, params};
use chausar_kernel::{
    Code, Ctx, Error, JobCtx, JobHandler, Kernel, NewEvent, NewJob, Outcome, Result, Setup, Tx,
};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

const JOB: &str = "inbox.voice_note";
/// The original, among the message's attachments, encoded as the others there are.
const FILE: &str = "voice-note.ogg";
const DECODE: &str = "voice.decode_local";
const HEAR: &str = "voice.hear_local";
const TRIES: u32 = 3;
/// Seconds for one try: fetching, converting and writing down.
const BUDGET: u64 = 45;
/// The longest recording the recognizer on this computer takes.
const LONGEST: u64 = 120;
const MOST_HEARD: usize = 5 * 1024 * 1024;
const MOST_WORDS: usize = 8000;

// ---------- The owner's yes ----------

fn setting_key(ws: &str, connection_id: &str) -> String {
    format!("inbox.voice_notes.{ws}.{connection_id}")
}

/// The yes is for one bot: the same connection signed in as another needs it again.
pub(super) fn allowed(db: &Db, c: &Connection) -> Result<bool> {
    if c.connector != "telegram" || !connection::works(c) || c.orphaned {
        return Ok(false);
    }
    let yes = chausar_kernel::base::setting(db, &setting_key(&c.workspace_id, &c.id))?;
    Ok(yes.as_ref().and_then(Value::as_str) == Some(ingest::source(c).as_str()))
}

// ---------- Filing ----------

/// Called while filing a message the poll itself read. True when a job now takes over telling
/// everyone that it arrived.
pub(super) fn begin(
    tx: &Tx,
    c: &Connection,
    it: &Inbound,
    message_id: &str,
    thread_id: &str,
    opted_out: bool,
) -> Result<bool> {
    let Some(seconds) = it.meta[VOICE_FACT]["seconds"].as_u64() else { return Ok(false) };
    if !it.attachments.first().is_some_and(|a| a.reference.is_some()) || !allowed(tx, c)? {
        return Ok(false);
    }
    let note = json!({
        "state": "waiting", "account": ingest::source(c), "seconds": seconds,
        "announce": true, "opted_out": opted_out,
    });
    tx.execute(
        "UPDATE inbox_messages SET meta=json_set(meta,'$.voice_note',json(?)) WHERE id=?",
        params![note.to_string(), message_id],
    )?;
    enqueue(tx, &c.workspace_id, message_id)?;
    changed(tx, &c.workspace_id, message_id, thread_id, "waiting")?;
    Ok(true)
}

fn enqueue(tx: &Tx, ws: &str, message_id: &str) -> Result<()> {
    // Queued only as the note turns to `waiting`, which is what keeps it from being queued twice.
    // One at a time in a workspace: the recognizer is heavy, and notes keep the order they came in.
    tx.enqueue(
        NewJob::new(ws, JOB, json!({ "message_id": message_id }))
            .lane(format!("voice_note:{ws}"))
            .attempts(TRIES),
    )?;
    Ok(())
}

/// So open screens read the message again.
fn changed(tx: &Tx, ws: &str, message_id: &str, thread_id: &str, state: &str) -> Result<()> {
    tx.emit(NewEvent::new(
        ws,
        "inbox",
        "voice_note",
        thread_id,
        json!({ "thread_id": thread_id, "message_id": message_id, "state": state }),
    ))?;
    Ok(())
}

// ---------- The job ----------

/// One waiting note, as the records have it now.
struct Note {
    ws: String,
    message_id: String,
    thread_id: String,
    account: String,
    person_id: String,
    address: String,
    reference: String,
    seconds: u64,
    budget: u64,
}

/// `None` once the message is gone or its note is settled.
fn load(db: &Db, ws: &str, message_id: &str) -> Result<Option<Note>> {
    let m = match super::message(db, ws, message_id) {
        Ok(m) => m,
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let state = &m.meta["voice_note"];
    if m.direction != Direction::In || state["state"] != "waiting" {
        return Ok(None);
    }
    let sender: Option<(String, String)> = db
        .query_row(
            "SELECT person_id, address FROM inbox_identities WHERE id=? AND workspace_id=?",
            params![m.identity_id, ws],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((person_id, address)) = sender else { return Ok(None) };
    let thread = super::thread(db, ws, &m.thread_id)?;
    let budget = thread
        .connection_id
        .as_deref()
        .and_then(|id| connection::get(db, ws, id).ok())
        .and_then(|c| c.config["voice_note_seconds"].as_u64())
        .map_or(BUDGET, |s| s.clamp(1, BUDGET));
    Ok(Some(Note {
        ws: ws.into(),
        message_id: m.id.clone(),
        thread_id: m.thread_id.clone(),
        account: state["account"].as_str().unwrap_or_default().into(),
        person_id,
        address,
        reference: m.attachments.first().and_then(|a| a.reference.clone()).unwrap_or_default(),
        seconds: state["seconds"].as_u64().unwrap_or(0),
        budget,
    }))
}

/// The account that received it, while the yes still stands and the sender is not held.
fn account(db: &Db, note: &Note) -> Result<Option<Connection>> {
    let thread = super::thread(db, &note.ws, &note.thread_id)?;
    let Some(id) = thread.connection_id else { return Ok(None) };
    let c = match connection::get(db, &note.ws, &id) {
        Ok(c) => c,
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let may = allowed(db, &c)? && ingest::source(&c) == note.account && !ingest::is_held(db, &note.person_id);
    Ok(may.then_some(c))
}

enum Heard {
    Words(String),
    /// It stays a file: a short code for why, and what the failing step said.
    File(&'static str, Option<String>),
}

fn file(why: &'static str) -> Result<Heard> {
    Ok(Heard::File(why, None))
}

fn folder(k: &Kernel, message_id: &str) -> PathBuf {
    k.home().root().join(format!("inbox/{message_id}"))
}

/// The bytes of the original, when they are still what was saved.
fn original(k: &Kernel, message_id: &str, sha256: &str) -> Option<Vec<u8>> {
    let text = std::fs::read_to_string(folder(k, message_id).join(FILE)).ok()?;
    let bytes = STANDARD.decode(text).ok()?;
    (hex::encode(Sha256::digest(&bytes)) == sha256).then_some(bytes)
}

fn saved_hash(db: &Db, note: &Note) -> Result<Option<String>> {
    let m = super::message(db, &note.ws, &note.message_id)?;
    Ok(m.meta["voice_note"]["sha256"].as_str().map(str::to_string))
}

/// Keep the original, unless the message or the yes went while it was on its way.
fn keep(ctx: &Ctx, note: &Note, bytes: &[u8]) -> Result<bool> {
    let sha = hex::encode(Sha256::digest(bytes));
    ctx.write(|tx| {
        // Inside the write, so removing the conversation cannot cross it and leave a file behind.
        if load(tx, &note.ws, &note.message_id)?.is_none() || account(tx, note)?.is_none() {
            return Ok(false);
        }
        let dir = ctx.k.home().dir(&format!("inbox/{}", note.message_id))?;
        let staged = dir.join(".voice-note");
        std::fs::write(&staged, STANDARD.encode(bytes))?;
        std::fs::rename(&staged, dir.join(FILE))?;
        tx.execute(
            "UPDATE inbox_messages SET meta=json_set(meta,'$.voice_note.sha256',?,'$.voice_note.bytes',?) WHERE id=?",
            params![sha, bytes.len() as i64, note.message_id],
        )?;
        Ok(true)
    })
}

/// One try. The audio goes from Telegram to this computer and nowhere else.
async fn hear(ctx: &Ctx, note: &Note) -> Result<Heard> {
    let (row, sha) = ctx.read(|db| Ok((account(db, note)?, saved_hash(db, note)?)))?;
    let Some(row) = row else { return file("off") };
    let audio = match sha.and_then(|sha| original(&ctx.k, &note.message_id, &sha)) {
        Some(bytes) => bytes,
        None => {
            let conn = crate::poll::hub(ctx)?.conn(ctx, row)?;
            let Some(bytes) = telegram::download(&conn, &note.reference, crate::attach::MOST).await? else {
                return file("not_fetched");
            };
            if !keep(ctx, note, &bytes)? {
                return file("off");
            }
            bytes
        }
    };
    if note.seconds > LONGEST {
        return file("too_long");
    }
    if audio.len() > MOST_HEARD {
        return file("too_large");
    }
    if ctx.k.ops().get(HEAR).is_none() {
        return file("no_recognizer");
    }
    let mut wav = STANDARD.encode(&audio);
    if !(audio.starts_with(b"RIFF") && audio.get(8..12) == Some(b"WAVE".as_slice())) {
        if ctx.k.ops().get(DECODE).is_none() {
            return file("no_converter");
        }
        let out = ctx.call(DECODE, json!({ "audio": wav })).await?;
        let Some(converted) = out["audio"].as_str() else { return file("failed") };
        wav = converted.to_string();
    }
    // The yes may have been taken back while the file was on its way.
    if ctx.read(|db| account(db, note))?.is_none() {
        return file("off");
    }
    let out = ctx.call(HEAR, json!({ "audio": wav })).await?;
    // Only words this computer wrote, from a recording it did not keep a second copy of.
    if out["listen"] != "this_computer" || !out["kept_id"].is_null() {
        return file("failed");
    }
    match out["text"].as_str().map(str::trim) {
        Some(words) if !words.is_empty() => Ok(Heard::Words(words.chars().take(MOST_WORDS).collect())),
        _ => file("no_words"),
    }
}

/// A pairing code is never kept, however it arrived.
fn without_codes(words: String) -> String {
    let heard = Inbound { text: words, ..Default::default() };
    let (clean, found) = pairing::take_out(&heard);
    found.revoke();
    clean.text.clone()
}

/// Settle a waiting note, and say the message arrived if nobody has been told. Runs once: a note
/// that is settled or gone is left alone.
fn finish(tx: &Tx, ws: &str, message_id: &str, heard: Heard) -> Result<()> {
    let Some(note) = load(tx, ws, message_id)? else { return Ok(()) };
    let row = account(tx, &note)?;
    let m = super::message(tx, ws, message_id)?;
    let thread = super::thread(tx, ws, &note.thread_id)?;
    let mut state = m.meta["voice_note"].clone();
    let mut text = m.text.clone();
    let mut opted_out = state["opted_out"] == true;
    let mut stop = None;
    let written = match heard {
        Heard::Words(words) if row.is_some() => {
            let words = without_codes(words);
            text = if text.trim().is_empty() { words.clone() } else { format!("{text}\n\n{words}") };
            state["state"] = json!("written_down");
            state["by"] = json!("this_computer");
            state["at"] = json!(tx.now);
            if !thread.group_chat && rules::is_opt_out(&words) {
                stop = Some(words);
            }
            true
        }
        other => {
            let (why, problem) = match other {
                Heard::File(why, problem) => (why, problem),
                Heard::Words(_) => ("off", None),
            };
            state["state"] = json!("file_only");
            state["reason"] = json!(why);
            state["problem"] = json!(problem);
            false
        }
    };
    let announce = state["announce"] == true;
    state["announce"] = json!(false);
    tx.execute(
        "UPDATE inbox_messages SET text=?, meta=json_set(meta,'$.voice_note',json(?)) WHERE id=?",
        params![text, state.to_string(), message_id],
    )?;
    if let (Some(words), Some(c)) = (stop, &row) {
        let said = Inbound { from: note.address.clone(), text: words, ..Default::default() };
        opted_out |= ingest::record_opt_out(tx, c, &said, &note.person_id, message_id)?;
    }
    changed(tx, ws, message_id, &note.thread_id, state["state"].as_str().unwrap_or_default())?;
    if !announce {
        if written {
            tx.emit(NewEvent::new(
                ws,
                "inbox",
                "edited",
                &note.thread_id,
                json!({"thread_id": note.thread_id, "message_id": message_id, "channel": thread.channel, "untrusted": true}),
            ))?;
        }
        return Ok(());
    }
    if ingest::is_held(tx, &note.person_id) {
        tx.emit(NewEvent::new(
            ws,
            "inbox",
            "held",
            &note.thread_id,
            json!({
                "message_id": message_id, "thread_id": note.thread_id, "channel": thread.channel,
                "person_id": note.person_id, "why": "asked_to_be_forgotten",
            }),
        ))?;
        return Ok(());
    }
    // Group routing was fixed at arrival. A transcript must not wake a general workflow.
    if thread.group_chat {
        return Ok(());
    }
    // The same facts `ingest` gives for a message that needs no waiting.
    let route = super::routing::check(tx, &thread, None).ok();
    tx.emit(NewEvent::new(
        ws,
        "inbox",
        "received",
        &note.thread_id,
        json!({
            "message_id": message_id, "thread_id": note.thread_id, "channel": thread.channel,
            "person_id": note.person_id, "identity_id": m.identity_id,
            "connection_id": thread.connection_id, "reply_route": route, "has_files": !m.attachments.is_empty(),
            "from": note.address, "subject": m.subject,
            "external_id": m.external_id, "rfc_message_id": null,
            "in_reply_to": null, "references": null,
            "auto_submitted": null, "precedence": null, "x_autoreply": null,
            "folder_ids": null, "automatic": false,
            "delivery_failure": false,
            "group": thread.group_chat, "opted_out": opted_out, "untrusted": true,
            "preview": text.chars().take(200).collect::<String>(),
        }),
    ))?;
    Ok(())
}

#[derive(Deserialize)]
struct Payload {
    message_id: String,
}

struct WriteDown;
#[async_trait::async_trait]
impl JobHandler for WriteDown {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let p: Payload = job.payload()?;
        let ws = job.workspace()?.to_string();
        let Some(note) = job.read(|db| load(db, &ws, &p.message_id))? else { return Outcome::done() };
        let tried = tokio::select! {
            r = tokio::time::timeout(Duration::from_secs(note.budget), hear(&job, &note)) => {
                r.unwrap_or_else(|_| Err(Error::new(Code::Timeout, "Writing down the voice note took too long.")))
            }
            _ = job.cancel.cancelled() => return Err(Error::new(Code::Cancelled, "Stopped.")),
        };
        let heard = match tried {
            Ok(heard) => heard,
            Err(e) if e.code == Code::Cancelled => return Err(e),
            Err(e)
                if (e.code.is_transient() || e.code == Code::Internal)
                    && job.job.attempts < job.job.max_attempts =>
            {
                return Err(e);
            }
            Err(e) => Heard::File("failed", Some(e.message)),
        };
        job.write(|tx| finish(tx, &ws, &p.message_id, heard))?;
        Outcome::done()
    }

    /// Whatever went wrong, the message is not left unannounced.
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, _: &Error) {
        let (Some(ws), Some(id)) = (job.workspace_id.as_deref(), job.payload["message_id"].as_str()) else {
            return;
        };
        if let Err(e) = k.db().write(|tx| finish(tx, ws, id, Heard::File("failed", None))) {
            tracing::error!(job = %job.id, error = ?e, "could not settle a voice note");
        }
    }
}

pub(super) fn register(s: &mut Setup) {
    s.job(JOB, WriteDown);
    ops::register(s);
}
