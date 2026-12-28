//! A single delivery competes for one place, even when an Inbox event
//! trigger and several message triggers all match. No provider calls here.
use super::*;

pub(super) fn received(e: &Event) -> bool {
    e.topic == "inbox" && e.kind == "received" && e.data["channel"] == "slack"
}

pub(super) fn start(tx: &Tx, e: &Event, full: &Value, account: &str, linked: bool) -> Result<Option<String>> {
    let Some(ws) = e.workspace_id.as_deref() else { return Ok(None) };
    if !received(e)
        || e.actor != "system:connect.poll"
        || automatic_mail(&e.data)
        || e.data["opted_out"] == true
    {
        return Ok(None);
    }
    // Do not let a later publication claim a delivery waiting in the queue.
    // Prefer a specific sender, then other message starts, then event rules.
    let mut q = tx.prepare_cached(
        "SELECT t.* FROM workflow_triggers t JOIN workflows w ON w.id=t.workflow_id
         WHERE t.workspace_id=?1 AND w.workspace_id=?1 AND t.enabled=1 AND t.topic='inbox'
           AND w.state='live' AND w.live_version IS NOT NULL
           AND NOT EXISTS(SELECT 1 FROM events a WHERE a.entity_id=w.id AND a.workspace_id=?1
             AND a.topic='workflows' AND a.kind='state' AND a.seq>?2)
         ORDER BY t.on_kind='message' DESC, json_extract(t.config,'$.sender') IS NOT NULL DESC,
                  t.created_at,t.rowid",
    )?;
    let candidates = q.query_map(params![ws, e.seq], load)?.collect::<rusqlite::Result<Vec<_>>>()?;
    for t in candidates {
        if !fits(&t.config, e, tx.now) || bot_mail::configured(&t) {
            continue;
        }
        let (source, input) = match &t.config {
            TriggerConfig::Message { sender, mailbox, contains, has_files, .. } => {
                // A published exact Slack ID is an explicit sender choice. A
                // substring or display name cannot approve a channel stranger.
                if (!linked && sender.is_none()) || mailbox.as_ref().is_some_and(|a| a.account_id != account)
                {
                    continue;
                }
                let input = message_input(e, full);
                if !content_matches(&input, contains, *has_files) {
                    continue;
                }
                (Source::Message, input)
            }
            TriggerConfig::Event { .. } if linked => (Source::Event, event_value(e)),
            _ => continue,
        };
        if let Some(id) = fire(tx, &t, source, &format!("event:{}", e.seq), input, None, vec![])? {
            return Ok(Some(id));
        }
    }
    Ok(None)
}
