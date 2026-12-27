//! Exercise the installed employer workflow when the inbox cannot verify senders.

use super::{modules, playbook, shown};
use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::{Clock, Code, Ctx, HOUR, Migration, Module, Setup, testkit};
use chausar_market::check::{self, senders::Senders, standins};
use chausar_market::format::DEFAULT_TODAY;
use serde_json::{Value, json};
use std::time::Duration;

const RECIPIENT: &str = "dev@orbitlabs.example";

#[derive(Default)]
struct MailWithoutSenderVerifier(Senders);

impl Module for MailWithoutSenderVerifier {
    fn name(&self) -> &'static str {
        "sandbox_mail_without_sender_verifier"
    }

    fn migrations(&self) -> Vec<Migration> {
        self.0.migrations()
    }

    fn register(&self, s: &mut Setup) {
        // Use the same local inbox operations while keeping the provider attestation out of this engine.
        let mut sandbox = Setup::default();
        std::mem::swap(&mut s.ops, &mut sandbox.ops);
        self.0.register(&mut sandbox);
        std::mem::swap(&mut s.ops, &mut sandbox.ops);
    }
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|error| panic!("{op}: {error:?}"))
}

async fn with_state(c: &Ctx, id: &Value, state: &str) -> Value {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let record = call(c, "objects.get", json!({"id": id})).await;
            if record["state"] == state {
                break record;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{id} never reached {state}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_can_confirm_the_saved_draft_and_its_reply_reaches_the_desk() {
    let mut assembly = Vec::new();
    for module in modules() {
        match module.name() {
            "files" => assembly.push(Box::new(standins::Files(module)) as Box<dyn Module>),
            "careers" => assembly.push(Box::new(standins::Careers(module))),
            "content" => assembly.push(Box::new(standins::Library(module))),
            name if standins::MODULES.contains(&name) => assembly.push(module),
            _ => {}
        }
    }
    assembly.push(Box::<MailWithoutSenderVerifier>::default());
    assembly.push(Box::new(standins::Printer));
    assembly.extend(standins::model());

    let home = testkit::temp_home();
    let day = chausar_market::show::day(DEFAULT_TODAY).unwrap();
    let k = testkit::open(home, Clock::manual(day * 24 * HOUR + 10 * HOUR), assembly);
    k.start().await.unwrap();
    assert!(k.ext::<SenderAuthentication>().is_none());

    // Reuse the ordinary candidate story up to the new handoff, before its verified-email path.
    let mut files = playbook();
    files.retain(|name, _| !name.starts_with("tests/") || name == "tests/the-story.yaml");
    let story = files.get_mut("tests/the-story.yaml").unwrap();
    story.truncate(story.find("  # The exact employer draft already exists").expect("draft checkpoint"));
    let last_expect = story.rfind("      expect: {}").unwrap();
    story.insert_str(last_expect, "      choices: {\"owner_question\": \"noted\"}\n");
    let report = check::check(&k, &files, &[]).await;
    let result = report.scenarios.iter().find(|s| s.id == "the-story").expect("the draft story ran");
    assert_eq!((result.failed, result.blocked), (0, 0), "{}", shown(&report));

    let c = testkit::owner(&k);
    let found = call(
        &c,
        "objects.query",
        json!({"type": "js_email", "where": [
            {"field": "to_email", "op": "eq", "value": RECIPIENT}
        ]}),
    )
    .await;
    assert_eq!(found["rows"].as_array().unwrap().len(), 1, "{found}");
    let email = &found["rows"][0];
    let fields = &email["fields"];
    assert_eq!(email["state"], "drafted");
    assert!(fields["question"].is_null());
    assert!(fields["question_sequence"].is_null());
    let draft = call(&c, "outreach.get", json!({"id": fields["sequence"]})).await;
    let step = &draft["steps"][0];
    assert_eq!(step["text"], fields["text"]);
    assert_eq!(step["subject"], fields["subject"]);
    assert_eq!(draft["recipient"]["address"], RECIPIENT);
    let fingerprint = if fields["step"].is_null() { &draft["fingerprint"] } else { &step["fingerprint"] };
    assert_eq!(&fields["fingerprint"], fingerprint);
    let target = json!({
        "sequence_id": draft["id"], "step": fields["step"], "fingerprint": fields["fingerprint"]
    });
    assert_eq!(c.call("careers.approach_question", target.clone()).await.unwrap_err().code, Code::Conflict);
    let release = json!({"id": draft["id"], "step": step["id"], "fingerprint": step["fingerprint"]});
    assert_eq!(c.call("outreach.approve", release).await.unwrap_err().code, Code::NotAllowedNow);
    assert_eq!(call(&c, "sandbox.outbox", json!({"to": RECIPIENT})).await["count"], 0);

    let mut direct = target.clone();
    direct["direct"] = true.into();
    let question = call(&c, "careers.approach_question", direct).await;
    let quote = format!("Yes {}", question["code"].as_str().unwrap());
    k.clock().advance(1);
    let client = fields["client"].as_str().map_or(&fields["client"]["id"], |_| &fields["client"]);
    let client = call(&c, "objects.get", json!({"id": client})).await;
    assert_ne!(client["fields"]["asked"], "email");
    let words = call(
        &c,
        "careers.statement_add",
        json!({
            "candidate_id": client["fields"]["candidate"], "kind": "call", "text": quote,
        }),
    )
    .await;
    let mut approved = target;
    approved["question_id"] = question["id"].clone();
    approved["statement_id"] = words["id"].clone();
    approved["quote"] = quote.into();
    let approved = call(&c, "careers.approach_approve", approved).await;
    with_state(&c, &email["id"], "agreed").await;

    // Move the manual clock to the time Outreach chose, if the email is waiting for that time.
    if let Some(due) = approved["steps"][0]["due_at"].as_i64().filter(|at| *at > k.now()) {
        k.clock().advance(due - k.now());
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let out = call(&c, "sandbox.outbox", json!({"to": RECIPIENT})).await;
            if out["count"] == 1 {
                assert_eq!(out["messages"][0]["meta"]["from"], "con_nisha");
                assert_eq!(out["messages"][0]["text"], fields["text"]);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the reviewed email left the candidate's sandbox mailbox");

    let model = k.ext::<standins::Model>().unwrap();
    model.set(serde_json::from_value(json!([
        {"when": "- not_now:", "data": {"intent": "not_now", "summary": "They can talk next month.", "asks_to_stop": false}}
    ])).unwrap());
    let reply = call(
        &c,
        "sandbox.receive",
        json!({
            "from": RECIPIENT, "text": "Thank you for writing. Could we talk next month?"
        }),
    )
    .await;
    let record = with_state(&c, &email["id"], "answered").await;
    assert_eq!(record["fields"]["sequence"], draft["id"]);
    assert!(k.db().events_after(0, 100_000).unwrap().iter().any(|e| {
        e.topic == "outreach"
            && e.kind == "heard"
            && e.data["message_id"] == reply["message_id"]
            && e.data["sequence_id"] == draft["id"]
    }));

    k.shutdown().await;
    std::fs::remove_dir_all(k.home().root()).unwrap();
}
