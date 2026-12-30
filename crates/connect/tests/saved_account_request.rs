//! Scripted direct chats and fictional Vault entries only. No adapter makes a network call.
use chausar_connect::{
    Connect, Identity,
    connection::{self, ConnectionEvent, ConnectionMachine},
    manifest::SignInKind,
};
use chausar_kernel::{Actor, Code, Ctx, MINUTE, Role, Secret, testkit};
use chausar_providers::testkit::{Scripted, answer, call, module};
use serde_json::{Value, json};
use std::sync::Arc;

const REVIEW: &str = "messages.saved_account_request";
const ANSWER: &str = "messages.answer_saved_account";
const MARKER: &str = "synthetic-only-ink";

async fn desk() -> (Ctx, Arc<Scripted>) {
    let model = Scripted::echo();
    let k = testkit::kernel(vec![
        Box::new(module(model.clone())),
        Box::new(chausar_agents::Agents),
        Box::new(Connect::default()),
        Box::new(chausar_server::ServerModule::default()),
    ])
    .await;
    (testkit::owner(&k), model)
}

fn account(c: &Ctx, service: &str, label: &str) -> String {
    c.write(|tx| {
        let row = connection::create(tx, c.workspace()?, service, label, SignInKind::ApiKey, &json!({}))?;
        tx.advance::<ConnectionMachine>(&row.id, ConnectionEvent::Start, None)?;
        c.k.vault().put(tx, &connection::secret_name(&row.id, "token"), &Secret::new(MARKER))?;
        connection::ready(
            tx,
            &row,
            &Identity { id: service.into(), name: service.into(), ..Default::default() },
            None,
        )?;
        Ok(row.id)
    })
    .unwrap()
}

async fn wait(c: &Ctx, run: &str, expected: &str) {
    testkit::eventually(expected, || {
        let state: String =
            c.read(|db| Ok(db.query_row("SELECT state FROM runs WHERE id=?", [run], |r| r.get(0))?)).unwrap();
        assert!(
            !matches!(state.as_str(), "failed" | "stopped") && (expected != "waiting" || state != "done"),
            "unexpected {state}"
        );
        state == expected
    })
    .await;
}

async fn request(c: &Ctx, model: &Scripted, level: &str) -> (String, Value) {
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    c.call("agents.update", json!({"id":chat["agent_ids"][0],"autonomy":level,"plan_first":false}))
        .await
        .unwrap();
    let ask = || call("connections.request", json!({"connector":"openai","choose_saved":true}));
    model.then([ask(), ask(), answer("Choose an account.")]);
    let sent =
        c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Which account?"})).await.unwrap();
    let run = sent["run_id"].as_str().unwrap().to_owned();
    wait(c, &run, "waiting").await;
    let history = c.call("messages.list", json!({"conversation_id":chat["id"]})).await.unwrap();
    let mut requests = vec![];
    for m in history.as_array().unwrap() {
        for p in m["parts"].as_array().unwrap() {
            if p["id"].as_str().is_some_and(|id| id.starts_with("sar_")) {
                requests.push(json!({"id":p["id"],"conversation_id":chat["id"],"message_id":m["id"]}));
            }
        }
    }
    assert_eq!(requests.len(), 1, "repetition must not create another decision");
    (run, requests.pop().unwrap())
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_host_can_select_one_matching_reference_for_one_live_question() {
    let (c, model) = desk().await;
    let first = account(&c, "openai", "Fictional kite");
    let other = account(&c, "openai", "Fictional boat");
    let unrelated = account(&c, "gemini", "Fictional cloud");
    let ws = c.call("workspaces.create", json!({"name":"Sample shop","kind":"business"})).await.unwrap();
    let away = c.k.ctx(Actor::Owner, ws["id"].as_str());
    let foreign = account(&away, "openai", "Fictional orchard");
    let mut prior = Value::Null;
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let (run, req) = request(&c, &model, level).await;
        let review = c.call(REVIEW, req.clone()).await.unwrap();
        let options = review["accounts"].as_array().unwrap();
        assert_eq!(options.len(), 2, "{review}");
        for marker in [&first, &other, &unrelated, &foreign, "Fictional cloud", "Fictional orchard", MARKER] {
            assert!(!review.to_string().contains(marker));
        }
        let choice = &options.iter().find(|a| a["label"] == "Fictional kite").unwrap()["choice"];
        let selected = json!({"request":req,"choice":choice});
        let agent =
            c.call("runs.get", json!({"id":run})).await.unwrap()["agent_id"].as_str().unwrap().to_owned();
        for excluded in [
            away.clone(),
            c.clone().with_device(Some("paired"), true),
            c.clone().with_local_script(),
            c.clone().with_remote_origin(true),
            c.clone().with_actor(Actor::Agent { agent_id: agent, run_id: run.clone() }),
            c.clone().with_actor(Actor::Person { device_id: "fictional".into(), role: Role::Member }),
        ] {
            assert!(excluded.call(REVIEW, req.clone()).await.is_err());
            assert!(excluded.call(ANSWER, selected.clone()).await.is_err());
        }
        for field in ["id", "message_id", "conversation_id"] {
            let mut wrong = selected.clone();
            wrong["request"][field] = json!("unrelated");
            assert!(c.call(ANSWER, wrong).await.is_err());
        }
        assert!(c.call("messages.answer", json!({"id":req["id"],"answer":"Yes"})).await.is_err());
        for bad in [json!(first), json!("made-up"), prior.clone()].into_iter().filter(|v| !v.is_null()) {
            assert!(c.call(ANSWER, json!({"request":req,"choice":bad})).await.is_err());
        }
        prior = choice.clone();
        model.then([answer("Choice received.")]);
        let (a, b) = tokio::join!(c.call(ANSWER, selected.clone()), c.call(ANSWER, selected.clone()));
        assert_ne!(a.is_ok(), b.is_ok(), "{a:?} {b:?}");
        wait(&c, &run, "done").await;
        assert!(c.call(ANSWER, selected).await.is_err());
        let turns: Vec<_> = model.seen().into_iter().filter(|s| s.run_id == run).collect();
        assert_eq!(turns.len(), 2);
        assert!(turns[1].text().contains(&first), "{}", turns[1].text());
        let history =
            c.call("messages.list", json!({"conversation_id":req["conversation_id"]})).await.unwrap();
        assert!(!history.to_string().contains(&first));
        let retained = format!("{turns:?} {history}");
        for marker in [
            &other,
            &unrelated,
            &foreign,
            "Fictional kite",
            "Fictional boat",
            choice.as_str().unwrap(),
            MARKER,
        ] {
            assert!(!retained.contains(marker), "leaked {marker}");
        }
    }
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn replacement_removal_decline_stop_and_expiry_retire_old_choices() {
    let (c, model) = desk().await;
    let id = account(&c, "openai", "Fictional poster");
    let (run, req) = request(&c, &model, "prepare").await;
    let review = c.call(REVIEW, req.clone()).await.unwrap();
    let choice = &review["accounts"][0]["choice"];
    assert!(choice.is_string());
    let old = json!({"request":req,"choice":choice});
    let key = connection::secret_name(&id, "token");
    c.write(|tx| c.k.vault().put(tx, &key, &Secret::new("synthetic-replacement"))).unwrap();
    assert_eq!(c.call(ANSWER, old.clone()).await.unwrap_err().code, Code::Conflict);
    let next = c.call(REVIEW, req.clone()).await.unwrap();
    assert_ne!(next["accounts"][0]["choice"], *choice);
    c.write(|tx| {
        c.k.vault().remove_prefix(tx, &key)?;
        Ok(())
    })
    .unwrap();
    assert_eq!(c.call(REVIEW, req.clone()).await.unwrap()["accounts"], json!([]));
    assert!(c.call(ANSWER, json!({"request":req,"choice":next["accounts"][0]["choice"]})).await.is_err());
    model.then([answer("Continuing without one.")]);
    c.call(ANSWER, json!({"request":req})).await.unwrap();
    wait(&c, &run, "done").await;
    assert!(model.last().unwrap().text().contains("Saved account request declined."));
    let (run, req) = request(&c, &model, "prepare").await;
    c.call("runs.stop", json!({"id":run})).await.unwrap();
    assert!(c.call(ANSWER, json!({"request":req})).await.is_err());
    let (run, req) = request(&c, &model, "prepare").await;
    model.then([answer("Time ran out.")]);
    c.k.clock().advance(10 * MINUTE + 1);
    assert!(c.call(REVIEW, req.clone()).await.is_err());
    assert!(c.call(ANSWER, json!({"request":req})).await.is_err());
    wait(&c, &run, "done").await;
    assert!(model.last().unwrap().text().contains("saved account request expired"));
    assert!(model.seen().iter().all(|turn| !turn.text().contains(&id)));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn losing_read_access_keeps_decline_available_without_disclosing_any_account() {
    let (c, model) = desk().await;
    let id = account(&c, "openai", "Fictional desk");
    let (run, req) = request(&c, &model, "autonomous").await;
    let old = c.call(REVIEW, req.clone()).await.unwrap()["accounts"][0]["choice"].clone();
    assert!(old.is_string());
    c.call(
        "permissions.save",
        json!({"policy":{
            "title":"No more account lookups","rule":"deny","scope":{"tools":["connections.request"]}
        }}),
    )
    .await
    .unwrap();
    assert_eq!(c.call(REVIEW, req.clone()).await.unwrap()["accounts"], json!([]));
    assert!(c.call(ANSWER, json!({"request":req,"choice":old})).await.is_err());
    model.then([answer("No account needed.")]);
    c.call(ANSWER, json!({"request":req})).await.unwrap();
    wait(&c, &run, "done").await;
    let turns = format!("{:?}", model.seen());
    assert!(!turns.contains(&id) && !turns.contains("Fictional desk"));
    c.k.shutdown().await;
}
