//! Shared by the whole-engine tests: one invented person written in through each module's own
//! operations (`forget.rs` forgets them, `transfer.rs` moves them between engines).

#![allow(dead_code)]

use chausar_kernel::{Ctx, Kernel, testkit};
use serde_json::{Value, json};

pub const NAME: &str = "Zéphyrine Ødegård";
pub const HINDI: &str = "ज़ेफ़िरीन ओडेगार्ड";
pub const EMAIL: &str = "zephyrine.odegard@example.test";
pub const PHONE: &str = "+91 98123 45670";
pub const SPACED: &str = "98123 45670";
pub const TELEGRAM: &str = "telegram:7020001";
pub const BYSTANDER: &str = "Annual budget with Ann Kowalczyk from accounts, kowalczyk@example.test";

pub struct Writer<'a> {
    pub c: &'a Ctx,
    pub failed: Vec<String>,
}
impl Writer<'_> {
    pub async fn w(&mut self, module: &str, op: &str, v: Value) -> Value {
        match self.c.call(op, v).await {
            Ok(out) => out,
            Err(e) => {
                self.failed.push(format!("{module}: {op}: {:?} {}", e.code, e.message));
                Value::Null
            }
        }
    }
}

/// A Gmail connection marked ready in the database, with no account behind it; nothing polls it.
pub fn mailbox(k: &Kernel) {
    use chausar_connect::connection::{self, ConnectionEvent, ConnectionMachine};
    let ws = testkit::first_workspace(k);
    k.db()
        .write(|tx| {
            let c = connection::create(
                tx,
                &ws,
                "gmail",
                "desk@studio.example",
                chausar_connect::manifest::SignInKind::Oauth,
                &json!({}),
            )?;
            tx.advance::<ConnectionMachine>(&c.id, ConnectionEvent::Start, None)?;
            let c = connection::get(tx, &ws, &c.id)?;
            let who = chausar_connect::connector::Identity {
                id: "desk@studio.example".into(),
                name: "Desk".into(),
                email: Some("desk@studio.example".into()),
                handle: None,
            };
            connection::ready(tx, &c, &who, None)?;
            tx.execute("DELETE FROM jobs WHERE kind='connect.poll'", [])?;
            Ok(())
        })
        .unwrap();
}

/// What `person` wrote that the tests look at again.
pub struct Written {
    pub person: String,
    pub sequence: String,
    pub candidate: String,
    pub consents: Vec<String>,
    pub bystander: Value,
    pub other: Value,
}
/// The person, a bystander and their records, through every module's own operations.
pub async fn person(w: &mut Writer<'_>) -> Written {
    // business: the person, the same person as a lead under their Devanagari name, and a bystander.
    let p = w
        .w(
            "business",
            "objects.create",
            json!({"type": "customer", "fields": {"name": NAME, "email": EMAIL, "phone": PHONE}}),
        )
        .await;
    let pid = p["id"].as_str().unwrap_or_default().to_string();
    w.w("business", "objects.create", json!({"type": "lead", "fields": {"name": HINDI, "email": EMAIL}}))
        .await;
    let other = w.w("business", "objects.create", json!({"type": "customer", "fields": {"name": "Ann Kowalczyk", "email": "kowalczyk@example.test"}})).await;

    // agents
    w.w("agents", "memory.save", json!({"text": format!("{NAME} prefers calls on {SPACED} after six"), "about": json!({"type": "customer", "id": pid})})).await;
    let bystander = w.w("agents", "memory.save", json!({"text": BYSTANDER})).await;
    w.w("agents", "tasks.create", json!({"title": format!("Call {NAME}"), "brief": format!("Write to {EMAIL} first"), "about": json!({"type": "customer", "id": pid})})).await;
    w.w(
        "agents",
        "conversations.create",
        json!({"title": format!("About {NAME}"), "about": json!({"type": "customer", "id": pid})}),
    )
    .await;

    // connect
    w.w("connect", "inbox.draft", json!({"to": EMAIL, "channel": "gmail", "subject": "Hello", "text": format!("Dear {NAME}, call me on {SPACED}."), "key": "forget-test-1"})).await;

    // files
    w.w(
        "files",
        "files.write",
        json!({"path": "clients/zephyrine.md", "text": format!("{NAME}\n{EMAIL}\n{SPACED}\n")}),
    )
    .await;

    // content: the address as a JSON key
    w.w("content", "content.project_save", json!({"kind": "design", "title": format!("Brochure for {NAME}"), "body": {EMAIL: {"note": "send the brochure"}}})).await;

    // outreach: consents (Telegram and email) and a published sequence
    let mut consents = vec![];
    for (address, channel) in [(TELEGRAM, "telegram"), (EMAIL, "email")] {
        let consent = w.w("outreach", "consent.record", json!({"address": address, "about": json!({"type": "customer", "id": pid}), "purpose": "updates", "channel": channel, "granted": true, "evidence": {"source": "paper:2026-12-01", "text": format!("{NAME} said yes")}})).await;
        consents.push(consent["id"].as_str().unwrap_or_default().to_owned());
    }
    let sequence = w.w("outreach", "outreach.start", json!({"recipient": {"name": NAME, "address": EMAIL, "channel": "gmail"}, "purpose": "outreach", "steps": [{"subject": "Following up", "text": format!("Hello {NAME}"), "after_days": 0}]})).await;

    // careers
    let candidate = w
        .w(
            "careers",
            "careers.candidate_create",
            json!({"name": NAME, "email": EMAIL, "phone": PHONE, "is_test": true}),
        )
        .await;

    // workflows
    w.w(
        "workflows",
        "workflows.save",
        json!({"title": format!("Onboard {NAME}"), "description": format!("For {EMAIL}")}),
    )
    .await;

    // dashboards
    let t = w.w("dashboards", "dashboards.templates", json!({})).await;
    let d = w.w("dashboards", "dashboards.from_template", json!({"template": t[0]["id"]})).await;
    w.w(
        "dashboards",
        "dashboards.comment",
        json!({"id": d["id"], "text": format!("Ask {NAME} about this, {EMAIL}")}),
    )
    .await;

    Written {
        person: pid,
        sequence: sequence["id"].as_str().unwrap_or_default().to_owned(),
        candidate: candidate["id"].as_str().unwrap_or_default().to_owned(),
        consents,
        bystander,
        other,
    }
}
