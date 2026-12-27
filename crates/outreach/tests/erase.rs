//! A client leaves: `outreach.forget_about` takes what outreach holds about their records out, keeps
//! the figures, puts nobody on a never-write list and lifts nobody from one.

mod common;
use chausar_kernel::rusqlite::types::ValueRef;
use chausar_kernel::testkit;
use common::{Desk, Mode};
use serde_json::{Value, json};

struct World {
    a: String,
    b: String,
    ravi: String,
    asha_a: String,
    asha_b: String,
}
async fn person(d: &Desk, name: &str) -> String {
    d.ok("objects.create", json!({ "type": "person", "fields": { "name": name } })).await["id"]
        .as_str()
        .unwrap()
        .to_string()
}
async fn write(d: &Desk, about: &str, to: &str, name: &str, subject: &str, text: &str) -> String {
    let p = json!({
        "recipient": { "name": name, "address": to, "channel": "gmail" }, "purpose": "outreach",
        "about": { "type": "person", "id": about }, "from": { "connection_id": "con_mail" },
        "steps": [{ "subject": subject, "text": text }, { "working_days": 2, "text": format!("{text} Second note.") }]
    });
    d.ok("outreach.start", p).await["id"].as_str().unwrap().to_string()
}
/// Client A's customers: Ravi (only A writes to him) and Asha (client B writes to her too).
async fn world(d: &Desk) -> World {
    let (a, b) = (person(d, "Meera Customer").await, person(d, "Oak Customer").await);
    let ravi = write(d, &a, "ravi.nair@example.com", "Ravi Nair", "Teak cabinet details", &format!("Hello Ravi, your teak cabinet is ready for collection. {}", "Zephyrine filler sentence about delivery, payment terms, storage fees, collection hours and what to bring along. ".repeat(6))).await;
    let asha_a = write(
        d,
        &a,
        "asha@example.com",
        "Asha Rao",
        "Walnut shelf details",
        "Hello Asha, your walnut shelf is ready for collection.",
    )
    .await;
    let asha_b = write(
        d,
        &b,
        "asha@example.com",
        "Asha Rao",
        "Oak table",
        "Hello Asha, your oak table is ready for collection.",
    )
    .await;
    for id in [&ravi, &asha_a, &asha_b] {
        d.send_next(id, 1).await;
    }
    World { a, b, ravi, asha_a, asha_b }
}
/// Every table, every column: which of these words are still anywhere in the database.
fn found(d: &Desk, needles: &[&str]) -> Vec<String> {
    d.k.db()
        .read(|c| {
            let tables: Vec<String> = c
                .prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut hits = vec![];
            for t in tables {
                let Ok(mut q) = c.prepare(&format!("SELECT * FROM \"{t}\"")) else { continue };
                let n = q.column_count();
                let Ok(mut rows) = q.query([]) else { continue };
                while let Ok(Some(r)) = rows.next() {
                    for i in 0..n {
                        let text = match r.get_ref(i) {
                            Ok(ValueRef::Text(b)) | Ok(ValueRef::Blob(b)) => {
                                String::from_utf8_lossy(b).to_lowercase()
                            }
                            _ => continue,
                        };
                        for needle in needles {
                            if text.contains(&needle.to_lowercase()) {
                                hits.push(format!("{t}: {needle}"));
                            }
                        }
                    }
                }
            }
            hits.sort();
            hits.dedup();
            Ok(hits)
        })
        .unwrap()
}
const A_ONLY: &[&str] = &[
    "ravi.nair@example.com",
    "Ravi Nair",
    "teak cabinet",
    "Teak cabinet details",
    "walnut shelf",
    "Walnut shelf details",
    "Friday suits me",
    "Zephyrine filler",
];
async fn figures(d: &Desk, w: &World) -> Value {
    // What a report or the bill goes by. What was still waiting is stopped on purpose, so how many
    // wait and how they ended are not among these: counts, dates and purposes are.
    let a = d.ok("outreach.about", json!({ "type": "person", "id": w.a })).await;
    let mut each: Vec<Value> = a["sequences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| json!({ "id": s["id"], "purpose": s["purpose"], "sent": s["sent"], "last_sent_at": s["last_sent_at"] }))
        .collect();
    each.sort_by_key(|v| v["id"].to_string());
    json!({
        "a": { "sent": a["sent"], "last_sent_on": a["last_sent_on"], "each": each },
        "b": d.ok("outreach.about", json!({ "type": "person", "id": w.b })).await,
        "health": d.ok("outreach.health", json!({})).await["sent_today"],
        "sends": d.sql::<i64>("SELECT count(*) FROM outreach_sends"),
        "sent_steps": d.sql::<i64>("SELECT count(*) FROM outreach_steps WHERE state='sent'"),
        "sent_steps_by_day": d.sql::<String>("SELECT group_concat(sent_at) FROM (SELECT sent_at FROM outreach_steps WHERE state='sent' ORDER BY sent_at)"),
    })
}
fn forget(about: &[&str]) -> Value {
    json!({ "about": about.iter().map(|i| json!({ "type": "person", "id": i })).collect::<Vec<_>>() })
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_about_the_records_is_nowhere_and_the_figures_are_the_same() {
    let d = Desk::new().await;
    let w = world(&d).await;
    // Ravi answered.
    let s = d.get(&w.ravi).await;
    d.inbox.receive(
        &d.k,
        "ravi.nair@example.com",
        s["thread_id"].as_str(),
        "Friday suits me, thank you. Ravi Nair",
        json!({}),
    );
    d.until("answered", |v| v["state"] == "replied", &w.ravi).await;
    d.settle_down().await;
    assert!(!found(&d, A_ONLY).is_empty(), "the setup should hold their words first");
    let before = figures(&d, &w).await;
    let mut threads =
        vec![d.get(&w.ravi).await["thread_id"].clone(), d.get(&w.asha_a).await["thread_id"].clone()];
    threads.sort_by_key(|v| v.to_string());
    let b_before = d.get(&w.asha_b).await;
    let out = d.ok("outreach.forget_about", forget(&[&w.a])).await;
    d.settle_down().await;
    assert_eq!(
        (out["records"].clone(), out["sequences"].clone(), out["cleared"].clone()),
        (json!(1), json!(2), json!(2)),
        "{out:#}"
    );
    assert_eq!(out["by_about"], json!([{ "type": "person", "sequences": 2, "messages": 4 }]), "{out:#}");
    let kinds: Vec<&str> =
        out["removed"].as_array().unwrap().iter().map(|c| c["kind"].as_str().unwrap()).collect();
    for k in ["addresses", "names", "subjects", "texts", "replies", "receipt_details"] {
        assert!(kinds.contains(&k), "{k} in {out:#}");
    }
    let mut said: Vec<Value> = out["threads"].as_array().unwrap().clone();
    said.sort_by_key(|v| v.to_string());
    assert_eq!(said, threads, "the inbox is told which conversations were theirs: {out:#}");
    // Nothing of what only they held is in any table.
    assert_eq!(found(&d, A_ONLY), Vec::<String>::new());
    // The shared address is still the other client's, whole: sequence, words and receipt.
    assert_eq!(d.get(&w.asha_b).await, b_before);
    assert_eq!(found(&d, &["oak table"]).iter().filter(|h| h.starts_with("outreach_steps")).count(), 1);
    let own: i64 = d.sql("SELECT count(*) FROM outreach_sequences WHERE address='asha@example.com'");
    assert_eq!(own, 1);
    let receipts: i64 = d.sql("SELECT count(*) FROM receipts WHERE request LIKE '%oak table%' AND request LIKE '%asha@example.com%'");
    assert_eq!(receipts, 1, "the other client's receipt is whole");
    // What each kept: purpose, how it ended, the counts. The figures come out the same.
    assert_eq!(figures(&d, &w).await, before);
    let g = d.get(&w.ravi).await;
    assert_eq!(
        (g["state"].as_str(), g["ended_by"].as_str(), g["recipient"]["address"].as_str()),
        (Some("replied"), Some("reply"), Some("[removed]")),
        "{g:#}"
    );
    // Said again, nothing more happens.
    let again = d.ok("outreach.forget_about", forget(&[&w.a])).await;
    assert_eq!((again["cleared"].clone(), again["removed"].clone()), (json!(0), json!([])), "{again:#}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_waiting_is_stopped_and_what_may_have_gone_is_named_and_left() {
    let d = Desk::new().await;
    let a = person(&d, "Meera Customer").await;
    let waiting = write(
        &d,
        &a,
        "dev.patel@example.com",
        "Dev Patel",
        "Chair",
        "Hello Dev, your chair is nearly ready.",
    )
    .await;
    d.send_next(&waiting, 1).await;
    d.approve(&waiting, 2).await;
    // A message that left without an answer: nobody knows.
    d.inbox.mode(Mode::Loses);
    let lost = write(
        &d,
        &a,
        "leela.menon@example.com",
        "Leela Menon",
        "Lamp",
        "Hello Leela, your lamp is nearly ready.",
    )
    .await;
    d.approve(&lost, 1).await;
    d.to_next(&lost).await;
    d.until("it to be unknown", |v| v["steps"][0]["state"] == "uncertain", &lost).await;
    let out = d.ok("outreach.forget_about", forget(&[&a])).await;
    d.settle_down().await;
    assert_eq!((out["stopped"].clone(), out["cleared"].clone()), (json!(1), json!(1)), "{out:#}");
    assert_eq!(
        out["not_touched"],
        json!([{ "sequence_id": lost, "step": 1, "why": "uncertain" }]),
        "{out:#}"
    );
    let s = d.get(&waiting).await;
    assert_eq!(
        (s["state"].as_str(), s["ended_by"].as_str(), s["steps"][1]["state"].as_str()),
        (Some("stopped"), Some("by_hand"), Some("cancelled")),
        "{s:#}"
    );
    assert_eq!(found(&d, &["dev.patel@example.com", "Dev Patel", "chair is nearly"]), Vec::<String>::new());
    // The one nobody is sure about is whole, and the answer says so.
    let l = d.get(&lost).await;
    assert_eq!(l["steps"][0]["text"], "Hello Leela, your lamp is nearly ready.");
    assert_eq!(l["recipient"]["address"], "leela.menon@example.com");
    // Once a person says what happened, it can go too.
    d.ok("outreach.settle", json!({ "id": lost, "step": "1", "sent": false })).await;
    let out = d.ok("outreach.forget_about", forget(&[&a])).await;
    assert_eq!((out["cleared"].clone(), out["not_touched"].clone()), (json!(1), json!([])), "{out:#}");
    assert!(found(&d, &["leela.menon@example.com", "your lamp"]).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn somebody_who_said_stop_stays_stopped_for_every_client() {
    let d = Desk::new().await;
    let w = world(&d).await;
    let s = d.get(&w.ravi).await;
    d.inbox.receive(
        &d.k,
        "ravi.nair@example.com",
        s["thread_id"].as_str(),
        "Please stop writing to me.",
        json!({}),
    );
    d.until("a stop", |v| v["state"] == "stopped", &w.ravi).await;
    d.settle_down().await;
    let listed = d.ok("suppression.list", json!({})).await;
    let before = listed["entries"].as_array().unwrap().len();
    assert!(before >= 1, "{listed:#}");
    d.ok("outreach.forget_about", forget(&[&w.a])).await;
    // Nobody was added, nobody was lifted, and the address is gone from the sequence.
    let after = d.ok("suppression.list", json!({})).await;
    assert_eq!(after["entries"].as_array().unwrap().len(), before, "{after:#}");
    assert_eq!(d.get(&w.ravi).await["recipient"]["address"], "[removed]");
    // Another client's new message to him is still refused.
    let c = person(&d, "Third Customer").await;
    let e = d
        .err(
            "outreach.start",
            json!({
                "recipient": { "name": "Ravi", "address": "ravi.nair@example.com", "channel": "gmail" }, "purpose": "outreach",
                "about": { "type": "person", "id": c }, "from": { "connection_id": "con_mail" },
                "steps": [{ "subject": "A note", "text": "Hello Ravi, a note from somebody else." }]
            }),
        )
        .await;
    assert!(
        format!("{e:?}").to_lowercase().contains("stop")
            || format!("{e:?}").contains("suppress")
            || format!("{e:?}").contains("contact"),
        "{e:?}"
    );
    assert!(
        d.ok("suppression.check", json!({ "addresses": ["ravi.nair@example.com"] }))
            .await
            .to_string()
            .contains("ravi.nair@example.com")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reply_that_comes_later_to_a_removed_thread_brings_nothing_back() {
    let d = Desk::new().await;
    let w = world(&d).await;
    let thread = d.get(&w.ravi).await["thread_id"].clone();
    d.ok("outreach.forget_about", forget(&[&w.a])).await;
    let removed = d.get(&w.ravi).await;
    let new = d.inbox.receive(
        &d.k,
        "ravi.nair@example.com",
        thread.as_str(),
        "Actually, could you do Saturday?",
        json!({}),
    );
    d.settle_down().await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    d.settle_down().await;
    let after = d.get(&w.ravi).await;
    assert_eq!(after["state"], removed["state"], "{after:#}");
    assert_eq!(
        (after["recipient"]["address"].clone(), after["steps"][0]["text"].clone()),
        (json!("[removed]"), json!("[removed]"))
    );
    assert!(after["recipient"]["name"].is_null() && after["thread_id"].is_null(), "{after:#}");
    // No sequence, message or copy was made from it.
    let n: i64 = d.sql("SELECT count(*) FROM outreach_sequences WHERE address NOT IN ('[removed]')");
    assert_eq!(n, 1, "only the other client's");
    // The inbox's own note of the new message is the inbox's (events) and is not ours to take back;
    // nothing outreach holds, and nothing in the records, has them again.
    let back: Vec<String> =
        found(&d, &["teak cabinet", "walnut shelf", "Ravi Nair", "ravi.nair@example.com", "Saturday"])
            .into_iter()
            .filter(|h| !h.starts_with("events:") && !h.starts_with("jobs:") && !h.starts_with("job_steps:"))
            .filter(|h| !h.starts_with("outreach_replies:"))
            .collect();
    // Outreach reads every new message, as it does from anybody. This one is its own row: it is not
    // tied to anything removed, and nothing else was made from it.
    let tied: i64 =
        d.sql(&format!("SELECT count(*) FROM outreach_replies WHERE id='{new}' AND sequence_id IS NOT NULL"));
    assert_eq!(tied, 0);
    let rows: i64 = d.sql("SELECT count(*) FROM outreach_replies WHERE address LIKE '%ravi.nair%'");
    assert_eq!(rows, 1, "only the new message");
    assert_eq!(back, Vec::<String>::new());
    assert!(d.inbox.left().len() == 3, "nothing more was sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_needs_a_yes_for_exactly_these_records() {
    let d = Desk::new().await;
    let w = world(&d).await;
    let agent = testkit::agent(&d.k, "agt_1");
    let e = agent.call("outreach.forget_about", forget(&[&w.a])).await.unwrap_err();
    let yes = e.data.clone().unwrap()["approval_id"].as_str().unwrap_or_default().to_string();
    assert!(!yes.is_empty(), "{e:?}");
    assert!(!found(&d, A_ONLY).is_empty(), "nothing happened without the yes");
    let shown = d.ok("approvals.get", json!({ "id": yes })).await;
    assert!(
        shown["summary"].as_str().unwrap().contains("4 messages in 2 sequences about 1 record"),
        "{shown:#}"
    );
    // Something new about these records before the answer: the yes was for something else.
    let seen = chausar_kernel::testkit::seen(&yes);
    write(&d, &w.a, "late@example.com", "Late One", "Late", "Hello, one more for you.").await;
    let e = d
        .owner
        .call("approvals.answer", json!({ "id": yes, "seen": seen, "approve": true }))
        .await
        .unwrap_err();
    assert!(e.message.to_lowercase().contains("changed"), "{e:?}");
    d.settle_down().await;
    assert_eq!(d.ok("approvals.get", json!({ "id": yes })).await["state"], "pending");
    assert!(!found(&d, A_ONLY).is_empty());
    // Asked again, answered, it runs, and the approval itself no longer holds what it was about.
    let e = agent.call("outreach.forget_about", forget(&[&w.a])).await.unwrap_err();
    let yes = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    d.owner
        .call(
            "approvals.answer",
            json!({ "id": yes, "seen": chausar_kernel::testkit::seen(&yes), "approve": true }),
        )
        .await
        .unwrap();
    d.settle_down().await;
    assert_eq!(found(&d, A_ONLY), Vec::<String>::new());
    assert_eq!(found(&d, &["late@example.com", "one more for you"]), Vec::<String>::new());
    let _ = w.b;
    let _ = w.asha_a;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_paired_teammate_may_not_remove_this() {
    use chausar_kernel::{Actor, Role};
    let d = Desk::new().await;
    let w = world(&d).await;
    let mate = d.k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&d.ws));
    let e = mate.call("outreach.forget_about", forget(&[&w.a])).await.unwrap_err();
    assert_eq!(e.code, chausar_kernel::Code::Denied, "{e:?}");
    assert!(!found(&d, A_ONLY).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_answer_counts_by_the_type_each_sequence_is_about() {
    let d = Desk::new().await;
    let client = d
        .ok("objects.create", json!({ "type": "organisation", "fields": { "name": "Meera Textiles" } }))
        .await["id"]
        .as_str()
        .unwrap()
        .to_string();
    let customer = person(&d, "Meera Customer").await;
    write(
        &d,
        &customer,
        "ravi.nair@example.com",
        "Ravi Nair",
        "Teak cabinet details",
        "Hello Ravi, your cabinet is ready.",
    )
    .await;
    let mut letter = json!({
        "recipient": { "name": "Meera", "address": "meera@example.com", "channel": "gmail" }, "purpose": "outreach",
        "about": { "type": "organisation", "id": client }, "from": { "connection_id": "con_mail" },
        "steps": [{ "subject": "Your account", "text": "Hello Meera, a note about your account." }]
    });
    d.ok("outreach.start", letter.clone()).await;
    letter["recipient"]["address"] = json!("meera.second@example.com");
    let out = d
        .ok("outreach.forget_about", json!({ "about": [{ "type": "person", "id": customer }, { "type": "organisation", "id": client }] }))
        .await;
    let mut by = out["by_about"].as_array().unwrap().clone();
    by.sort_by_key(|v| v["type"].to_string());
    assert_eq!(
        by,
        vec![
            json!({ "type": "organisation", "sequences": 1, "messages": 1 }),
            json!({ "type": "person", "sequences": 1, "messages": 2 })
        ],
        "{out:#}"
    );
    assert_eq!((out["sequences"].clone(), out["messages"].clone()), (json!(2), json!(3)), "{out:#}");
}
