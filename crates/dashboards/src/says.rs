//! What each dashboard call is about, in plain words, for chat steps, approvals and receipts.

use chausar_kernel::{Ctx, Facts};
use futures::future::BoxFuture;
use rusqlite::OptionalExtension;
use serde_json::Value;

/// For `Op::facts_in`: the facts for operation `name`.
pub fn of(name: &'static str) -> impl Fn(Ctx, Value) -> BoxFuture<'static, Facts> + Send + Sync + 'static {
    move |c, v| Box::pin(async move { facts(&c, name, &v) })
}

fn cut(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= 60 {
        return s;
    }
    let mut out: String = s.chars().take(59).collect();
    if let Some(i) = out.rfind(' ').filter(|i| *i > 30) {
        out.truncate(i);
    }
    format!("{}…", out.trim_end_matches([',', ' ', ':']))
}

pub fn facts(c: &Ctx, name: &str, v: &Value) -> Facts {
    let Ok(ws) = c.workspace().map(str::to_string) else { return Facts::default() };
    // A request to the agent keeps what is shared, with the dashboard's id, in `scope`.
    let id = v.get("id").or_else(|| v.pointer("/scope/id")).and_then(Value::as_str);
    let title = id
        .and_then(|id| {
            c.read(|db| {
                Ok(db
                    .query_row(
                        "SELECT title FROM dashboards WHERE id = ?1 AND workspace_id = ?2 AND (reviewer_revision IS NULL OR ?3)",
                        rusqlite::params![id,ws,matches!(c.actor, chausar_kernel::Actor::Owner)],
                        |r| r.get::<_, String>(0),
                    )
                    .optional()?)
            })
            .ok()
            .flatten()
        })
        .map(|t| format!("“{t}”"))
        .unwrap_or_else(|| "a dashboard".into());
    let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    let summary = match name {
        crate::chat::OP => "Read a chart or table from chat".into(),
        "dashboards.list" => "List dashboards".into(),
        "dashboards.get" => format!("Open {title}"),
        "dashboards.save" if id.is_some() => format!("Save changes to {title}"),
        "dashboards.save" => format!("Make a dashboard “{}”", text("title")),
        "dashboards.data" => format!("Get the numbers for {title}"),
        "dashboards.draft" => format!("Draft a dashboard: {}", text("prompt")),
        "dashboards.versions" => format!("See earlier versions of {title}"),
        "dashboards.restore" => {
            format!("Go back to version {} of {title}", v.get("version").and_then(Value::as_u64).unwrap_or(0))
        }
        "dashboards.hold" if v.get("take").and_then(Value::as_bool) == Some(false) => {
            format!("Let agents change {title} again")
        }
        "dashboards.hold" => format!("Take over {title}"),
        "dashboards.archive" => format!("Remove {title}"),
        "dashboards.snapshot" => format!("Keep today's numbers for {title}"),
        "dashboards.snapshots" => format!("See the numbers kept for {title}"),
        "dashboards.schedule" if text("every").is_empty() => format!("Stop keeping numbers for {title}"),
        "dashboards.schedule" => format!("Keep {title}'s numbers {}", text("every")),
        "dashboards.alert_save" => format!("Watch a number on {title}"),
        "dashboards.alerts" => format!("See the numbers watched on {title}"),
        "dashboards.comment" => format!("Comment on {title}"),
        "dashboards.comments" => format!("Read comments on {title}"),
        "dashboards.comment_resolve" if v.get("resolved").and_then(Value::as_bool) == Some(false) => {
            format!("Open a comment on {title} again")
        }
        "dashboards.comment_resolve" => format!("Resolve a comment on {title}"),
        "dashboards.revision_draft" => format!("Draft a revision of {title}"),
        "dashboards.revision" => format!("Look at a draft revision of {title}"),
        "dashboards.revision_publish" => format!("Publish a draft revision to {title}"),
        "dashboards.revision_discard" => format!("Discard a draft revision of {title}"),
        "dashboards.revision_brief" => format!("See what an agent would get to revise {title}"),
        "dashboards.revision_ask" => format!("Ask the agent that made it to revise {title}"),
        "dashboards.revision_stop" => format!("Stop an agent's revision of {title}"),
        "dashboards.page_routines" => format!("See the routines on {title}"),
        "dashboards.page_routine_remove" => format!("Take a routine off {title}"),
        "dashboards.templates" => "List ready-made dashboards".into(),
        "dashboards.from_template" => format!("Start a {} dashboard", text("template").replace('_', " ")),
        "dashboards.export" => format!("Download {title} as a page"),
        "dashboards.publish_preview" => format!("See what sharing {title} would show"),
        "dashboards.publish" if v.get("protection").is_some_and(|p| !p.is_null()) => {
            format!("Share {title} with a passcode ({})", text("content"))
        }
        "dashboards.publish" => {
            format!("Share {title} with anyone who has the link, as it is now ({})", text("content"))
        }
        "dashboards.agent_work" => "See what agents did".into(),
        "dashboards.ai_usage" => "See what AI used".into(),
        "dashboards.workflow_health" => "See how workflows ended".into(),
        "dashboards.margins" => "See margins by customer".into(),
        "dashboards.conversion" => "See how leads become customers".into(),
        "dashboards.unpublish" => format!("Close every link to {title}"),
        _ => return Facts::default(),
    };
    Facts { summary: Some(cut(&summary)), object_id: id.map(str::to_string), ..Default::default() }
}
