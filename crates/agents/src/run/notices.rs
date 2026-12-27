//! What changed for this reader, without returning prompts, agent names, task
//! titles or sign-in details. A run's conversation must be in the same space.
use chausar_kernel::{Ctx, Empty, Ms, Op, Result, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::Serialize;

#[derive(Serialize, JsonSchema)]
struct WorkNotice {
    kind: String,
    revision: String,
    conversation_id: Option<String>,
    at: Ms,
}

fn list(c: &Ctx) -> Result<Vec<WorkNotice>> {
    let ws = c.workspace()?;
    let since = c.k.now() - 86_400_000;
    c.read(|db| {
        let device = crate::conversation::read_key(c,db)?;
        // Work needing attention is current until resolved. Finished and failed
        // runs are news for a day only. Never notify for an internal AI call or
        // a retry which already has a time. Approvals have their own notices.
        let mut q = db.prepare_cached(
            "WITH visible AS (
              SELECT id, coalesce(json_extract(profile,'$.notify'),'needs_you') AS level,
                json_extract(profile,'$.finish_check') AS review
              FROM agents WHERE workspace_id=?1 AND hidden=0 AND state<>'archived'
            ), alerts(kind,revision,conversation_id,at,review_run,quiet) AS (
              SELECT CASE WHEN w.kind='owner' THEN 'question' ELSE 'connection' END,
                w.id, r.conversation_id, w.created_at, NULL, 0
              FROM run_waits w JOIN runs r ON r.id=w.run_id
              JOIN visible a ON r.agent_id=a.id JOIN conversations c ON c.id=r.conversation_id
              WHERE w.workspace_id=?1 AND r.workspace_id=?1 AND c.workspace_id=?1 AND c.state<>'archived'
                AND a.level<>'nothing' AND w.state='open' AND r.state='waiting'
                AND (w.kind IN ('owner','connection') OR (w.kind='provider' AND w.until IS NULL))
              UNION ALL
              SELECT 'stuck', t.id||':'||t.attempts, NULL, t.updated_at, NULL, 0
              FROM tasks t JOIN visible a ON a.id=t.agent_id
              WHERE t.workspace_id=?1 AND t.state IN ('stuck','failed') AND a.level<>'nothing'
              UNION ALL
              SELECT CASE WHEN r.state='done' THEN 'finished' ELSE 'stopped' END,
                r.id||':'||r.updated_at, r.conversation_id, r.updated_at,
                CASE WHEN a.review AND r.kind='chat' AND r.state='done' THEN r.id END, r.kind='chat' AND channel.channel_quiet
              FROM runs r JOIN visible a ON r.agent_id=a.id JOIN conversations c ON c.id=r.conversation_id
              JOIN conversations channel ON channel.id=coalesce(c.channel_id,c.id) AND channel.workspace_id=c.workspace_id
              LEFT JOIN conversation_reads p ON p.conversation_id=c.id AND p.device_id=?2
              WHERE r.workspace_id=?1 AND c.workspace_id=?1 AND c.state<>'archived'
                AND r.updated_at>=?3 AND r.parent_run_id IS NULL AND r.kind IN ('chat','task')
                AND ((r.state IN ('failed','over_budget','blocked') AND a.level<>'nothing' AND r.task_id IS NULL)
                  OR (r.state='done' AND a.level='everything'
                    AND (r.kind='task' OR a.review OR NOT channel.channel_quiet)
                    AND (r.kind='task' OR EXISTS(
                      SELECT 1 FROM messages m WHERE m.workspace_id=?1 AND m.conversation_id=c.id
                        AND m.run_id=r.id AND m.state='complete' AND m.sender='agent'
                        AND m.seq>CASE WHEN ?2 IS NULL THEN c.read_upto ELSE coalesce(p.read_upto,0) END))))
            )
            SELECT kind,revision,conversation_id,at,review_run,quiet FROM alerts
            ORDER BY kind='finished',at DESC,revision DESC LIMIT 100",
        )?;
        let rows = q.query_map(params![ws,device,since], |r| Ok((WorkNotice {
            kind:r.get(0)?, revision:r.get(1)?, conversation_id:r.get(2)?,at:r.get(3)?,
        },r.get::<_, Option<String>>(4)?,r.get::<_, bool>(5)?)))?;
        rows.map(|row| {
            let (mut notice, id, quiet) = row?;
            if let Some(id) = id && super::review::check(db, ws, &id)?.is_some() {
                // Never include a reason, tool result or conversation text in a notification.
                notice.kind = "review".into();
            }
            // A request for review still needs attention. Only mute ordinary completions.
            Ok((!quiet || notice.kind != "finished").then_some(notice))
        }).filter_map(Result::transpose).collect()
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(std::sync::Arc::new(super::sign_in_notices::NOTICES));
    s.ops.add(
        Op::read("runs.notices", "Check for agent work updates").ui_only(),
        |c: Ctx, _: Empty| async move { list(&c) },
    );
}
