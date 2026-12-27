//! Carry a review approved in Job search or on the candidate's page over to the desk.

use chausar_kernel::{Actor, Error, Event, Kernel, Ms, Result, Setup, Subscriber, address::EMAIL_CHANNELS};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

#[derive(Clone)]
struct Review {
    ws: String,
    candidate: String,
    kind: String,
    id: String,
    version: String,
    at: Ms,
    early_profile: Option<(String, u32)>,
}

#[derive(Clone, PartialEq, Eq)]
struct Client {
    id: String,
    version: u32,
    state: String,
    installation: String,
    matching_question: bool,
    bound_sequence: Option<String>,
}

impl Review {
    fn from_event(ws: &str, candidate: String, kind: String, data: &Value, at: Ms) -> Result<Option<Self>> {
        let (Some(id), Some(version)) = (data["id"].as_str(), data["version"].as_str()) else {
            return Ok(None);
        };
        Ok(Some(Self {
            ws: ws.into(),
            candidate,
            kind,
            id: id.into(),
            version: version.into(),
            at,
            early_profile: serde_json::from_value(data["early_profile"].clone())?,
        }))
    }

    // A sending step is left alone. If its attempt ends before dispatch, Outreach announces
    // the change and we can look up the approval and retire the now-pending letter.
    fn for_letter(db: &Connection, ws: &str, sequence: &str) -> Result<Option<Self>> {
        let answer = db.query_row(
            "SELECT e.entity_id, e.kind, e.data, e.at
             FROM outreach_sequences s
             JOIN outreach_steps st ON st.workspace_id=s.workspace_id AND st.sequence_id=s.id
             JOIN objects o ON o.workspace_id=s.workspace_id AND o.id=s.about_id AND o.type='js_client'
             JOIN events e ON e.entity_id=o.fields ->> '$.candidate' AND e.workspace_id=s.workspace_id
               AND e.topic='careers_reviews' AND e.kind IN ('profile','papers')
             WHERE s.workspace_id=?1 AND s.id=?2 AND s.about_type='js_client'
               AND s.state IN ('needs_approval','active','paused','attention')
               AND st.state IN ('draft','approved') AND json_array_length(st.only_while)=3
               AND (SELECT count(DISTINCT rule.value ->> '$.field') FROM json_each(st.only_while) rule
                   WHERE rule.value ->> '$.id'=o.id AND (
                        (rule.value ->> '$.field'='asked' AND rule.value ->> '$.is'=e.kind)
                     OR (rule.value ->> '$.field'='asked_about' AND rule.value ->> '$.is'=e.data ->> '$.id')
                     OR (rule.value ->> '$.field'='asked_version' AND rule.value ->> '$.is'=e.data ->> '$.version')
                   )
               )=3
             ORDER BY e.seq DESC LIMIT 1",
            [ws, sequence],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?, r.get(3)?)),
        ).optional()?;
        let Some((candidate, kind, data, at)) = answer else { return Ok(None) };
        Self::from_event(ws, candidate, kind, &serde_json::from_str(&data)?, at)
    }

    fn client(&self, db: &Connection) -> Result<Option<Client>> {
        let mut q = db.prepare_cached(
            "SELECT o.id, o.version, o.state, i.id,
                    coalesce(o.fields ->> '$.asked'=?3 AND o.fields ->> '$.asked_about'=?4
                        AND o.fields ->> '$.asked_version'=?5, 0),
                    nullif(o.fields ->> '$.asked_sequence', '')
             FROM objects o
             JOIN careers_candidates c ON c.workspace_id=o.workspace_id AND c.id=?2
             JOIN market_installations i ON i.workspace_id=o.workspace_id AND i.kind='playbook'
                AND i.ref_id='job-search-service' AND i.state IN ('installed','active','paused')
             WHERE o.workspace_id=?1 AND o.type='js_client' AND o.archived_at IS NULL AND o.merged_into IS NULL
               AND o.state IN ('joining','active') AND c.state<>'closed' AND c.opted_out_at IS NULL
               AND (c.lead_id IS NULL OR o.fields ->> '$.ref'=c.ref)
               AND o.fields ->> '$.candidate'=c.id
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
                Ok(Client {
                    id: r.get(0)?,
                    version: r.get(1)?,
                    state: r.get(2)?,
                    installation: r.get(3)?,
                    matching_question: r.get(4)?,
                    bound_sequence: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let [client]: [Client; 1] = match clients.try_into() {
            Ok(one) => one,
            Err(_) => return Ok(None),
        };
        Ok(Some(client))
    }

    fn before_profile_binding(&self, db: &Connection, client: &Client) -> Result<bool> {
        let Some((id, version)) = &self.early_profile else { return Ok(false) };
        if self.kind != "profile" || client.state != "joining" || client.id != *id {
            return Ok(false);
        }
        if client.version == *version {
            return Ok(true);
        }
        // Ordinary edits can go through while the event waits. A newer question or candidate
        // link takes precedence even if someone has since put the old values back.
        Ok(!db.query_row(
            "SELECT EXISTS(SELECT 1 FROM object_changes
             WHERE workspace_id=?1 AND object_id=?2 AND version>?3
               AND (kind<>'updated' OR EXISTS(SELECT 1 FROM json_each(changes)
                   WHERE key IN ('candidate','ref','email','service_email_confirmed','asked','asked_on',
                                 'asked_about','asked_version','asked_sequence','asked_message_version')
               )))",
            params![self.ws, id, version],
            |r| r.get::<_, bool>(0),
        )?)
    }

    // Use the conditions on the letter itself so an interrupted bind can be retired too.
    // A single pending step is required because stopping ends the whole sequence.
    fn waiting_letters(&self, db: &Connection, client: &Client) -> Result<Vec<String>> {
        let purpose = if self.kind == "profile" { "reply" } else { "service" };
        let mut q = db.prepare_cached(
            "SELECT s.id FROM outreach_sequences s
             JOIN outreach_steps st ON st.workspace_id=s.workspace_id AND st.sequence_id=s.id
             WHERE s.workspace_id=?1 AND s.about_type='js_client' AND s.about_id=?2
               AND s.purpose=?3 AND s.approval='each'
               AND s.channel IN (SELECT value FROM json_each(?7))
               AND s.state IN ('needs_approval','active','paused','attention')
               AND (?8 IS NULL OR s.id<>?8)
               AND st.state IN ('draft','approved') AND st.sending_at IS NULL
               AND st.sent_at IS NULL AND st.message_id IS NULL AND st.receipt_id IS NULL
               AND NOT EXISTS (SELECT 1 FROM receipts r WHERE r.workspace_id=s.workspace_id
                   AND r.key='outreach:' || st.id || ':' || st.attempt
                   AND r.state NOT IN ('failed','not_done'))
               AND NOT EXISTS (SELECT 1 FROM outreach_steps other
                   WHERE other.sequence_id=s.id AND other.id<>st.id)
               AND json_array_length(st.only_while)=3
               AND (SELECT count(DISTINCT rule.value ->> '$.field') FROM json_each(st.only_while) rule
                   WHERE rule.value ->> '$.id'=?2 AND (
                        (rule.value ->> '$.field'='asked' AND rule.value ->> '$.is'=?4)
                     OR (rule.value ->> '$.field'='asked_about' AND rule.value ->> '$.is'=?5)
                     OR (rule.value ->> '$.field'='asked_version' AND rule.value ->> '$.is'=?6)
                   )
               )=3",
        )?;
        let other_binding = client.bound_sequence.as_deref().filter(|_| !client.matching_question);
        Ok(q.query_map(
            params![
                self.ws,
                client.id,
                purpose,
                self.kind,
                self.id,
                self.version,
                json!(EMAIL_CHANNELS).to_string(),
                other_binding
            ],
            |r| r.get(0),
        )?
        .collect::<rusqlite::Result<_>>()?)
    }
}

struct Reconcile;

#[async_trait::async_trait]
impl Subscriber for Reconcile {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = e.workspace_id.as_deref() else { return Ok(()) };
        if k.ops().get("objects.update").is_none() {
            return Ok(());
        }
        let can_stop = k.ops().get("outreach.stop").is_some();
        let letter = match (e.topic.as_str(), e.kind.as_str()) {
            ("careers_reviews", "profile" | "papers") => None,
            ("outreach_sequences", "updated") if can_stop => Some(e.entity_id.as_str()),
            _ => return Ok(()),
        };
        let review = match letter {
            Some(id) => k.db().read(|db| Review::for_letter(db, ws, id))?,
            None => Review::from_event(ws, e.entity_id.clone(), e.kind.clone(), &e.data, e.at)?,
        };
        let Some(review) = review else { return Ok(()) };
        let c = k.ctx(Actor::system("market"), Some(ws));
        let Some(mut client) = c.read(|db| review.client(db))? else { return Ok(()) };
        let ctx = |expected: Client, letter: Option<String>| {
            let review = review.clone();
            c.clone().with_write_check(move |db| {
                let current = review.client(db)?.as_ref() == Some(&expected);
                let still_waiting = match &letter {
                    Some(id) if current => review.waiting_letters(db, &expected)?.contains(id),
                    _ => true,
                };
                if !current || !still_waiting {
                    return Err(Error::conflict("This record changed since you opened it."));
                }
                Ok(())
            })
        };
        if can_stop {
            // Retire the letter before clearing the question. If the process stops between
            // calls, the event can resume with the letter already stopped.
            for id in c.read(|db| review.waiting_letters(db, &client))? {
                if letter.is_some_and(|only| only != id) {
                    continue;
                }
                ctx(client.clone(), Some(id.clone()))
                    .call(
                        "outreach.stop",
                        json!({"id": id, "reason": "The candidate approved exactly this version."}),
                    )
                    .await?;
            }
        }
        if letter.is_some() {
            return Ok(());
        }
        if !client.matching_question && c.read(|db| review.before_profile_binding(db, &client))? {
            // Record the exact card before moving so a replay can finish after either write.
            let bound = ctx(client.clone(), None)
                .call(
                    "objects.update",
                    json!({
                        "id": client.id, "version": client.version,
                        "fields": {"asked": "profile", "asked_about": review.id, "asked_version": review.version}
                    }),
                )
                .await?;
            client.version = serde_json::from_value(bound["version"].clone())?;
            client.matching_question = true;
        }
        if !client.matching_question {
            return Ok(());
        }
        let client = if review.kind == "profile" && client.state == "joining" {
            // Move it first. A retry after this step still has the exact pending question to clear.
            let moved = ctx(client.clone(), None)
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
        ctx(client.clone(), None)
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
    s.subscribe("market.candidate_review", &["careers_reviews", "outreach_sequences"], Reconcile);
}
