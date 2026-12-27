//! A "let it go" to-do closes itself once a person approved the email in outreach: approving there
//! is the work it asked for. Outreach announces only that a sequence changed, so its steps are read.

use crate::db::all;
use crate::machines::*;
use chausar_kernel::{Actor, Event, Kernel, Result, Setup, Subscriber};
use serde_json::{Value, json};

pub struct Released;
#[async_trait::async_trait]
impl Subscriber for Released {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.clone() else { return Ok(()) };
        if e.kind != "updated" {
            return Ok(());
        }
        let open: Vec<(String, Value)> = k.db().read(|c| {
            all(
                c,
                "SELECT id, data FROM careers_todos WHERE workspace_id=? AND kind='release_email' AND state='open' AND json_extract(data,'$.sequence_id')=?",
                [&ws, &e.entity_id],
                |r| Ok((r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default())),
            )
        })?;
        if open.is_empty() {
            return Ok(());
        }
        let s = k
            .ctx(Actor::system("careers"), Some(&ws))
            .call("outreach.get", json!({ "id": e.entity_id }))
            .await?;
        let steps = s["steps"].as_array().cloned().unwrap_or_default();
        k.db().write_as("system:careers", |tx| {
            for (id, data) in &open {
                let n = data["step"].as_u64().unwrap_or(1) as usize;
                let state =
                    steps.get(n.saturating_sub(1)).and_then(|x| x["state"].as_str()).unwrap_or("draft");
                // Approved by a person, or already beyond that. A draft still waits for them.
                if state != "draft" {
                    tx.advance::<TodoMachine>(id, TodoEvent::Finish, Some("approved in outreach"))?;
                }
            }
            Ok(())
        })
    }
}
pub fn register(s: &mut Setup) {
    s.subscribe("careers.released", &["outreach_sequences"], Released);
}
