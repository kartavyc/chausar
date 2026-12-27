//! Adapter for a one-time browser excerpt in an idle, direct, single-agent chat.
use super::{
    ConversationState, NewMessage, NewRun, Part, RunKind, Sender, agent, conversation, flow, kind, message,
};
use chausar_kernel::browser_excerpt::{Conversations, Recipient};
use chausar_kernel::{Actor, Error, Result, Setup, Tx};
use rusqlite::{Connection, OptionalExtension};
use std::sync::Arc;

pub(crate) const KIND: &str = "reviewed_browser_excerpt";

fn changed() -> Error {
    Error::conflict("Choose an idle direct chat with this agent and review the excerpt again.")
}

fn named(db: &Connection, ws: &str, id: &str) -> Result<String> {
    let agent = agent::in_workspace(db, ws, id)?;
    if agent.hidden || agent.state != agent::AgentState::Active {
        return Err(changed());
    }
    Ok(agent.name)
}

fn recipient(db: &Connection, ws: &str, chat: &str, id: &str, run: Option<&str>) -> Result<Recipient> {
    let agent_name = named(db, ws, id)?;
    let chat = conversation::in_workspace(db, ws, chat)?;
    if !conversation::direct_context(db, &chat)?
        || chat.state != ConversationState::Open
        || chat.agent_ids.as_slice() != [id]
        || chat.queued != 0
    {
        return Err(changed());
    }
    let prior_message = if let Some(run) = run {
        if chat.active.len() != 1 || chat.active[0].id != run || chat.active[0].agent_id != id {
            return Err(changed());
        }
        let work = crate::run::in_workspace(db, ws, run)?;
        if work.parent_run_id.is_some()
            || work.task_id.is_some()
            || work.kind != RunKind::Chat
            || !matches!(work.actor, Actor::Owner)
            || !crate::run::holds(db, run, 1)?
        {
            return Err(changed());
        }
        db.query_row(
            "SELECT coalesce((SELECT max(seq) FROM messages WHERE conversation_id=?1 AND seq<m.seq),0)
             FROM run_inputs i JOIN messages m ON m.id=i.ref
             WHERE i.run_id=?2 AND i.kind='message' AND m.conversation_id=?1 AND m.sender='owner'
             AND m.state='complete' AND m.edited_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM messages newer WHERE newer.conversation_id=?1
                             AND newer.seq>m.seq AND newer.sender IN ('owner','person'))",
            [&chat.id, run],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(changed)?
    } else {
        if conversation::context_busy(db, &chat)? {
            return Err(changed());
        }
        conversation::last_seq(db, &chat.id)?
    };
    let revision = |topic: &str, key: &str| {
        db.query_row(
            "SELECT coalesce(max(seq),0) FROM events WHERE topic=? AND entity_id=?",
            [topic, key],
            |r| r.get(0),
        )
    };
    let revision = (revision("conversations", &chat.id)?, revision("agents", id)?, prior_message);
    Ok(Recipient {
        conversation_id: chat.id,
        conversation_title: chat.title,
        agent_id: id.into(),
        agent_name,
        revision,
    })
}

fn start(tx: &Tx, ws: &str, to: &Recipient, review: &str, question: &str) -> Result<String> {
    if recipient(tx, ws, &to.conversation_id, &to.agent_id, None)? != *to {
        return Err(changed());
    }
    let chat = &to.conversation_id;
    let msg = message::insert(tx, NewMessage::new(ws, chat, &Sender::Owner, vec![Part::text(question)]))?;
    let mut next = NewRun::new(chat, &to.agent_id, RunKind::Chat, question, &Actor::Owner)
        .input(kind::MESSAGE, Some(msg), question)
        .input(KIND, Some(review.to_owned()), "");
    next.tools = Some(vec![]);
    let run = flow::start(tx, ws, next)?;
    flow::next(tx, chat)?;
    Ok(run)
}

pub(crate) fn key(db: &Connection, run: &str) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT ref FROM run_inputs WHERE run_id=? AND kind=?", [run, KIND], |row| row.get(0))
        .optional()?)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Conversations { agent: named, recipient, start }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use chausar_kernel::{Clock, testkit};
    use chausar_providers::manage::Providers;
    use rusqlite::params;

    #[test]
    fn a_review_starts_one_tool_free_run_and_binds_the_unchanged_chat() {
        // Open the engine without workers. This test uses no provider or browser.
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(testkit::START),
            vec![Box::new(Providers::known(&[])), Box::new(crate::Agents)],
        );
        let ws = testkit::first_workspace(&k);
        k.db()
            .write(|tx| {
                let a = agent::create(
                    tx,
                    &ws,
                    agent::AgentCreate { name: "Reader".into(), ..Default::default() },
                    false,
                )?;
                let chat = conversation::create(
                    tx,
                    &ws,
                    conversation::ConversationCreate {
                        title: Some("Catalogue notes".into()),
                        agent_ids: vec![a.id.clone()],
                        ..Default::default()
                    },
                )?;
                assert!(recipient(tx, &ws, &chat.id, "another-agent", None).is_err());
                let to = recipient(tx, &ws, &chat.id, &a.id, None)?;
                let run = start(tx, &ws, &to, "fictional-review", "What colour is listed?")?;
                assert_eq!(key(tx, &run)?.as_deref(), Some("fictional-review"));
                assert_eq!(crate::run::get(tx, &run)?.tools, Some(vec![]));
                assert!(start(tx, &ws, &to, "second-review", "Another question?").is_err());
                tx.advance::<crate::run::RunMachine>(&run, crate::run::RunEvent::Start, None)?;
                tx.execute("UPDATE runs SET turn=1,turn_open=1 WHERE id=?", [&run])?;
                assert!(recipient(tx, &ws, &chat.id, &a.id, Some(&run))? == to);
                tx.execute(
                    "UPDATE conversations SET title=? WHERE id=?",
                    params!["New destination name", chat.id],
                )?;
                assert!(recipient(tx, &ws, &chat.id, &a.id, Some(&run))? != to);
                Ok(())
            })
            .unwrap();
    }
}
