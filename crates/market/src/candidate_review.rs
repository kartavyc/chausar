//! Carry a review approved in Job search or on the candidate's page over to the desk.

use chausar_kernel::{Actor, Error, Event, Kernel, Ms, Result, Setup, Subscriber};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

#[derive(Clone)]
struct Review {
    ws: String,
    candidate: String,
    kind: String,
    id: String,
    version: String,
    at: Ms,
}

#[derive(Clone, PartialEq, Eq)]
struct Client {
    id: String,
    version: u32,
    state: String,
    installation: String,
}

impl Review {
    fn pending(&self, db: &Connection) -> Result<Option<Client>> {
        let mut q = db.prepare_cached(
            "SELECT o.id, o.version, o.state, i.id
             FROM objects o
             JOIN careers_candidates c ON c.workspace_id=o.workspace_id AND c.id=?2
             JOIN market_installations i ON i.workspace_id=o.workspace_id AND i.kind='playbook'
                AND i.ref_id='job-search-service' AND i.state IN ('installed','active','paused')
             WHERE o.workspace_id=?1 AND o.type='js_client' AND o.archived_at IS NULL AND o.merged_into IS NULL
               AND o.state IN ('joining','active') AND c.state<>'closed' AND c.opted_out_at IS NULL
               AND (c.lead_id IS NULL OR o.fields ->> '$.ref'=c.ref)
               AND o.fields ->> '$.candidate'=c.id
               AND o.fields ->> '$.asked'=?3 AND o.fields ->> '$.asked_about'=?4
               AND o.fields ->> '$.asked_version'=?5
               AND (
                 (?3='profile' AND ?4=?5 AND EXISTS(
                    SELECT 1 FROM careers_profile_cards p
                    WHERE p.workspace_id=c.workspace_id AND p.candidate_id=c.id
                      AND p.confirmed_at=?6 AND p.id=?4 AND p.id=(
                        SELECT newer.id FROM careers_profile_cards newer
                        WHERE newer.workspace_id=c.workspace_id AND newer.candidate_id=c.id
                        ORDER BY newer.shown_at DESC, newer.id DESC LIMIT 1
                      )))
                 OR (?3='papers' AND EXISTS(
                    SELECT 1 FROM careers_applications a
                    WHERE a.workspace_id=c.workspace_id AND a.candidate_id=c.id AND a.id=?4
                      AND a.fingerprint=?5 AND a.approved=?5 AND a.approved_at=?6
                      AND a.state NOT IN ('withdrawn','closed')
                 ))
               )
             LIMIT 2",
        )?;
        let clients = q
            .query_map(params![self.ws, self.candidate, self.kind, self.id, self.version, self.at], |r| {
                Ok(Client { id: r.get(0)?, version: r.get(1)?, state: r.get(2)?, installation: r.get(3)? })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let [client]: [Client; 1] = match clients.try_into() {
            Ok(one) => one,
            Err(_) => return Ok(None),
        };
        Ok(Some(client))
    }
}

struct Reconcile;

#[async_trait::async_trait]
impl Subscriber for Reconcile {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let (Some(ws), Some(id), Some(version)) =
            (e.workspace_id.as_deref(), e.data["id"].as_str(), e.data["version"].as_str())
        else {
            return Ok(());
        };
        if !matches!(e.kind.as_str(), "profile" | "papers") || k.ops().get("objects.update").is_none() {
            return Ok(());
        }
        let review = Review {
            ws: ws.into(),
            candidate: e.entity_id.clone(),
            kind: e.kind.clone(),
            id: id.into(),
            version: version.into(),
            at: e.at,
        };
        let c = k.ctx(Actor::system("market"), Some(ws));
        let Some(client) = c.read(|db| review.pending(db))? else { return Ok(()) };
        let ctx = |expected: Client| {
            let review = review.clone();
            c.clone().with_write_check(move |db| {
                if review.pending(db)?.as_ref() != Some(&expected) {
                    return Err(Error::conflict("This record changed since you opened it."));
                }
                Ok(())
            })
        };
        let client = if e.kind == "profile" && client.state == "joining" {
            // Move it first. A retry after this step still has the exact pending question to clear.
            let moved = ctx(client.clone())
                .call(
                    "playbooks.move",
                    json!({"installation": client.installation, "record": client.id, "event": "start"}),
                )
                .await?;
            Client {
                version: serde_json::from_value(moved["version"].clone())?,
                state: "active".into(),
                ..client
            }
        } else {
            client
        };
        ctx(client.clone())
            .call(
                "objects.update",
                json!({
                    "id": client.id,
                    "version": client.version,
                    "fields": {
                        "asked": "nothing", "asked_about": Value::Null, "asked_version": Value::Null,
                        "asked_sequence": Value::Null, "asked_message_version": Value::Null
                    }
                }),
            )
            .await?;
        Ok(())
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.subscribe("market.candidate_review", &["careers_reviews"], Reconcile);
}
