//! The Slack transcript is rebuilt locally from addressed arrivals and accepted
//! posts. The event sequence orders a burst even when Slack timestamps tie.
//! Never reuse an agent conversation: its reasoning and drafts are private.
use super::*;

/// One proposed answer for a burst. Workflow starts still compete separately
/// for each message, before the draft decision.
pub(super) fn current(db: &Db, t: &Thread, seq: i64) -> Result<bool> {
    Ok(!db
        .prepare_cached(
            "SELECT 1 FROM events WHERE entity_id=?1 AND workspace_id=?2 AND seq>?3 AND topic='inbox'
           AND (kind='sent' OR (kind='received' AND actor='system:connect.poll'))
         UNION ALL
         SELECT 1 FROM inbox_outbox WHERE thread_id=?1 AND workspace_id=?2
           AND state IN ('queued','sending','uncertain') LIMIT 1",
        )?
        .exists(params![t.id, t.workspace_id, seq])?)
}

pub(super) fn history(
    db: &Db,
    t: &Thread,
    m: &Message,
    event: &Event,
    listen: channel::SlackListen,
) -> Result<Vec<Value>> {
    // Read words from the live message, never a cached preview. A direct
    // sender's workflow permission is not permission to quote their DMs.
    let mut q = db.prepare_cached(
        "SELECT m.direction, i.address, substr(m.text,1,1001), m.attachments!='[]'
         FROM events e JOIN inbox_messages m ON m.id=e.data->>'$.message_id'
           AND m.workspace_id=e.workspace_id AND m.thread_id=e.entity_id
         LEFT JOIN inbox_identities i ON i.id=m.identity_id AND i.workspace_id=m.workspace_id
         LEFT JOIN inbox_people p ON p.id=i.person_id AND p.workspace_id=m.workspace_id
         LEFT JOIN inbox_outbox o ON o.id=m.id AND o.thread_id=m.thread_id AND o.workspace_id=m.workspace_id
         WHERE e.entity_id=?1 AND e.workspace_id=?2 AND e.seq<?3 AND e.topic='inbox'
           AND e.data->>'$.channel'='slack' AND e.data->>'$.connection_id'=?4 AND trim(m.text)!=''
           AND ((e.kind='sent' AND m.direction='out' AND o.state IN ('sent','delivered','read')
                 AND m.meta->>'$.reply_route'=?5)
             OR (e.kind='received' AND e.actor='system:connect.poll' AND m.direction='in'
                 AND e.data->>'$.reply_route'=?5 AND e.data->>'$.group'=?6
                 AND e.data->>'$.external_id'=m.external_id AND e.data->>'$.identity_id'=i.id
                 AND e.data->>'$.person_id'=p.id AND e.data->>'$.from'=i.address
                 AND i.channel='slack' AND m.author=i.id AND (?6 OR i.id=?7)
                 AND (?8 OR m.meta->>'$.slack_mentioned'=1)
                 AND p.opted_out_at IS NULL AND (p.forgotten_at IS NULL OR p.lifted_at IS NOT NULL)
                 AND e.data->>'$.opted_out'=0 AND e.data->>'$.automatic'=0))
         ORDER BY e.seq DESC LIMIT 11",
    )?;
    let rows = q.query_map(
        params![
            t.id,
            t.workspace_id,
            event.seq,
            t.connection_id,
            event.data["reply_route"].as_str(),
            t.group_chat,
            m.identity_id,
            listen == channel::SlackListen::All
        ],
        |row| {
            let mut text: String = row.get(2)?;
            let truncated = if let Some((end, _)) = text.char_indices().nth(1000) {
                text.truncate(end);
                true
            } else {
                false
            };
            Ok(json!({"direction":row.get::<_,String>(0)?, "from":row.get::<_,Option<String>>(1)?,
                "text":text,"truncated":truncated,"files_omitted":row.get::<_,bool>(3)?}))
        },
    )?;
    let mut recent = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    recent.reverse();
    Ok(recent)
}
