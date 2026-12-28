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
