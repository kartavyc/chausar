//! Explicit choices pass through a scripted provider and a local standard-IO
//! fixture only. No external services, accounts, or real actions.
use chausar_kernel::hold::{self, Keep, Why};
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Code, Ctx, Role};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use serde_json::{Value, json};
use std::sync::Arc;

const JOBS: &str = "mcp.recruit.jobs";
const OTHER: &str = "mcp.agency.jobs";

async fn server(c: &Ctx, name: &str) -> Value {
    let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../connect/tests/fixtures/mcp_app.py");
    let server = c
        .call(
            "mcp.add",
            json!({"name": name, "transport":{"kind":"stdio","command":"python3","args":[file]}}),
        )
        .await
        .unwrap();
    let id = server["id"].clone();
    c.call("mcp.test", json!({"id":id})).await.unwrap();
    c.call("mcp.classify", json!({"id":id,"tool":format!("mcp.{name}.jobs"),"effect":"read"})).await.unwrap();
    id
}
async fn desk(brain: &Arc<Scripted>) -> (Ctx, Value, Value) {
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(brain.clone())));
    let k = testkit::kernel(modules).await;
    let c = testkit::owner(&k);
    let chat = c.call("conversations.create", json!({})).await.unwrap();
    server(&c, "recruit").await;
    let pin = choice(&c, &chat).await;
    (c, chat, pin)
}
async fn choice(c: &Ctx, chat: &Value) -> Value {
    let choices = c.call("messages.tool_choices", json!({"agent_id":chat["agent_ids"][0]})).await.unwrap();
    choices.as_array().unwrap().iter().find(|p| p["tool"] == JOBS).unwrap().clone()
}
fn ask(chat: &Value, pin: &Value) -> Value {
    json!({"conversation_id":chat["id"],"text":"Find studios", "requested_tool": pin})
}
fn caller(c: &Ctx, chat: &Value, sent: &Value) -> Ctx {
    c.k.ctx(
        Actor::Agent {
            agent_id: chat["agent_ids"][0].as_str().unwrap().into(),
            run_id: sent["run_id"].as_str().unwrap().into(),
        },
        c.workspace().ok(),
    )
}
#[tokio::test(flavor = "multi_thread")]
async fn direct_only_and_pin_exactly_what_the_owner_chose() {
    let brain = Scripted::echo();
    let (c, chat, pin) = desk(&brain).await;
    let a = &chat["agent_ids"][0];
    let b =
        c.call("agents.create", json!({"name":"Cora","role":"Writer","instructions":"Draft"})).await.unwrap();
    let group = c.call("conversations.create", json!({"agent_ids":[a,b["id"]]})).await.unwrap();
    let other = c.call("conversations.create", json!({"agent_ids":[b["id"]]})).await.unwrap();
    for wrong in [&group, &other] {
        assert!(c.call("messages.send", ask(wrong, &pin)).await.is_err());
    }
    for field in ["tool", "agent_id", "server_id", "access_id", "effect"] {
        let mut altered = pin.clone();
        altered[field] = if field == "effect" { json!("write") } else { json!("wrong") };
        assert_eq!(
            c.call("messages.send", ask(&chat, &altered)).await.unwrap_err().code,
            Code::Conflict,
            "{field}"
        );
    }
    let agent = testkit::agent(&c.k, a.as_str().unwrap());
    let member =
        c.k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, c.workspace().ok());
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        c.call("agents.update", json!({"id":a,"autonomy":level})).await.unwrap();
        for who in [&agent, &member] {
            assert!(who.call("messages.tool_choices", json!({"agent_id":a})).await.is_err());
            assert!(who.call("messages.send", ask(&chat, &pin)).await.is_err());
        }
    }
    c.call("agents.update", json!({"id":a,"tools":["files.*"]})).await.unwrap();
    assert_eq!(c.call("messages.tool_choices", json!({"agent_id":a})).await.unwrap(), json!([]));
    assert!(c.call("messages.send", ask(&chat, &pin)).await.is_err());
    assert!(brain.seen().is_empty());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_exact_tool_can_run_through_search_wrappers_and_remembered_names() {
    let brain = Scripted::new([
        call("tools.search", json!({"query":"jobs"})),
        call("tools.call", json!({"name":OTHER,"input":{}})),
        call("mcp.recruit.basic", json!({})),
        call("mcp.list", json!({})),
        call("tools.call", json!({"name":"workflows.run","input":{}})),
        call("tools.call", json!({"name":JOBS,"input":{}})),
        call("agents.list", json!({})),
        answer("Done."),
    ]);
    let (c, chat, pin) = desk(&brain).await;
    server(&c, "agency").await;
    let sent = c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    eventually("tool results", || brain.last().is_some_and(|b| b.results.len() == 7)).await;
    let seen = brain.last().unwrap();
    assert!(seen.text().contains(JOBS));
    let results = &seen.results;
    let hits = results[0].as_ref().unwrap().to_string();
    assert!(hits.contains(JOBS) && !hits.contains(OTHER), "{hits}");
    assert!(results[1..5].iter().all(Result::is_err), "{results:?}");
    assert!(results[5].as_ref().unwrap().to_string().contains("Pine Studio"), "{results:?}");
    assert!(results[6].is_ok());
    assert_eq!(results[4].as_ref().unwrap_err().code, Code::Denied);
    let caller = caller(&c, &chat, &sent);
    assert!(caller.tool(OTHER).await.is_err());
    assert!(c.tool("gmail.send").await.is_ok());
    assert!(caller.tool("gmail.send").await.is_err());
    let history = c.call("messages.list", json!({"conversation_id":chat["id"]})).await.unwrap();
    for field in ["access_id", "server_id"] {
        let value = pin[field].as_str().unwrap();
        assert!(!seen.text().contains(value) && !history.to_string().contains(value));
        let leaked = c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM events WHERE data LIKE ?",
                    [format!("%{value}%")],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap();
        assert_eq!(leaked, 0);
    }
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn chosen_tools_cannot_launch_workflows_directly_or_through_the_model() {
    let cases = [
        ("workflows.run", json!({})),
        ("workflows.run", json!({"dry_run":true})),
        ("workflows.run_retry", json!({"id":"unused"})),
        ("workflows.test_run", json!({"workflow_id":"unused"})),
    ];
    let mut steps: Vec<_> = cases.iter().map(|(name, input)| call(name, input.clone())).collect();
    steps.push(answer("No workflow started."));
    let brain = Scripted::new(steps);
    let (c, chat, pin) = desk(&brain).await;
    let sent = c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    eventually("workflow results", || brain.last().is_some_and(|b| b.results.len() == cases.len())).await;
    let seen = brain.last().unwrap();
    let agent = caller(&c, &chat, &sent);
    for ((name, input), result) in cases.into_iter().zip(&seen.results) {
        assert_eq!(result.as_ref().unwrap_err().code, Code::Denied, "{name}");
        assert_eq!(agent.call(name, input).await.unwrap_err().code, Code::Denied, "{name}");
    }
    assert_eq!(c.call("approvals.list", json!({})).await.unwrap(), json!([]));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changed_effect_holds_only_that_request_and_releases_only_if_restored() {
    let brain = Scripted::echo();
    let (c, chat, pin) = desk(&brain).await;
    let id = json!({"id":chat["id"]});
    let at = json!({"conversation_id":chat["id"]});
    c.call("conversations.pause", id.clone()).await.unwrap();
    let sent = c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    assert_eq!(sent["delivery"], "queued");
    assert_eq!(c.call("messages.queue", at.clone()).await.unwrap()[0]["requested_tool"], pin);
    let agent = testkit::agent(&c.k, pin["agent_id"].as_str().unwrap());
    if let Ok(rows) = agent.call("messages.queue", at.clone()).await {
        assert!(rows[0].get("requested_tool").is_none());
    }
    c.call("messages.send", json!({"conversation_id":chat["id"],"text":"Plain"})).await.unwrap();
    let effect = |e: &str| json!({"id":pin["server_id"],"tool":JOBS,"effect":e});
    c.call("mcp.classify", effect("send")).await.unwrap();
    c.call("conversations.resume", id).await.unwrap();
    eventually("unrelated request still answered", || brain.last().is_some()).await;
    assert!(!brain.last().unwrap().text().contains(JOBS));
    let queue = c.call("messages.queue", at).await.unwrap();
    assert_eq!(queue[0]["reason"], "tool_unavailable");
    assert_eq!(queue[0]["state"], "after_stop");
    let release = json!({"id":sent["message_id"],"expected_text":"Find studios","expected":pin});
    assert!(c.call("messages.queue_continue", release.clone()).await.is_err());
    c.call("mcp.classify", effect("read")).await.unwrap();
    c.call("messages.queue_continue", release).await.unwrap();
    eventually("original tool restored", || brain.seen().len() >= 2).await;
    assert!(brain.last().unwrap().text().contains(JOBS));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn selection_never_steers_and_a_reused_name_cannot_inherit_pending_approval() {
    let brain = Scripted::new([Step::Hang]);
    let (c, chat, mut pin) = desk(&brain).await;
    c.call("mcp.classify", json!({"id":pin["server_id"],"tool":JOBS,"effect":"send"})).await.unwrap();
    pin = choice(&c, &chat).await;
    let sent = c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    eventually("working", || brain.last().is_some()).await;
    let mut again = ask(&chat, &pin);
    again["mode"] = json!("steer");
    let queued = c.call("messages.send", again).await.unwrap();
    assert_eq!(queued["delivery"], "queued");
    let steer = json!({"id":queued["message_id"],"expected_run_id":sent["run_id"],"expected_turn":1,"expected_text":"Find studios"});
    assert!(c.call("messages.queue_steer", steer).await.is_err());
    let actor = caller(&c, &chat, &sent);
    let ask = actor.call(JOBS, json!({})).await.unwrap_err();
    assert_eq!(ask.code, Code::ApprovalRequired, "{ask:?}");
    let approval = ask.data.unwrap()["approval_id"].clone();
    let yes = json!({"id":approval,"seen":testkit::seen(&approval),"approve":true});
    c.call("mcp.remove", json!({"id":pin["server_id"]})).await.unwrap();
    let fresh = server(&c, "recruit").await;
    assert_ne!(fresh, pin["server_id"]);
    assert!(actor.call(JOBS, json!({})).await.is_err());
    assert!(c.call("approvals.answer", yes).await.is_err());
    assert!(
        c.call("messages.edit", json!({"id":sent["message_id"],"text":"Edited","rerun":true})).await.is_err()
    );
    assert!(brain.last().unwrap().steered.is_empty());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_and_import_invalidate_old_pins_but_ordinary_refresh_keeps_them() {
    let brain = Scripted::echo();
    let (c, chat, mut pin) = desk(&brain).await;
    let ws = c.workspace().unwrap();
    for why in [Why::Arrived, Why::PutBack] {
        c.call("mcp.test", json!({"id":pin["server_id"]})).await.unwrap();
        assert_eq!(choice(&c, &chat).await, pin);
        c.k.db().write(|tx| hold::put(tx, ws, why)).unwrap();
        let wake = c.read(|db| c.k.waking(db, ws)).unwrap();
        c.k.wake("owner", ws, &wake.content, &Keep { all: true, ids: vec![] }).unwrap();
        assert!(c.call("messages.send", ask(&chat, &pin)).await.is_err());
        let renewed = choice(&c, &chat).await;
        assert_eq!(pin["server_id"], renewed["server_id"]);
        assert_eq!(pin["effect"], renewed["effect"]);
        assert_ne!(pin["access_id"], renewed["access_id"]);
        pin = renewed;
    }
    assert!(brain.seen().is_empty());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn change_a_held_selection_once_keep_everything_else_and_require_release() {
    let brain = Scripted::echo();
    let (c, chat, pin) = desk(&brain).await;
    let id = json!({"id":chat["id"]});
    let at = json!({"conversation_id":chat["id"]});
    c.call("conversations.pause", id.clone()).await.unwrap();
    let skill = c
        .call("skills.save", json!({"name":"recap","description":"Review","body":"Use notes."}))
        .await
        .unwrap();
    let file = c.call("files.write", json!({"path":"team.txt","text":"Draft"})).await.unwrap();
    let mut req = ask(&chat, &pin);
    req["skills"] = json!([skill["id"]]);
    req["files"] = json!([file["id"]]);
    let sent = c.call("messages.send", req).await.unwrap();
    let initial = c.call("messages.queue", at.clone()).await.unwrap()[0].clone();
    c.call("mcp.remove", json!({"id":pin["server_id"]})).await.unwrap();
    server(&c, "recruit").await;
    let fresh = choice(&c, &chat).await;
    let edit =
        json!({"id":sent["message_id"],"expected_text":"Find studios","expected":pin,"replacement":fresh});
    assert!(c.call("messages.queue_tool", edit.clone()).await.is_err());
    c.call("conversations.resume", id).await.unwrap();
    let actor = testkit::agent(&c.k, pin["agent_id"].as_str().unwrap());
    assert!(actor.call("messages.queue_tool", edit.clone()).await.is_err());
    for bad in [json!({"expected_text":"changed"}), json!({"expected":fresh}), json!({"replacement":pin})] {
        let mut wrong = edit.clone();
        wrong.as_object_mut().unwrap().extend(bad.as_object().unwrap().clone());
        assert!(c.call("messages.queue_tool", wrong).await.is_err());
    }
    let fixed = c.call("messages.queue_tool", edit.clone()).await.unwrap();
    assert_eq!(fixed["requested_tool"], fresh);
    assert_eq!(fixed["state"], "after_stop");
    assert_eq!(fixed["reason"], "");
    for field in ["text", "skills", "files", "conversation_id", "reply_to", "sender", "id"] {
        assert_eq!(fixed[field], initial[field]);
    }
    assert!(c.call("messages.queue_tool", edit).await.is_err());
    assert_eq!(c.call("messages.queue", at).await.unwrap()[0], fixed);
    assert!(brain.seen().is_empty());
    for stale in [
        json!({"id":sent["message_id"]}),
        json!({"id":sent["message_id"],"expected_text":"Find studios","expected":pin}),
        json!({"id":sent["message_id"],"expected_text":"Changed","expected":fresh}),
    ] {
        assert!(c.call("messages.queue_continue", stale).await.is_err());
    }
    c.call(
        "messages.queue_continue",
        json!({"id":sent["message_id"],"expected_text":"Find studios","expected":fresh}),
    )
    .await
    .unwrap();
    eventually("released", || brain.last().is_some()).await;
    assert!(brain.last().unwrap().text().contains(JOBS));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn helper_handoffs_keep_ordinary_tools_but_never_inherit_the_account() {
    let brain =
        Scripted::new([call("agents.message", json!({"to":"Cora","text":"Summarize."})), answer("Done.")]);
    brain.then([
        call(JOBS, json!({})),
        call("tools.call", json!({"name":OTHER,"input":{}})),
        call("agents.list", json!({})),
        answer("Summary."),
    ]);
    let (c, chat, pin) = desk(&brain).await;
    server(&c, "agency").await;
    c.call("agents.create", json!({"name":"Cora","role":"Writer"})).await.unwrap();
    c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    eventually("helper finished", || brain.seen().get(1).is_some_and(|b| b.results.len() == 3)).await;
    let helper = &brain.seen()[1];
    assert!(!helper.tools.iter().any(|n| n.starts_with("mcp.")));
    assert!(
        helper.results[0].is_err() && helper.results[1].is_err() && helper.results[2].is_ok(),
        "{helper:?}"
    );
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_after_restart_preserves_original_account_and_checks_lost_rights() {
    let brain = Scripted::new([chausar_providers::testkit::fail(Code::InvalidInput, "No answer")]);
    let (c, chat, pin) = desk(&brain).await;
    let sent = c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    let run = sent["run_id"].as_str().unwrap();
    eventually("failed run", || {
        c.read(|db| {
            Ok(db.query_row("SELECT state='failed' FROM runs WHERE id=?", [run], |r| r.get::<_, bool>(0))?)
        })
        .unwrap()
    })
    .await;
    let home = c.k.home().clone();
    c.k.shutdown().await;
    let next = Scripted::new([call(OTHER, json!({})), call(JOBS, json!({})), answer("Done.")]);
    let mut modules = chausar_engine::modules();
    modules.retain(|m| m.name() != "providers");
    modules.push(Box::new(chausar_providers::testkit::module(next.clone())));
    let k = testkit::open(home, chausar_kernel::Clock::manual(testkit::START), modules);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    assert_eq!(choice(&c, &chat).await, pin);
    server(&c, "agency").await;
    let retry = json!({"id":run});
    c.call("agents.update", json!({"id":pin["agent_id"],"tools":["files.*"]})).await.unwrap();
    assert_eq!(c.call("runs.resume", retry.clone()).await.unwrap_err().code, Code::Conflict);
    assert!(next.seen().is_empty());
    c.call("agents.update", json!({"id":pin["agent_id"],"tools":["mcp.*"]})).await.unwrap();
    c.call("runs.resume", retry).await.unwrap();
    eventually("retry", || next.last().is_some_and(|r| r.results.len() == 2)).await;
    let results = next.last().unwrap().results;
    assert!(results[0].is_err() && results[1].is_ok(), "{results:?}");
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_changed_chat_and_an_independently_edited_branch_keep_the_original_limits() {
    let brain = Scripted::new([Step::Hang]);
    let (c, chat, pin) = desk(&brain).await;
    let sent = c.call("messages.send", ask(&chat, &pin)).await.unwrap();
    eventually("working", || brain.last().is_some()).await;
    let agent = caller(&c, &chat, &sent);
    assert!(agent.tool(JOBS).await.is_ok());
    let inspect = json!({"id":sent["message_id"]});
    let expected = json!({"requested_tool":pin,"same_agent":true});
    assert_eq!(c.call("messages.tool_for_edit", inspect.clone()).await.unwrap(), expected);
    let member =
        c.k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, c.workspace().ok());
    for who in [&agent, &member] {
        assert!(who.call("messages.tool_for_edit", inspect.clone()).await.is_err());
    }
    let other = c.k.ctx(Actor::Owner, Some("unrelated"));
    assert!(other.call("messages.tool_for_edit", inspect.clone()).await.is_err());
    let branch = c
        .call("conversations.branch", json!({"id":chat["id"],"message_id":sent["message_id"]}))
        .await
        .unwrap();
    let history = c.call("messages.list", json!({"conversation_id":branch["id"]})).await.unwrap();
    assert!(!history.to_string().contains(pin["access_id"].as_str().unwrap()));
    let copy = &history[0]["id"];
    c.call("messages.edit", json!({"id":copy,"text":"First edit"})).await.unwrap();
    assert_eq!(c.call("messages.tool_for_edit", json!({"id":copy})).await.unwrap(), expected);
    let new = c.call("agents.create", json!({"name":"Cora"})).await.unwrap();
    c.call("conversations.update", json!({"id":chat["id"],"agent_ids":[new["id"]]})).await.unwrap();
    assert!(agent.tool(JOBS).await.is_err());
    assert_eq!(
        c.call("messages.tool_for_edit", inspect).await.unwrap(),
        json!({"requested_tool":pin,"same_agent":false})
    );
    c.call("mcp.remove", json!({"id":pin["server_id"]})).await.unwrap();
    server(&c, "recruit").await;
    let retry = json!({"id":copy,"text":"Try again","rerun":true});
    assert_eq!(c.call("messages.edit", retry).await.unwrap_err().code, Code::Conflict);
    c.k.shutdown().await;
}
