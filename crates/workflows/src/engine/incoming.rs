//! The outside person whose message started a live workflow. Look up only the
//! requested run and its root, never the contents of old chats or the step's
//! editable prompt. A child inherits the original trigger, not its own input.
use chausar_kernel::Result;
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};

pub(crate) fn author(c: &Connection, ws: &str, run: &str) -> Result<Option<String>> {
    // The fallback is a keyed agents.ask under its filing job. Count it in
    // the same per-sender and per-agent limits as an incoming workflow.
    if run.starts_with("job_") {
        let person: Option<String> = c.query_row(
            "SELECT payload->>'$.person_id' FROM jobs WHERE workspace_id=? AND id=? AND kind='inbox.slack_route'",
            params![ws, run], |r| r.get(0),
        ).optional()?;
        return Ok(person.map(|id| format!("person:{id}")));
    }
    let mut query = c.prepare_cached(
        "SELECT CASE WHEN root.cause->>'$.source'='message'
                       THEN root.input->>'$.channel' ELSE root.input->>'$.data.channel' END,
                CASE WHEN root.cause->>'$.source'='message'
                       THEN root.input->>'$.person_id' ELSE root.input->>'$.data.person_id' END,
                CASE WHEN root.cause->>'$.source'='message'
                       THEN root.input->>'$.connection_id' ELSE root.input->>'$.data.connection_id' END,
                CASE WHEN root.cause->>'$.source'='message'
                       THEN root.input->>'$.from' ELSE root.input->>'$.data.from' END
           FROM workflow_runs r JOIN workflow_runs root ON root.id = r.root_run_id
          WHERE r.id=?1 AND r.workspace_id=?2 AND root.workspace_id=?2
            AND r.mode='live' AND root.mode='live'
            AND (root.cause->>'$.source'='message'
              OR (root.cause->>'$.source'='event' AND root.input->>'$.topic'='inbox'
                  AND root.input->>'$.event'='received'))",
    )?;
    let source = query
        .query_row(params![run, ws], |r| {
            let field = |i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
            Ok((field(0)?, field(1)?, field(2)?, field(3)?))
        })
        .optional()?;
    let Some((channel, person, account, from)) = source else { return Ok(None) };
    if !matches!(channel.as_str(), "telegram" | "slack" | "discord" | "whatsapp") {
        return Ok(None);
    }
    // One known person across threads and linked accounts. Older events can
    // lack a person. Keep their provider IDs local to the connection.
    Ok(Some(if person.is_empty() {
        serde_json::to_string(&(channel, account, from))?
    } else {
        format!("person:{person}")
    }))
}

/// A file selection must be explicit in the published agent step. A lookalike
/// object in manual input, a child workflow or an arbitrary tool call is inert.
pub(crate) fn files(
    db: &Connection,
    ws: &str,
    actor: &chausar_kernel::Actor,
    agent_run: &str,
    key: &str,
) -> Result<Option<chausar_kernel::inbox_files::Selection>> {
    use super::{perform, store};
    use crate::def::{AgentConfig, Kind, TriggerConfig};
    use chausar_kernel::{Actor, Event, inbox_files::Selection};

    let Actor::Workflow { run_id, workflow_id, step: Some(tag), .. } = actor else { return Ok(None) };
    let Some(turn) = key
        .strip_prefix(&format!("wf:{run_id}:{tag}:"))
        .and_then(|k| k.strip_suffix(":0"))
        .and_then(|k| k.parse::<u32>().ok())
    else {
        return Ok(None);
    };
    let Some(mut step) = db
        .query_row(
            "SELECT s.* FROM workflow_steps s JOIN workflow_runs r ON r.id=s.run_id
         JOIN workflows w ON w.id=r.workflow_id AND w.workspace_id=r.workspace_id
         JOIN workflow_triggers t ON t.workflow_id=w.id AND t.node_id=r.trigger_node AND t.enabled=1
         JOIN workflow_fires f ON f.trigger_id=t.id AND f.key=r.cause->>'$.key' AND f.run_id=r.id
         WHERE r.workspace_id=?1 AND t.workspace_id=?1 AND s.workspace_id=?1 AND w.id=?2 AND r.id=?3 AND r.id=r.root_run_id
           AND w.state='live' AND w.live_version=r.version AND r.mode='live'
           AND r.state IN ('running','waiting') AND r.cause->>'$.source'='message'
           AND s.state IN ('running','waiting','ready') AND s.kind='agent' AND s.pinned=0
           AND CASE WHEN s.iter='' THEN s.node_id ELSE s.node_id || '@' || s.iter END=?4",
            params![ws, workflow_id, run_id, tag],
            store::load_step,
        )
        .optional()?
    else {
        return Ok(None);
    };
    // The agent can open its turn while dispatch is still committing, while
    // the step waits on the approval, or after the engine linked the ask.
    let same = match &step.wait {
        Some(wait) if wait.kind == store::WaitKind::Agent => wait.key == format!("agent_run:{agent_run}"),
        Some(wait) => wait.kind == store::WaitKind::Approval && turn.checked_add(1) == Some(step.turn),
        None => match step.resume.as_ref().and_then(|r| r["agent_run"].as_str()) {
            Some(link) => link == agent_run,
            None => turn == step.turn && step.state == crate::machines::StepState::Running,
        },
    };
    if !same {
        return Ok(None);
    }
    let run = store::run(db, run_id)?;
    let Some(seq) =
        run.cause.key.as_deref().and_then(|k| k.strip_prefix("event:")).and_then(|s| s.parse::<i64>().ok())
    else {
        return Ok(None);
    };
    let Some(revision) = run.input["attachments"][0]["inbox_revision"].as_str() else { return Ok(None) };
    let plan = store::plan(db, &run.hash)?;
    let node = |id: &str| plan.find(id).map(|i| plan.node(i));
    let (Some(agent), Some(start)) = (node(&step.node_id), run.trigger_node.as_deref().and_then(node)) else {
        return Ok(None);
    };
    let Ok(TriggerConfig::Message { sender, .. }) = start.config() else { return Ok(None) };
    let Ok(cfg) = agent.config::<AgentConfig>() else { return Ok(None) };
    let Some(input) = &step.input else { return Ok(None) };
    if agent.kind != Kind::Agent
        || cfg.agent_id.as_deref().is_some_and(|id| !crate::expr::is_template(id) && input["agent_id"] != id)
        || cfg.conversation_id.is_some()
        || !input["conversation_id"].is_null()
        || !cfg.context.as_ref().is_some_and(|t| selected(t, &input["context"], &run.input["attachments"]))
    {
        return Ok(None);
    }
    let Some(event) = db
        .query_row(
            "SELECT * FROM events WHERE workspace_id=? AND seq=? AND topic='inbox' AND kind='received'
         AND actor IN ('system:connect.poll','system:inbox.voice_note')",
            params![ws, seq],
            |r| {
                Ok(Event {
                    seq,
                    workspace_id: Some(ws.to_owned()),
                    topic: r.get("topic")?,
                    kind: r.get("kind")?,
                    entity_id: r.get("entity_id")?,
                    data: chausar_kernel::json_col(r, "data")?,
                    actor: r.get("actor")?,
                    at: r.get("at")?,
                })
            },
        )
        .optional()?
    else {
        return Ok(None);
    };
    if event.data != run.input["event"]
        || run.input["thread_id"] != event.entity_id
        || ["channel", "message_id", "person_id", "connection_id", "from"]
            .iter()
            .any(|k| run.input[*k] != event.data[*k])
        || sender.as_deref().is_some_and(|s| event.data["from"] != s.trim())
    {
        return Ok(None);
    }
    // Waiting advances the journal's turn. Use the original keyed turn when
    // reproducing the ask for the agent's exact request fingerprint.
    step.turn = turn;
    let request = perform::ask_input(&run, &step, agent, &cfg, input);
    Ok(Some(Selection { request, event, exact_sender: sender.is_some(), revision: revision.to_owned() }))
}

fn selected(template: &serde_json::Value, value: &serde_json::Value, files: &serde_json::Value) -> bool {
    match template {
        serde_json::Value::String(s) => {
            crate::expr::plain_path(s).as_deref() == Some("trigger.attachments") && value == files
        }
        serde_json::Value::Object(map) => map.iter().any(|(k, t)| selected(t, &value[k], files)),
        serde_json::Value::Array(list) => list.iter().enumerate().any(|(i, t)| selected(t, &value[i], files)),
        _ => false,
    }
}
