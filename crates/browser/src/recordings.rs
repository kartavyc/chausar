//! What was done in a tab, kept as a recording: listed for the owner, repeated with
//! `browser.replay`, turned into a workflow with `browser.to_workflow`, or taken away here.

use chausar_kernel::{Ctx, DONE, Effect, Facts, Op, Setup};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Recording {
    /// The tab the steps were taken in.
    pub tab: String,
    pub title: String,
    /// Where the tab was last.
    pub url: String,
    /// Where it began.
    pub first_url: String,
    pub steps: u32,
    /// Steps that send something, publish or pay. Repeating them asks again.
    pub consequential: u32,
    /// Who took the steps: `owner`, `agent:...` and so on.
    pub by: Vec<String>,
    pub first_at: i64,
    pub last_at: i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RecordingIn {
    pub tab: String,
}

const CONSEQUENTIAL: [&str; 3] = ["browser.send", "browser.publish", "browser.pay"];

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("browser.recordings", "Recordings of what was done in the browser").describe(
            "One per tab with steps taken in it, newest first: how many steps, where it began, and how many of them send, publish or pay. Read the steps with browser.steps.",
        ),
        |c: Ctx, _: crate::ops::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut q = db.prepare(
                    "SELECT s.tab_id, coalesce(t.title,''), coalesce(t.url,''), s.action, s.url, s.actor, s.at
                     FROM browser_steps s LEFT JOIN browser_tabs t ON t.id = s.tab_id
                     WHERE s.workspace_id=?1 AND (?2 IS NULL OR (t.workspace_id=?1 AND t.state!='person'
                     AND t.profile_id IN (SELECT value FROM json_each(?2)))) ORDER BY s.tab_id, s.id",
                )?;
                let mut out: Vec<Recording> = vec![];
                let rows = q.query_map(params![ws, crate::profiles::visible_json(&c, db)?], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, i64>(6)?,
                    ))
                })?;
                for row in rows {
                    let (tab, title, url, action, step_url, actor, at) = row?;
                    if out.last().is_none_or(|l| l.tab != tab) {
                        out.push(Recording {
                            tab,
                            title,
                            url,
                            first_url: step_url,
                            first_at: at,
                            ..Default::default()
                        });
                    }
                    let l = out.last_mut().expect("just pushed");
                    l.steps += 1;
                    l.last_at = at;
                    if !l.by.contains(&actor) {
                        l.by.push(actor);
                    }
                    let op = serde_json::from_str::<Value>(&action)
                        .ok()
                        .and_then(|v| v["op"].as_str().map(str::to_string))
                        .unwrap_or_default();
                    if CONSEQUENTIAL.contains(&op.as_str()) {
                        l.consequential += 1;
                    }
                }
                out.retain(|row| crate::ops::visible_now(&c, &row.tab));
                out.sort_by_key(|a| std::cmp::Reverse(a.last_at));
                Ok(out)
            })
        },
    );
    o.add(
        Op::new(Effect::Delete, "browser.recording_remove", "Remove a recording")
            .ui_only()
            .describe(
                "Delete the recorded steps of one tab. The tab and its page stay. This cannot be undone.",
            )
            .facts(|v| Facts {
                summary: Some(format!(
                    "Remove the recording of tab {}",
                    v.get("tab").and_then(Value::as_str).unwrap_or("")
                )),
                ..Default::default()
            }),
        |c: Ctx, i: RecordingIn| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let n = tx.execute(
                    "DELETE FROM browser_steps WHERE tab_id=? AND workspace_id=?",
                    params![i.tab, ws],
                )?;
                if n == 0 {
                    return Err(chausar_kernel::Error::not_found("recording", &i.tab));
                }
                tx.emit(chausar_kernel::NewEvent::new(
                    &ws,
                    "browser_steps",
                    "removed",
                    &i.tab,
                    serde_json::json!({"steps": n}),
                ))?;
                Ok(DONE)
            })
        },
    );
}
