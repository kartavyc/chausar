//! Exercise both installed fee workflows with local mock mail and scripted extraction.

use chausar_connect::inbox::{EmailSend, SendGuard, direct_email::SenderAuthentication};
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Kernel, Migration, Module, Setup, testkit};
use chausar_market::check::{senders::Senders, standins};
use chausar_market::format::{DEFAULT_TODAY, ScriptedReply};
use chausar_market::load;
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

const MAILBOX: &str = "con_fee_desk";
const EMAIL: &str = "leena@practice.example";
const ADDRESS: &str = "14 Lake Road, Pune 411001";
const STATE: &str = "Maharashtra";
const BIND: &str = "playbooks.job_search_fee_bind";

struct LocalMail {
    senders: Senders,
    verified_sender: Option<Arc<Mutex<Option<String>>>>,
}

impl Module for LocalMail {
    fn name(&self) -> &'static str {
        "local_fee_mail"
    }

    fn migrations(&self) -> Vec<Migration> {
        self.senders.migrations()
    }

    fn register(&self, setup: &mut Setup) {
        // Keep the sandbox mailbox operations, with only the verifier specified by the test.
        let mut sandbox = Setup::default();
        std::mem::swap(&mut setup.ops, &mut sandbox.ops);
        self.senders.register(&mut sandbox);
        std::mem::swap(&mut setup.ops, &mut sandbox.ops);
        if let Some(sender) = &self.verified_sender {
            let sender = sender.clone();
            setup.provide(Arc::new(SenderAuthentication(Box::new(move |_, channel, account, message| {
                assert_eq!((channel, account), ("mail", MAILBOX));
                assert!(!message.is_empty());
                sender.lock().unwrap().clone()
            }))));
        }
    }
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn terms(c: &Ctx, amount: i64, sentence: &str) {
    call(
        c,
        "careers.terms_set",
        json!({
            "term": "price", "value": {"minor": amount, "currency": "INR"}, "sentence": sentence,
        }),
    )
    .await;
}

struct Desk {
    c: Ctx,
    home: std::path::PathBuf,
    candidate: Value,
    client: Value,
    say_fee: String,
    replies: String,
}

impl Desk {
    async fn new(verified_sender: Option<Arc<Mutex<Option<String>>>>) -> Self {
        let mut ms: Vec<Box<dyn Module>> = chausar_engine::modules()
            .into_iter()
            .filter_map(|m| match m.name() {
                "files" => Some(Box::new(standins::Files(m)) as Box<dyn Module>),
                "careers" => Some(Box::new(standins::Careers(m))),
                "content" => Some(Box::new(standins::Library(m))),
                name if standins::MODULES.contains(&name) => Some(m),
                _ => None,
            })
            .collect();
        ms.push(Box::new(LocalMail { senders: Senders::default(), verified_sender }));
        ms.push(Box::new(standins::Printer));
        ms.extend(standins::model());
        let home = testkit::temp_home();
        let path = home.root().to_path_buf();
        let today = chausar_market::show::day(DEFAULT_TODAY).unwrap();
        let k = testkit::open(home, Clock::manual(today * 24 * HOUR + 10 * HOUR), ms);
        k.start().await.unwrap();
        let c = testkit::owner(&k);
        call(&c, "sandbox.connect", json!({"ids": [MAILBOX]})).await;
        let files =
            load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../playbooks/job-search-service"))
                .unwrap();
        let answers = json!({
            "business_name": "Practice Desk", "owner_name": "Mira Example", "city": "Pune",
            "desk_mailbox": MAILBOX, "form_link": "https://desk.example/join", "service_fee": "3000",
            "payment_details": "Practice Desk account", "accounts_kept_years": "8"
        });
        let plan = call(&c, "playbooks.preview", json!({"files": files, "answers": answers})).await;
        let inst = call(
            &c,
            "playbooks.install",
            json!({
                "files": files, "answers": answers, "fingerprint": plan["fingerprint"]
            }),
        )
        .await;
        call(&c, "playbooks.activate", json!({"installation": inst["installation"]})).await;
        let workflows = call(&c, "workflows.list", json!({})).await;
        let workflow = |title: &str| {
            workflows["workflows"].as_array().unwrap().iter().find(|w| w["title"] == title).unwrap()["id"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let candidate = call(
            &c,
            "careers.candidate_create",
            json!({
                "name": "Leena Example", "email": EMAIL, "is_test": true
            }),
        )
        .await;
        let desk = call(
            &c,
            "objects.create",
            json!({"type": "js_client", "fields": {
                "name": candidate["name"], "candidate": candidate["id"], "ref": candidate["ref"],
                "email": EMAIL, "service_email_confirmed": true
            }}),
        )
        .await;
        // The fixture starts at an established desk case, after profile and papers.
        c.write(|tx| {
            tx.execute("UPDATE objects SET state='active' WHERE id=?", [desk["id"].as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
        terms(&c, 300000, "Our help costs 3,000 rupees once.").await;
        Self {
            c,
            home: path,
            candidate: candidate["id"].clone(),
            client: desk["id"].clone(),
            say_fee: workflow("Tell a candidate the fee"),
            replies: workflow("Read what a candidate writes"),
        }
    }

    async fn record(&self) -> Value {
        call(&self.c, "objects.get", json!({"id": self.client})).await
    }

    async fn prepare(&self) -> Value {
        let started = call(
            &self.c,
            "workflows.run",
            json!({
                "id": self.say_fee, "input": {"client_id": self.client}
            }),
        )
        .await;
        let id = &started["id"];
        wait_for("finish preparing the fee letter", || async {
            let run = call(&self.c, "workflows.run_get", json!({"id": id})).await;
            assert!(!matches!(run["state"].as_str(), Some("failed" | "waiting" | "cancelled")), "{run:#}");
            (run["state"] == "done").then_some(run)
        })
        .await;
        let record = self.record().await;
        assert_eq!(record["fields"]["asked"], "fee");
        call(&self.c, "outreach.get", json!({"id": record["fields"]["asked_sequence"]})).await
    }

    async fn send(&self) {
        let draft = self.prepare().await;
        call(&self.c, "outreach.approve", approve_draft(&draft)).await;
        wait_for("put the approved letter in the outbox", || async {
            // Outreach schedules the approved question for its next delivery window.
            // Drive that window on the fixture clock without bypassing the send guard.
            let seq = call(&self.c, "outreach.get", json!({"id": draft["id"]})).await;
            let now = self.c.k.now();
            if let Some(at) = seq["next_at"].as_i64().filter(|at| *at > now) {
                self.c.k.clock().advance(at - now + 1);
            }
            let out = call(&self.c, "sandbox.outbox", json!({"to": EMAIL})).await;
            (out["count"] == 1).then_some(out)
        })
        .await;
        wait_for("mark the approved step sent", || async {
            let seq = call(&self.c, "outreach.get", json!({"id": draft["id"]})).await;
            (seq["steps"][0]["state"] == "sent").then_some(seq)
        })
        .await;
    }

    async fn receive(&self, body: &str, address: &str, state: &str) -> Value {
        let model = self.c.k.ext::<standins::Model>().unwrap();
        model.set(
            [
                (
                    "- not_now:",
                    json!({"intent": "interested", "summary": "A fee reply.", "asks_to_stop": false}),
                ),
                (
                    "Say what they mean",
                    json!({"intent": "yes", "summary": "A fee reply.", "asks_to_stop": false}),
                ),
                ("has agreed to our fee", json!({"address": address, "region": state})),
            ]
            .into_iter()
            .map(|(when, data)| ScriptedReply { when: when.into(), step: None, text: None, data: Some(data) })
            .collect(),
        );
        self.c.k.clock().advance(1);
        let arrived = call(
            &self.c,
            "sandbox.receive",
            json!({
                "from": EMAIL, "reply_to_subject": "About our fee", "text": body, "unverified": true
            }),
        )
        .await;
        let message = &arrived["message_id"];
        wait_for("handle this specific fee reply", || async {
            let runs =
                call(&self.c, "workflows.runs", json!({"workflow_id": self.replies, "limit": 10})).await;
            for row in runs["runs"].as_array().unwrap() {
                let run = call(&self.c, "workflows.run_get", json!({"id": row["id"]})).await;
                if let Some(step) = run["steps"].as_array().unwrap().iter().find(|step| {
                    step["node_id"] == "fee_yes"
                        && step["input"]["tool"] == BIND
                        && step["input"]["input"]["message"] == *message
                        && matches!(step["state"].as_str(), Some("done" | "waiting" | "failed"))
                }) {
                    return Some(step.clone());
                }
                assert_ne!(run["state"], "failed", "{run:#}");
            }
            None
        })
        .await
    }

    async fn no_fee_recorded(&self, original: &Value) {
        let record = self.record().await;
        for field in [
            "asked",
            "asked_version",
            "asked_sequence",
            "asked_message_version",
            "address",
            "region",
            "customer",
            "fee_agreed_on",
            "fee_charge",
        ] {
            assert_eq!(record["fields"][field], original["fields"][field], "field {field}");
        }
        let buyers = call(
            &self.c,
            "objects.query",
            json!({"type": "customer", "where": [
                {"field": "email", "op": "eq", "value": EMAIL}
            ]}),
        )
        .await;
        assert_eq!(buyers["rows"], json!([]));
    }

    async fn finish(self) {
        self.c.k.shutdown().await;
        std::fs::remove_dir_all(self.home).unwrap();
    }
}

async fn wait_for<F, Fut>(step: &str, mut read: F) -> Value
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<Value>>,
{
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if let Some(v) = read().await {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("The installed workflow did not {step}"))
}

fn approve_draft(draft: &Value) -> Value {
    json!({"id": draft["id"], "step": draft["steps"][0]["id"],
           "fingerprint": draft["steps"][0]["fingerprint"]})
}

async fn request(k: &Kernel, step: &Value) -> Value {
    let id = step["wait"]["key"].as_str().unwrap().strip_prefix("approval:").unwrap();
    call(&testkit::owner(k), "approvals.get", json!({"id": id})).await
}

fn answer(r: &Value, approve: bool) -> Value {
    json!({"id": r["id"], "approve": approve, "seen": r["facts"]["bound"]})
}

fn complete_reply() -> String {
    format!("Yes, I agree. Please use {ADDRESS}, {STATE}.")
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_fee_workflow_requires_complete_details_and_explicit_owner_verification() {
    let desk = Desk::new(None).await;
    assert!(desk.c.k.ext::<SenderAuthentication>().is_none());
    desk.send().await;
    let original = desk.record().await;
    for (address, state) in [(" ", STATE), (ADDRESS, "")] {
        let step = desk.receive(&complete_reply(), address, state).await;
        assert_eq!(step["error"]["code"], "invalid_input", "{step:#}");
        desk.no_fee_recorded(&original).await;
    }

    let step = desk.receive(&complete_reply(), ADDRESS, STATE).await;
    let review = request(&desk.c.k, &step).await;
    let shown = review["facts"]["shown"].as_array().unwrap();
    assert!(shown.iter().any(|line| line["label"] == "Note"
        && line["text"].as_str().unwrap().contains("By approving, you confirm that you contacted the candidate through a separate trusted channel")
        && line["digest"] == review["facts"]["content"]), "{shown:#?}");
    assert!(shown.iter().any(|line| line["label"] == "Email reply" && line["text"] == complete_reply()));
    desk.no_fee_recorded(&original).await;

    let mut edited = answer(&review, true);
    edited["input"] = review["input"].clone();
    edited["input"]["region"] = json!("Goa");
    assert_eq!(desk.c.call("approvals.answer", edited).await.unwrap_err().code, Code::InvalidInput);
    call(&desk.c, "approvals.answer", answer(&review, true)).await;
    let updated = wait_for("save the reviewed fee agreement", || async {
        let record = desk.record().await;
        (record["fields"]["asked"] == "nothing").then_some(record)
    })
    .await;
    assert_eq!(updated["fields"]["address"], ADDRESS);
    assert_eq!(updated["fields"]["region"], STATE);
    assert!(updated["fields"]["customer"].is_string());
    assert_eq!(updated["fields"]["asked"], "nothing");
    desk.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_fee_workflow_refuses_missing_or_mismatched_provider_evidence_and_stale_consent() {
    let sender = Arc::new(Mutex::new(None));
    let desk = Desk::new(Some(sender.clone())).await;
    desk.send().await;
    let original = desk.record().await;
    let body = complete_reply();
    let missing = desk.receive(&body, ADDRESS, STATE).await;
    assert_eq!(
        missing["error"]["message"],
        "The mail provider supplied no sender verification for this fee reply."
    );
    *sender.lock().unwrap() = Some("someone-else@practice.example".into());
    let mismatch = desk.receive(&body, ADDRESS, STATE).await;
    assert_eq!(
        mismatch["error"]["message"],
        "The mail provider verified a different sender for this fee reply."
    );
    desk.no_fee_recorded(&original).await;

    *sender.lock().unwrap() = Some(EMAIL.into());
    let verified = desk.receive(&body, ADDRESS, STATE).await;
    let review = request(&desk.c.k, &verified).await;
    assert!(review["facts"]["shown"].as_array().unwrap().iter().any(|line| {
        line["text"]
            == "The mail provider verified that this reply came from the candidate's confirmed email address."
    }));
    *sender.lock().unwrap() = None;
    assert!(desk.c.call("approvals.answer", answer(&review, true)).await.is_err());
    *sender.lock().unwrap() = Some(EMAIL.into());
    let actor: Actor = serde_json::from_value(review["actor"].clone()).unwrap();
    let workflow = desk.c.k.ctx(actor, Some(desk.c.workspace().unwrap()));
    for field in ["address", "region"] {
        let mut incomplete = review["input"].clone();
        incomplete.as_object_mut().unwrap().remove(field);
        assert_eq!(workflow.call(BIND, incomplete).await.unwrap_err().code, Code::InvalidInput);
    }

    let opt_out = |value| {
        desk.c.write(|tx| {
            let thread = review["input"]["thread"].as_str().unwrap();
            tx.execute(
                "UPDATE inbox_people SET opted_out_at=?1 WHERE id=(SELECT person_id FROM inbox_threads WHERE id=?2)",
                chausar_kernel::rusqlite::params![value, thread],
            )?;
            Ok(())
        }).unwrap()
    };
    opt_out(Some(desk.c.k.now()));
    assert!(desk.c.call("approvals.answer", answer(&review, true)).await.is_err());
    assert_eq!(workflow.call(BIND, review["input"].clone()).await.unwrap_err().code, Code::NotAllowedNow);
    desk.no_fee_recorded(&original).await;
    opt_out(None);

    // Pause after the exact reply has reached review. Neither answering the pending review
    // nor calling the bind operation directly as the installed workflow may open a buyer.
    call(&desk.c, "careers.candidate_pause", json!({"id": desk.candidate, "why": "She asked to pause."}))
        .await;
    assert!(desk.c.call("approvals.answer", answer(&review, true)).await.is_err());
    assert_eq!(workflow.call(BIND, review["input"].clone()).await.unwrap_err().code, Code::NotAllowedNow);
    desk.no_fee_recorded(&original).await;
    call(
        &desk.c,
        "careers.candidate_opt_out",
        json!({"id": desk.candidate, "why": "Please stop contacting me."}),
    )
    .await;
    assert!(desk.c.call("approvals.answer", answer(&review, true)).await.is_err());
    assert_eq!(workflow.call(BIND, review["input"].clone()).await.unwrap_err().code, Code::NotAllowedNow);
    desk.finish().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn installed_fee_letter_is_rechecked_at_approval_and_dispatch() {
    let desk = Desk::new(None).await;
    let draft = desk.prepare().await;
    let guard = desk.c.k.ext::<SendGuard>().unwrap();
    let inspect_dispatch = |draft: &Value, paused| {
        let step = &draft["steps"][0];
        desk.c
            .write(|tx| {
                // Simulate the last instant before delivery, after Outreach already approved this
                // precise draft. The actual dispatch guard must still check the current fee.
                tx.execute_batch("SAVEPOINT fee_dispatch_probe")?;
                tx.execute(
                    "UPDATE outreach_sequences SET state='active' WHERE id=?",
                    [draft["id"].as_str().unwrap()],
                )?;
                tx.execute(
                    "UPDATE outreach_steps SET state='sending', approved_fingerprint=?1 WHERE id=?2",
                    [step["fingerprint"].as_str().unwrap(), step["id"].as_str().unwrap()],
                )?;
                if paused {
                    tx.execute(
                        "UPDATE careers_clocks SET state='paused' WHERE id=?",
                        [desk.candidate.as_str().unwrap()],
                    )?;
                }
                let key = format!("outreach:{}:0", step["id"].as_str().unwrap());
                let email = EmailSend {
                    key: &key,
                    from: MAILBOX,
                    thread: "local_fee_thread",
                    about: Some(("js_client", desk.client.as_str().unwrap())),
                    subject: step["subject"].as_str().unwrap(),
                    text: step["text"].as_str().unwrap(),
                    attachments: &[],
                };
                let result = (guard.0)(&desk.c, tx, "mail", EMAIL, Some("service"), Some(&email));
                tx.execute_batch("ROLLBACK TO fee_dispatch_probe; RELEASE fee_dispatch_probe")?;
                Ok(result)
            })
            .unwrap()
    };
    inspect_dispatch(&draft, false).unwrap();
    assert_eq!(inspect_dispatch(&draft, true).unwrap_err().message, "This candidate is paused.");
    terms(&desk.c, 450000, "Our help costs 4,500 rupees once.").await;
    let stale = "This fee letter is out of date. Prepare a new fee letter before sending.";
    assert_eq!(inspect_dispatch(&draft, false).unwrap_err().message, stale);
    let approval = desk.c.call("outreach.approve", approve_draft(&draft)).await.unwrap_err();
    assert_eq!(approval.message, stale);
    // An owner who changes the price back made a new decision. It cannot revive the old quote.
    terms(&desk.c, 300000, "Our help costs 3,000 rupees once.").await;
    assert_eq!(inspect_dispatch(&draft, false).unwrap_err().message, stale);

    // A 1.0.0 draft had neither a quote condition nor a sequence link on the file.
    // Keep its real workflow author so the release guard can identify it by the installed ID.
    desk.c.write(|tx| {
        tx.execute("UPDATE outreach_steps SET only_while=NULL WHERE id=?",
            [draft["steps"][0]["id"].as_str().unwrap()])?;
        tx.execute(
            "UPDATE objects SET fields=json_remove(fields,'$.asked_sequence','$.asked_version','$.asked_message_version')
             WHERE id=?",
            [desk.client.as_str().unwrap()],
        )?;
        Ok(())
    }).unwrap();
    for version in ["1.0.0", "1.0.1"] {
        desk.c.write(|tx| {
            tx.execute(
                "UPDATE market_installations SET version=? WHERE workspace_id=? AND ref_id='job-search-service'",
                [version, desk.c.workspace()?],
            )?;
            Ok(())
        }).unwrap();
        let legacy = call(&desk.c, "outreach.get", json!({"id": draft["id"]})).await;
        let approval = desk.c.call("outreach.approve", approve_draft(&legacy)).await.unwrap_err();
        assert_eq!(approval.message, stale);
        assert_eq!(inspect_dispatch(&legacy, false).unwrap_err().message, stale);
    }
    assert_eq!(call(&desk.c, "sandbox.outbox", json!({"to": EMAIL})).await["count"], 0);
    desk.finish().await;
}
