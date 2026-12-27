//! A runtime's own copy of a conversation. When ours goes, theirs has to go too: deleting a
//! conversation or a memory means little while a provider's session still holds the words.

use crate::message;
use crate::run::Run;
use crate::types::Part;
use chausar_kernel::job::Job;
use chausar_kernel::{
    Code, DAY, Error, JobCtx, JobHandler, Kernel, NewJob, Outcome, Result, SECOND, Setup, Tx,
};
use chausar_providers::ProviderHub;
use chausar_providers::runtime::Usage;
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::json;

const JOB: &str = "agents.leave_session";

/// Ask the runtime to delete its copy, however long that takes: it may be busy or signed out.
/// Only for sessions given up on purpose. A session id that merely changed can be the same session.
pub fn leave(tx: &Tx, ws: &str, provider: &str, session: &str, conversation: Option<&str>) -> Result<()> {
    let what = json!({ "provider_id": provider, "session": session, "conversation_id": conversation });
    tx.enqueue(NewJob::new(ws, JOB, what).dedupe(format!("leave:{provider}:{session}")))?;
    Ok(())
}
/// Give up the sessions of a conversation: all of them, or one agent's, or that with one provider.
pub fn drop_all(tx: &Tx, conversation: &str, agent: Option<&str>, provider: Option<&str>) -> Result<()> {
    let mut q = tx.prepare_cached(
        "SELECT c.workspace_id, s.provider_id, s.session FROM agent_sessions s JOIN conversations c ON c.id=s.conversation_id
         WHERE s.conversation_id=?1 AND s.session IS NOT NULL AND (?2 IS NULL OR s.agent_id=?2) AND (?3 IS NULL OR s.provider_id=?3)",
    )?;
    let all: Vec<(String, String, String)> = q
        .query_map(params![conversation, agent, provider], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (ws, provider, session) in all {
        leave(tx, &ws, &provider, &session, Some(conversation))?;
    }
    tx.execute(
        "DELETE FROM agent_sessions WHERE conversation_id=?1 AND (?2 IS NULL OR agent_id=?2) AND (?3 IS NULL OR provider_id=?3)",
        params![conversation, agent, provider],
    )?;
    Ok(())
}

/// Remember the session of a turn. `had` says one was on record when the turn began: if it is gone
/// now, or the turn was cut off, something was deleted or forgotten meanwhile and this copy knows it.
pub fn save(
    tx: &Tx,
    run: &Run,
    provider: &str,
    session: Option<&str>,
    seen: i64,
    usage: Option<&Usage>,
    had: bool,
) -> Result<()> {
    let cut: bool =
        tx.query_row("SELECT turn<>? FROM runs WHERE id=?", params![run.turn, run.id], |r| r.get(0))?;
    let there: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_sessions WHERE conversation_id=? AND agent_id=? AND provider_id=?)",
        [&run.conversation_id, &run.agent_id, provider],
        |r| r.get(0),
    )?;
    if cut || had && !there {
        return session
            .map_or(Ok(()), |s| leave(tx, &run.workspace_id, provider, s, Some(&run.conversation_id)));
    }
    tx.execute(
        "INSERT INTO agent_sessions(conversation_id,agent_id,provider_id,session,seen_upto,usage,updated_at) VALUES(?1,?2,?3,?4,?5,coalesce(?6,'{}'),?7)
         ON CONFLICT DO UPDATE SET session=excluded.session, seen_upto=excluded.seen_upto, usage=coalesce(?6,usage), updated_at=excluded.updated_at",
        params![run.conversation_id, run.agent_id, provider, session, seen, usage.map(serde_json::to_string).transpose()?, tx.now],
    )?;
    Ok(())
}

#[derive(Deserialize)]
struct Left {
    provider_id: String,
    session: String,
    conversation_id: Option<String>,
}
/// Deleting was promised, so the owner hears when it did not happen: in that conversation, or when
/// it is gone itself, in the latest one with the lead agent.
fn kept(tx: &Tx, ws: &str, l: &Left) -> Result<()> {
    let to: Option<String> = tx
        .query_row(
            "SELECT id FROM conversations WHERE id=?1 UNION ALL
             SELECT * FROM (SELECT c.id FROM conversations c JOIN conversation_agents m ON m.conversation_id=c.id JOIN agents a ON a.id=m.agent_id
             WHERE c.workspace_id=?2 AND c.kind='direct' AND a.lead=1 ORDER BY c.last_at DESC LIMIT 1) LIMIT 1",
            params![l.conversation_id, ws],
            |r| r.get(0),
        )
        .optional()?;
    let name: String = tx
        .query_row("SELECT name FROM providers WHERE id=?", [&l.provider_id], |r| r.get(0))
        .optional()
        .unwrap_or_default()
        .unwrap_or_else(|| l.provider_id.clone());
    let text = format!(
        "{name} could not delete its own copy of a conversation that was cleared here. It is still on this computer. Delete it in {name} itself."
    );
    tracing::warn!(provider = %l.provider_id, "a provider kept its copy of a deleted conversation");
    let Some(to) = to else { return Ok(()) };
    let said: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages WHERE conversation_id=? AND sender='chausar' AND text=?)",
        [&to, &text],
        |r| r.get(0),
    )?;
    if !said {
        message::note(tx, ws, &to, vec![Part::note(text)])?;
    }
    Ok(())
}
struct Leave;
#[async_trait::async_trait]
impl JobHandler for Leave {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let l: Left = job.payload()?;
        // Not under a turn that is still using it.
        let busy: bool = job.read(|c| {
            Ok(c.query_row(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE conversation_id=? AND turn_open=1 AND state='working')",
                [&l.conversation_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(false))
        })?;
        if busy {
            return Ok(Outcome::Again { at: job.k.now() + 5 * SECOND });
        }
        let Some(hub) = job.k.ext::<ProviderHub>() else { return Outcome::done() };
        match hub.runtime(&job.k, &l.provider_id) {
            Ok(r) => {
                if !r.forget(&l.session).await? {
                    job.k.db().write(|tx| kept(tx, job.workspace()?, &l))?;
                }
            }
            // It can only be deleted once the provider is connected again.
            Err(e) if matches!(e.code, Code::AuthRequired | Code::Missing) => {
                return Ok(Outcome::Wait {
                    key: format!("provider:{}", l.provider_id),
                    until: Some(job.k.now() + DAY),
                });
            }
            Err(e) if e.code == Code::NotFound => job.k.db().write(|tx| kept(tx, job.workspace()?, &l))?,
            Err(e) => return Err(e),
        }
        Outcome::done()
    }
    async fn gave_up(&self, k: &Kernel, job: &Job, e: &Error) {
        let told = serde_json::from_value(job.payload.clone()).map_err(Error::from).and_then(|l: Left| {
            k.db().write(|tx| kept(tx, job.workspace_id.as_deref().unwrap_or_default(), &l))
        });
        tracing::warn!(error = ?e, ?told, "a deleted conversation may still be with a provider");
    }
}
pub(crate) fn register(s: &mut Setup) {
    s.job(JOB, Leave);
}
