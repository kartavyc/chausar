//! The owner's side of voice notes: the yes for one bot, the kept original, and another try.

use super::{DECODE, FILE, HEAR, account, allowed, changed, enqueue, load, original, setting_key};
use crate::connection::{self, Connection};
use crate::inbox::{self, ingest};
use base64::{Engine, engine::general_purpose::STANDARD};
use chausar_kernel::rusqlite::Connection as Db;
use chausar_kernel::{ById, Code, Ctx, DONE, Done, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Deserialize, JsonSchema)]
struct VoiceNotesAccount {
    connection_id: String,
}
#[derive(Deserialize, JsonSchema)]
struct VoiceNotesSet {
    connection_id: String,
    /// Keep each voice note sent to this bot and write it down on this computer.
    write_down: bool,
}
#[derive(Serialize, JsonSchema)]
struct VoiceNotes {
    write_down: bool,
    /// Whether this engine can turn a voice note into audio its recognizer takes.
    can_convert: bool,
    /// Whether this engine has a recognizer of its own. `voice.local_status` says if it is ready.
    can_write_down: bool,
}
#[derive(Serialize, JsonSchema)]
struct VoiceNoteFile {
    name: String,
    mime: String,
    base64: String,
}

fn telegram_account(db: &Db, ws: &str, id: &str) -> Result<Connection> {
    let c = connection::get(db, ws, id)?;
    if c.connector != "telegram" || !connection::works(&c) || c.orphaned {
        return Err(Error::invalid("Voice notes can only be written down for a connected Telegram bot."));
    }
    Ok(c)
}

fn view(ctx: &Ctx, write_down: bool) -> VoiceNotes {
    VoiceNotes {
        write_down,
        can_convert: ctx.k.ops().get(DECODE).is_some(),
        can_write_down: ctx.k.ops().get(HEAR).is_some(),
    }
}

fn set(ctx: &Ctx, i: VoiceNotesSet) -> Result<VoiceNotes> {
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        // Taking the yes back works for an account in any state.
        let value = match i.write_down {
            true => json!(ingest::source(&telegram_account(tx, &ws, &i.connection_id)?)),
            false => {
                connection::get(tx, &ws, &i.connection_id)?;
                Value::Null
            }
        };
        chausar_kernel::base::set_setting(tx, &setting_key(&ws, &i.connection_id), &value)
    })?;
    Ok(view(ctx, i.write_down))
}

fn original_file(ctx: &Ctx, i: ById) -> Result<VoiceNoteFile> {
    let ws = ctx.workspace()?;
    let m = ctx.read(|db| inbox::message(db, ws, &i.id))?;
    let bytes = m.meta["voice_note"]["sha256"].as_str().and_then(|sha| original(&ctx.k, &m.id, sha));
    let (Some(bytes), Some(a)) = (bytes, m.attachments.first()) else {
        return Err(Error::new(Code::NotFound, "This voice note's file is not on this computer."));
    };
    Ok(VoiceNoteFile { name: FILE.into(), mime: a.mime.clone(), base64: STANDARD.encode(bytes) })
}

fn retry(ctx: &Ctx, i: ById) -> Result<Done> {
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        let m = inbox::message(tx, &ws, &i.id)?;
        if m.meta["voice_note"]["state"] == "waiting" {
            return Ok(DONE);
        }
        if m.meta["voice_note"]["state"] != "file_only" {
            return Err(Error::new(Code::NotAllowedNow, "This voice note cannot be written down again."));
        }
        tx.execute(
            "UPDATE inbox_messages SET meta=json_set(meta,'$.voice_note.state','waiting') WHERE id=?",
            [&m.id],
        )?;
        let may = match load(tx, &ws, &m.id)? {
            Some(note) => account(tx, &note)?.is_some(),
            None => false,
        };
        if !may {
            // The refusal undoes the change above with the rest of the write.
            return Err(Error::new(
                Code::NotAllowedNow,
                "Writing down voice notes is off for the account that received this one.",
            ));
        }
        enqueue(tx, &ws, &m.id)?;
        changed(tx, &ws, &m.id, &m.thread_id, "waiting")?;
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("inbox.voice_notes", "Check voice note writing").ui_only().owner_only(),
        |c: Ctx, i: VoiceNotesAccount| async move {
            let ws = c.workspace()?;
            let on = c.read(|db| allowed(db, &connection::get(db, ws, &i.connection_id)?))?;
            Ok::<_, Error>(view(&c, on))
        },
    );
    s.ops.add(
        Op::write("inbox.voice_notes_set", "Choose whether voice notes are written down")
            .ui_only()
            .owner_only()
            .describe("Keep the voice notes sent to one Telegram bot and write them down on this computer. The audio is sent nowhere else."),
        |c: Ctx, i: VoiceNotesSet| async move { set(&c, i) },
    );
    s.ops.add(
        Op::read("inbox.voice_note_audio", "Open a voice note").ui_only().owner_only(),
        |c: Ctx, i: ById| async move { original_file(&c, i) },
    );
    s.ops.add(
        Op::write("inbox.voice_note_retry", "Write a voice note down again").ui_only().owner_only(),
        |c: Ctx, i: ById| async move { retry(&c, i) },
    );
}
