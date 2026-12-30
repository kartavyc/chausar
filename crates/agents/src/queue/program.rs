//! A host program change is a temporary barrier, not a failed turn. Leave
//! messages in the normal editable queue and re-enter its scheduler on wake.
use super::{Conversation, QueuedMessage, agent, flow, speakers};
use chausar_kernel::{JobCtx, JobHandler, NewJob, Outcome, Result, Tx};
use chausar_providers::manage::{PROGRAM_READY, ProgramHold};
use rusqlite::Connection;
use serde_json::json;

pub(super) const JOB: &str = "agents.queue_after_program";
pub(super) struct Resume;

pub(super) fn hold(db: &Connection, chat: &Conversation, m: &QueuedMessage) -> Result<Option<ProgramHold>> {
    let Some(hold) = ProgramHold::read(db)? else { return Ok(None) };
    Ok(affected(db, chat, m, &hold)?.then_some(hold))
}

pub(super) fn affected(
    db: &Connection,
    chat: &Conversation,
    m: &QueuedMessage,
    hold: &ProgramHold,
) -> Result<bool> {
    let recipients = match speakers(db, chat, &m.text, &m.to, m.reply_to.as_deref(), m.sender.agent_id()) {
        Ok(ids) => ids,
        Err(e) if e.code == chausar_kernel::Code::Conflict => return Ok(false),
        Err(e) => return Err(e),
    };
    for id in recipients {
        let a = agent::in_workspace(db, &chat.workspace_id, &id)?;
        if hold.affects(&a.ai(chat.choice.as_ref()))
            || (chat.choice.is_none() && a.next_ai.is_some() && hold.affects(&a.ai(a.next_ai.as_ref())))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn reason(hold: &ProgramHold) -> &'static str {
    if hold.needs_review { "program_review" } else { "program_restart" }
}

pub(super) fn wait(tx: &Tx, chat: &Conversation, hold: &ProgramHold) -> Result<()> {
    tx.enqueue(
        NewJob::new(&chat.workspace_id, JOB, json!({ "conversation_id": chat.id }))
            .dedupe(hold.key(&chat.id)),
    )?;
    Ok(())
}

#[async_trait::async_trait]
impl JobHandler for Resume {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<super::QueueOf>()?.conversation_id;
        job.write(|tx| {
            if !tx.prepare_cached("SELECT 1 FROM queued_messages WHERE conversation_id=? AND workspace_id=? AND state='waiting'")?
                .exists([&id, job.workspace()?])? {
                return Outcome::done();
            }
            if ProgramHold::read(tx)?.is_some() {
                return Ok(Outcome::Wait { key: PROGRAM_READY.into(), until: None });
            }
            // A wake carries neither words nor authority. Stop, edits, access,
            // pause, channel capacity and a competing wake all take effect here.
            flow::next(tx, &id)?;
            Outcome::done()
        })
    }
}
