//! Candidate consent still applies when outreach or the inbox is called directly.

mod common;

use chausar_connect::{
    attach::Attached,
    inbox::{EmailSend, SendGuard},
};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, HOUR, Result, testkit::START};
use common::{Make, World, post::Post};
use serde_json::{Value, json};

const CANDIDATE: &str = "asha@mail.example";
const EMPLOYER: &str = "recruiter@orbitlabs.example";
const OPPORTUNITY: &str = "opp_orbit";
const SUBJECT: &str = "Product Manager role";
const TEXT: &str = "Hello, I would like to discuss the Product Manager role.";

async fn desk() -> (World, Post, String) {
    let inbox = Post::default();
    let w = Make { post: Some(inbox.clone()), at: Some(START + 6 * HOUR), ..Default::default() }.go().await;
    let candidate = w.person("Asha Nair", "+447700900142").await;
    (w, inbox, candidate)
}

fn hiring_opportunity(w: &World, candidate: &str, contact: &str) {
    let ws = w.c.workspace().unwrap();
    w.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO careers_opportunities(id,workspace_id,candidate_id,company,title,posting_key,state,contact_email,created_at,updated_at)
                 VALUES(?,?,?,'Orbit Labs',?,'orbit-product','accepted',?,?,?)",
                params![OPPORTUNITY, ws, candidate, SUBJECT, contact, tx.now, tx.now],
            )?;
            Ok(())
        })
        .unwrap();
}

fn message(to: &str, kind: &str, id: &str, step: Value) -> Value {
    json!({
        "recipient": { "address": to, "channel": "gmail" },
        "from": { "connection_id": "con_one" },
        "purpose": "direct",
        "about": { "type": kind, "id": id },
        "timezone": "UTC",
        "steps": [step]
    })
}

fn approve(sequence: &Value) -> Value {
    let step = &sequence["steps"][0];
    json!({ "id": sequence["id"], "step": step["id"], "fingerprint": step["fingerprint"] })
}

fn last_look(w: &World, to: &str, email: &EmailSend<'_>) -> Result<()> {
    let guard = w.k.ext::<SendGuard>().unwrap();
    w.k.db().read(|db| (guard.0)(&w.c, db, "gmail", to, Some("direct"), Some(email)))
}

#[tokio::test(flavor = "multi_thread")]
async fn generic_outreach_and_a_fresh_inbox_thread_require_the_candidates_yes() {
    let (w, inbox, candidate) = desk().await;
    hiring_opportunity(&w, &candidate, EMPLOYER);
    let input = message(EMPLOYER, "opportunity", OPPORTUNITY, json!({ "text": TEXT, "subject": SUBJECT }));
    let sequence = w.ok("outreach.start", input.clone()).await;
    let one = approve(&sequence);
    let e = w.no("outreach.approve", one.clone()).await;
    assert_eq!(e.code, Code::NotAllowedNow);
    assert_eq!(e.data.unwrap()["block"], "yes_missing");
    let bulk = w.ok("outreach.approve_many", json!({ "messages": [one] })).await;
    assert_eq!(bulk["approved"], 0, "{bulk}");
    assert_eq!(bulk["results"][0]["problem"]["data"]["block"], "yes_missing");

    let e = w
        .no(
            "inbox.send",
            json!({
                "to": EMPLOYER, "channel": "gmail", "key": "direct-employer", "from": input["from"],
                "purpose": "direct", "about": input["about"], "text": TEXT, "subject": SUBJECT
            }),
        )
        .await;
    assert_eq!(e.code, Code::Denied);
    assert!(e.data.unwrap()["blocks"].as_array().unwrap().iter().any(|b| b["code"] == "yes_missing"));

    let key = format!("outreach:{}:0", sequence["steps"][0]["id"].as_str().unwrap());
    let mut email = EmailSend {
        key: &key,
        from: "con_one",
        thread: "fresh-thread",
        about: Some(("opportunity", OPPORTUNITY)),
        subject: SUBJECT,
        text: TEXT,
        attachments: &[],
    };
    let e = last_look(&w, EMPLOYER, &email).unwrap_err();
    assert_eq!(e.data.unwrap()["block"], "yes_missing");
    let inline = [None];
    email.attachments = &inline;
    let e = last_look(&w, EMPLOYER, &email).unwrap_err();
    assert_eq!(e.data.unwrap()["block"], "cannot_go");
    assert!(e.message.contains("attachments"));
    assert!(inbox.left(EMPLOYER).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn scheduled_outreach_rechecks_consent_after_an_opportunity_becomes_known() {
    let (w, inbox, candidate) = desk().await;
    let due = w.now() + HOUR;
    let sequence = w
        .ok(
            "outreach.start",
            message(
                EMPLOYER,
                "opportunity",
                OPPORTUNITY,
                json!({
                    "at": due, "text": TEXT, "subject": SUBJECT
                }),
            ),
        )
        .await;
    let approved = w.ok("outreach.approve", approve(&sequence)).await;
    assert_eq!(approved["steps"][0]["state"], "approved");
    // The owner approved this before the workspace knew the hiring opportunity.
    hiring_opportunity(&w, &candidate, EMPLOYER);

    w.later(due - w.now()).await;
    let current = w.ok("outreach.get", json!({ "id": sequence["id"] })).await;
    assert_eq!(current["steps"][0]["state"], "draft", "{current}");
    assert_eq!(current["reason"], "The candidate has not approved this exact email.");
    assert!(inbox.0.lock().unwrap().all.iter().all(|m| m.to != EMPLOYER));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_file_can_go_to_the_candidate_but_not_a_known_employer_contact() {
    let (w, _, candidate) = desk().await;
    let file = w.ok("documents.make", json!({ "path": "notes.txt", "content": "Your notes" })).await;
    let sequence = w.ok("outreach.start", message(CANDIDATE, "candidate", &candidate, json!({
        "text": "Hello Asha, your notes are attached.", "subject": "Your notes", "files": [file["id"]]
    }))).await;
    let approved = w.ok("outreach.approve", approve(&sequence)).await;
    let step = &approved["steps"][0];
    let id = step["id"].as_str().unwrap();
    // The fake inbox calls preflight only. Put the approved step in flight to test the real last look.
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE outreach_steps SET state='sending' WHERE id=?", [id])?;
            Ok(())
        })
        .unwrap();
    let key = format!("outreach:{id}:0");
    let approved_file: Attached = serde_json::from_value(step["files"][0].clone()).unwrap();
    let attachments = [Some(approved_file.clone())];
    let mut email = EmailSend {
        key: &key,
        from: "con_one",
        thread: "fresh-thread",
        about: Some(("candidate", &candidate)),
        subject: step["subject"].as_str().unwrap(),
        text: step["text"].as_str().unwrap(),
        attachments: &attachments,
    };
    last_look(&w, CANDIDATE, &email).unwrap();
    email.attachments = &[];
    assert_eq!(last_look(&w, CANDIDATE, &email).unwrap_err().code, Code::NotAllowedNow);
    let inline = [None];
    email.attachments = &inline;
    assert_eq!(last_look(&w, CANDIDATE, &email).unwrap_err().code, Code::NotAllowedNow);
    let changed = [Some(Attached { sha256: chausar_careers::text::sha("Fake notes"), ..approved_file })];
    email.attachments = &changed;
    assert_eq!(last_look(&w, CANDIDATE, &email).unwrap_err().code, Code::NotAllowedNow);

    // Even an apparent self-address is no exemption when it belongs to the known hiring contact.
    hiring_opportunity(&w, &candidate, CANDIDATE);
    email.attachments = &attachments;
    let e = last_look(&w, CANDIDATE, &email).unwrap_err();
    assert_eq!(e.data.unwrap()["block"], "cannot_go");
    assert!(e.message.contains("attachments"));
}
