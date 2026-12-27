//! Exercise the installed employer workflow when the inbox cannot verify senders.

use super::{modules, playbook, shown};
use chausar_connect::inbox::direct_email::SenderAuthentication;
use chausar_kernel::{Actor, Clock, Code, Ctx, HOUR, Migration, Module, NewEvent, Setup, testkit};
use chausar_market::check::{self, senders::Senders, standins};
use chausar_market::format::DEFAULT_TODAY;
use serde_json::{Value, json};
use std::time::Duration;

const RECIPIENT: &str = "dev@orbitlabs.example";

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

async fn wait_for_reply_runs(c: &Ctx, workflow: &Value, count: usize) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let runs = call(c, "workflows.runs", json!({"workflow_id": workflow})).await;
            let runs = runs["runs"].as_array().unwrap();
            assert!(runs.len() <= count, "{runs:#?}");
            assert!(runs.iter().all(|run| run["state"] != "failed"), "{runs:#?}");
            if runs.len() == count && runs.iter().all(|run| run["state"] == "done") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the employer reply workflow finished");
}

fn assembly(mail: impl Module + 'static) -> Vec<Box<dyn Module>> {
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
    assembly.push(Box::new(mail));
    assembly.push(Box::new(standins::Printer));
    assembly.extend(standins::model());
    assembly
}

async fn run_employer(c: &Ctx, workflow: &str, input: Value, draft: Option<Value>, waiting_at: &str) {
    // The only scripted step is the writer's text. All checks and handoffs run in the installed workflow.
    let pins = draft.map_or_else(
        || json!({}),
        |data| json!({"draft": {"text": "Scripted answer for the playbook check.", "data": data}}),
    );
    let started = call(c, "workflows.run", json!({"id": workflow, "input": input, "pins": pins})).await;
    let id = &started["id"];
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut answered = false;
        loop {
            let run = call(c, "workflows.run_get", json!({"id": id})).await;
            match run["state"].as_str() {
                Some("done") => {
                    assert!(answered, "The workflow skipped the question at {waiting_at}: {run:#}");
                    return;
                }
                Some("failed" | "cancelled") => panic!("{run:#}"),
                Some("waiting") if !answered => {
                    let questions = call(c, "workflows.questions", json!({"run_id": id})).await;
                    if let Some(question) = questions.as_array().unwrap().first() {
                        let step = call(c, "workflows.step_get", json!({"id": question["id"]})).await;
                        assert_eq!(step["node_id"], waiting_at, "{step:#}");
                        call(c, "workflows.answer", json!({"id": question["id"], "choice": "noted"})).await;
                        answered = true;
                    }
                }
                _ => {}
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Employer workflow {id} did not finish after {waiting_at}"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_can_confirm_an_edited_draft_and_its_reply_updates_the_linked_job_once() {
    let mail = Senders::default();
    let home = testkit::temp_home();
    let day = chausar_market::show::day(DEFAULT_TODAY).unwrap();
    let k = testkit::open(home.clone(), Clock::manual(day * 24 * HOUR + 10 * HOUR), assembly(mail.clone()));
    k.start().await.unwrap();
    assert!(k.ext::<SenderAuthentication>().is_some());

    // Finish the ordinary profile and papers reviews with the sandbox sender verifier.
    let mut files = playbook();
    files.retain(|name, _| !name.starts_with("tests/") || name == "tests/the-story.yaml");
    let story = files.get_mut("tests/the-story.yaml").unwrap();
    story
        .truncate(story.find("  # She chose nothing at Harbour Bank").expect("employer workflow checkpoint"));
    let report = check::check(&k, &files, &[]).await;
    let result = report.scenarios.iter().find(|s| s.id == "the-story").expect("the candidate story ran");
    assert_eq!((result.failed, result.blocked), (0, 0), "{}", shown(&report));
    k.shutdown().await;
    let clock = Clock::manual(k.now());
    drop(k);

    // Reopen the same home and keep the local mailboxes, with no sender verifier in the new engine.
    let k = testkit::open(home, clock, assembly(MailWithoutSenderVerifier(mail)));
    k.start().await.unwrap();
    assert!(k.ext::<SenderAuthentication>().is_none());
    let c = testkit::owner(&k);
    let clients = call(
        &c,
        "objects.query",
        json!({"type": "js_client", "where": [{"field": "name", "op": "eq", "value": "Nisha Rao"}]}),
    )
    .await;
    assert_eq!(clients["rows"].as_array().unwrap().len(), 1, "{clients}");
    let client = &clients["rows"][0];
    let client_id = &client["id"];
    assert_eq!(client["state"], "active");
    assert_eq!(client["fields"]["asked"], "nothing");
    let title = "Write to somebody at an employer";
    let workflows = call(&c, "workflows.list", json!({"search": title})).await;
    let workflow = workflows["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["title"] == title)
        .expect("the installed employer workflow")["id"]
        .as_str()
        .unwrap();

    run_employer(
        &c,
        workflow,
        json!({"client_id": client_id, "company": "Harbour Bank", "to_email": "jobs@harbourbank.example"}),
        None,
        "not_chosen",
    )
    .await;
    assert_eq!(call(&c, "objects.query", json!({"type": "js_email"})).await["total"], 0);

    let input = json!({"client_id": client_id, "company": "Orbit Labs", "to_name": "Dev Menon", "to_email": RECIPIENT});
    let draft = json!({
        "subject": "Product Manager, Payments: my application",
        "text": "Hello Dev Menon,\n\nI have applied for the job of Product Manager, Payments. Your advertisement asks for somebody who has run a billing or payments product. I ran the billing product for 3 years, and we cut refund time by 18% using SQL.\n\nWould a short conversation make sense?\n\nNisha Rao"
    });
    for outstanding in ["profile", "papers"] {
        call(
            &c,
            "objects.update",
            json!({"id": client_id, "fields": {"asked": outstanding, "asked_on": "2026-12-17"}}),
        )
        .await;
        run_employer(&c, workflow, input.clone(), Some(draft.clone()), "wait_for_answer").await;
        assert_eq!(call(&c, "objects.query", json!({"type": "js_email"})).await["total"], 0);
    }
    call(
        &c,
        "objects.update",
        json!({"id": client_id, "fields": {"asked": client["fields"]["asked"], "asked_on": client["fields"]["asked_on"]}}),
    )
    .await;
    run_employer(
        &c,
        workflow,
        input.clone(),
        Some(json!({
            "subject": "Product Manager, Payments",
            "text": "Hello Dev Menon,\n\nI led a team of 40 people for 7 years and I am sure to double your revenue.\n\nNisha Rao"
        })),
        "refused",
    )
    .await;
    assert_eq!(call(&c, "objects.query", json!({"type": "js_email"})).await["total"], 0);
    assert_eq!(call(&c, "outreach.prepared", json!({})).await["messages"], json!([]));

    run_employer(&c, workflow, input, Some(draft), "owner_question").await;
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

    let automation = c.clone().with_actor(Actor::Workflow {
        workflow_id: "wf_other".into(),
        run_id: "run_other".into(),
        step: Some("move".into()),
        reach: None,
    });
    // Copying the draft's words into an editable field does not prove the candidate saw them.
    call(&c, "objects.update", json!({"id": email["id"], "fields": {"shown_text": fields["text"]}})).await;
    for (state, events) in
        [("drafted", &["show", "confirm", "answer"][..]), ("shown", &["agree", "confirm", "answer"][..])]
    {
        // The second case models rows already in this state when the engine upgrades.
        c.write(|tx| {
            tx.execute("UPDATE objects SET state=? WHERE id=?", [state, email["id"].as_str().unwrap()])?;
            Ok(())
        })
        .unwrap();
        for event in events {
            let change = json!({"id": email["id"], "event": event});
            assert_eq!(c.call("objects.move", change.clone()).await.unwrap_err().code, Code::Denied);
            assert_eq!(automation.call("objects.move", change).await.unwrap_err().code, Code::NotAllowedNow);
            assert_eq!(call(&c, "objects.get", json!({"id": email["id"]})).await["state"], state);
        }
    }
    c.write(|tx| {
        tx.execute("UPDATE objects SET state='drafted' WHERE id=?", [email["id"].as_str().unwrap()])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        c.call("objects.create", json!({"type": "js_email", "state": "agreed", "fields": fields}))
            .await
            .unwrap_err()
            .code,
        Code::Denied
    );

    let mut direct = target.clone();
    direct["direct"] = true.into();
    let old_question = call(&c, "careers.approach_question", direct.clone()).await;
    let revised_subject = "Product Manager, Payments: following up on my application";
    let revised_text = fields["text"]
        .as_str()
        .unwrap()
        .replace("Would a short conversation make sense?", "Would you have time for a brief conversation?");
    assert_ne!(fields["text"], revised_text);
    k.clock().advance(1);
    let revised = call(
        &c,
        "outreach.revise",
        json!({"id": draft["id"], "step": step["id"], "subject": revised_subject, "text": revised_text}),
    )
    .await;
    assert_eq!(c.call("careers.approach_question", direct.clone()).await.unwrap_err().code, Code::Conflict);
    let release =
        json!({"id": draft["id"], "step": step["id"], "fingerprint": revised["steps"][0]["fingerprint"]});
    assert_eq!(c.call("outreach.approve", release).await.unwrap_err().code, Code::NotAllowedNow);
    let mut target = target;
    target["fingerprint"] =
        if fields["step"].is_null() { &revised["fingerprint"] } else { &revised["steps"][0]["fingerprint"] }
            .clone();
    assert_ne!(target["fingerprint"], fields["fingerprint"]);
    direct["fingerprint"] = target["fingerprint"].clone();
    let question = call(&c, "careers.approach_question", direct).await;
    assert_ne!(question["id"], old_question["id"]);
    assert!(question["text"].as_str().unwrap().contains(&revised_text));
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
    let mut approved = target.clone();
    approved["question_id"] = question["id"].clone();
    approved["statement_id"] = words["id"].clone();
    approved["quote"] = quote.into();
    let approved = call(&c, "careers.approach_approve", approved).await;
    let agreed = with_state(&c, &email["id"], "agreed").await;
    assert_eq!(agreed["fields"]["subject"], revised_subject);
    assert_eq!(agreed["fields"]["text"], revised_text);
    assert_eq!(agreed["fields"]["fingerprint"], target["fingerprint"]);
    assert_eq!(agreed["fields"]["question"], question["id"]);

    // Move the manual clock to the time Outreach chose, if the email is waiting for that time.
    if let Some(due) = approved["steps"][0]["due_at"].as_i64().filter(|at| *at > k.now()) {
        k.clock().advance(due - k.now());
    }
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let out = call(&c, "sandbox.outbox", json!({"to": RECIPIENT})).await;
            let sequence = call(&c, "outreach.get", json!({"id": draft["id"]})).await;
            if out["count"] == 1 && sequence["steps"][0]["state"] == "sent" {
                assert_eq!(out["messages"][0]["meta"]["from"], "con_nisha");
                assert_eq!(out["messages"][0]["subject"], revised_subject);
                assert_eq!(out["messages"][0]["text"], revised_text);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    })
    .await
    .expect("the reviewed email left the candidate's sandbox mailbox");

    let other_job = c
        .write(|tx| {
            Ok(tx.query_row(
                "UPDATE careers_opportunities SET state='working'
                 WHERE candidate_id=? AND company='Meridian Foods' RETURNING id",
                [client["fields"]["candidate"].as_str().unwrap()],
                |r| r.get::<_, String>(0),
            )?)
        })
        .unwrap();
    assert_ne!(fields["job"], other_job);
    call(
        &c,
        "objects.update",
        json!({"id": email["id"], "fields": {
            "job": other_job, "subject": fields["subject"], "text": fields["text"],
            "fingerprint": fields["fingerprint"]
        }}),
    )
    .await;
    let reply_title = "Read an employer's answer";
    let workflows = call(&c, "workflows.list", json!({"search": reply_title})).await;
    let reply_workflow = &workflows["workflows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|w| w["title"] == reply_title)
        .expect("the installed employer reply workflow")["id"];
    let model = k.ext::<standins::Model>().unwrap();
    model.set(serde_json::from_value(json!([
        {"when": "- not_now:", "data": {"intent": "not_now", "summary": "They can talk next month.", "asks_to_stop": false}}
    ])).unwrap());
    let reply = call(
        &c,
        "sandbox.receive",
        json!({
            "from": RECIPIENT, "text": "Thank you for writing. Could we talk next month?", "unverified": true
        }),
    )
    .await;
    let record = with_state(&c, &email["id"], "answered").await;
    wait_for_reply_runs(&c, reply_workflow, 1).await;
    assert_eq!(record["fields"]["sequence"], draft["id"]);
    assert_eq!(record["fields"]["job"], fields["job"]);
    assert_eq!(record["fields"]["text"], revised_text);
    assert_eq!(record["fields"]["fingerprint"], target["fingerprint"]);
    let linked = call(&c, "careers.opportunity", json!({"id": fields["job"]})).await;
    let other = call(&c, "careers.opportunity", json!({"id": other_job})).await;
    assert_eq!(linked["state"], "resting");
    assert_eq!(other["state"], "working");

    let heard = k
        .db()
        .events_after(0, 100_000)
        .unwrap()
        .into_iter()
        .find(|e| e.topic == "outreach" && e.kind == "heard" && e.data["message_id"] == reply["message_id"])
        .expect("Outreach matched the received message");
    assert_eq!(heard.data["sequence_id"], draft["id"]);
    // Re-deliver the same reply as a new workflow event with the Desk job mislinked again.
    call(&c, "objects.update", json!({"id": email["id"], "fields": {"job": other_job}})).await;
    k.db()
        .write_as(&heard.actor, |tx| {
            tx.emit(NewEvent::new(
                c.workspace().unwrap(),
                &heard.topic,
                &heard.kind,
                &heard.entity_id,
                heard.data,
            ))
        })
        .unwrap();
    wait_for_reply_runs(&c, reply_workflow, 2).await;
    assert_eq!(call(&c, "careers.opportunity", json!({"id": other_job})).await, other);
    assert_eq!(call(&c, "careers.opportunity", json!({"id": fields["job"]})).await, linked);

    k.shutdown().await;
    std::fs::remove_dir_all(k.home().root()).unwrap();
}
