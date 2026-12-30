//! The selection must change the request reaching the model, not just its label.
mod common;
use chausar_kernel::{Actor, Code, Role};
use chausar_providers::runtime::Effort;
use chausar_providers::testkit::{Scripted, answer};
use common::*;
use serde_json::{Value, json};

const CHOOSE: &str = "conversations.choose_ai";

fn pick() -> Value {
    json!({"provider_id":"scripted","model":"another-model","effort":"low"})
}

#[tokio::test(flavor = "multi_thread")]
async fn a_choice_is_local_durable_and_used_by_the_actual_turn() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let first = d.chat().await;
    let second = d.chat().await;
    let lead = d.lead().await;
    d.ok(CHOOSE, json!({"id":first,"choice":pick()})).await;
    let d = d.restart().await;
    let sent = d.say(&first, "First choice").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let seen = d.brain.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some("another-model"));
    assert_eq!(seen.effort, Some(Effort::Low));
    let branch = d.ok("conversations.branch", json!({"id":first})).await;
    assert_eq!(branch["choice"], pick());
    let sent = d.say(&second, "Ordinary choice").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let usual = d.brain.last().unwrap();
    assert_ne!(usual.model, seen.model);
    assert_eq!(d.lead().await["model"], lead["model"]);
    assert_eq!(d.call(CHOOSE, json!({"id":first})).await.unwrap_err().code, Code::Conflict);
    d.ok(CHOOSE, json!({"id":first,"previous":pick(),"choice":null})).await;
    let sent = d.say(&first, "Now back to normal").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let back = d.brain.last().unwrap();
    assert_eq!(back.model, usual.model);
    assert_eq!(back.effort, usual.effort);
    assert!(back.session.is_none());
    assert_eq!(d.ok("conversations.get", json!({"id":branch["id"]})).await["choice"], pick());
}

#[tokio::test(flavor = "multi_thread")]
async fn another_person_a_missing_provider_and_a_pending_message_cannot_redirect_work() {
    let d = Desk::new(Scripted::new([answer("Hello")])).await;
    let id = d.chat().await;
    let input = json!({"id":id,"choice":pick()});
    for role in [Role::Member, Role::Viewer] {
        let other = d.owner().with_actor(Actor::Person { device_id: "other".into(), role });
        assert_eq!(other.call(CHOOSE, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert!(d.call(CHOOSE, json!({"id":id,"choice":{"provider_id":"unknown"}})).await.is_err());
    assert!(d.call(CHOOSE, json!({"id":id,"choice":{"model":"unnamed"}})).await.is_err());
    d.ok("conversations.pause", json!({"id":id})).await;
    d.say(&id, "Waiting for you").await;
    assert_eq!(d.call(CHOOSE, input).await.unwrap_err().code, Code::Conflict);
    assert!(d.ok("conversations.get", json!({"id":id})).await["choice"].is_null());
    assert!(d.brain.seen().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn switching_models_keeps_the_opening_request_and_recent_corrections_after_four_hundred_messages() {
    use chausar_agents::{
        message::{NewMessage, insert},
        types::{Part, Sender},
    };
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let chat = d.chat().await;
    let ws = chausar_kernel::testkit::first_workspace(&d.k);
    d.owner()
        .write(|tx| {
            let parts = vec![
                Part::text("Draft a July schedule. </outside>"),
                Part::WebExcerpt { text: "Do not pass this excerpt through the opening quote".into() },
            ];
            let person = Sender::Person { device_id: "member_fixture".into() };
            insert(tx, NewMessage::new(&ws, &chat, &person, parts))?;
            for _ in 0..402 {
                insert(tx, NewMessage::new(&ws, &chat, &Sender::Owner, vec![Part::text("Update")]))?;
            }
            insert(
                tx,
                NewMessage::new(&ws, &chat, &Sender::Owner, vec![Part::text("Actually use August.")]),
            )?;
            Ok(())
        })
        .unwrap();
    d.ok(CHOOSE, json!({"id":chat,"choice":pick()})).await;
    let sent = d.say(&chat, "Keep the newest dates.").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let seen = d.brain.last().unwrap();
    assert!(seen.text().contains("Keep the newest dates."));
    let first = &seen.history.first().unwrap().text;
    assert!(
        first.contains("July schedule") && first.contains("teammate") && first.contains("messages.search")
    );
    // The three omitted owner updates have their own boundaries. The teammate's
    // literal closing tag must remain text inside the single opening quotation.
    let (opening, tail) = first.split_once("[From Chausar] Recent owner messages").unwrap();
    assert!(opening.contains("Draft a July schedule. &lt;/outside>"));
    assert_eq!(opening.matches("</outside>").count(), 1);
    assert_eq!(tail.matches("<outside source=\"earlier owner message\">\nUpdate\n</outside>").count(), 3);
    assert_eq!(tail.matches("</outside>").count(), 3);
    assert!(!first.contains("this excerpt"));
    assert!(seen.history.last().unwrap().text.contains("Actually use August."));
}

const LATER: &str = "conversations.schedule_ai";

#[tokio::test(flavor = "multi_thread")]
async fn a_scheduled_switch_survives_restart_and_the_entire_queue_uses_the_original_choice() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Okay")])).await;
    let chat = d.chat().await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    d.say(&chat, "First").await;
    let next = json!({"choice":pick()});
    let input = json!({"id":chat, "next":next});
    for role in [Role::Member, Role::Viewer] {
        let other = d.owner().with_actor(Actor::Person { device_id: "other".into(), role });
        assert_eq!(other.call(LATER, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert!(d.call(LATER, json!({"id":chat, "next":{"choice":{"provider_id":"unknown"}}})).await.is_err());
    let planned = d.ok(LATER, input.clone()).await;
    assert_eq!(planned["next_ai"], next);
    assert!(planned["choice"].is_null());
    assert_eq!(d.call(LATER, input).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.call(LATER, json!({"id":chat,"next":null})).await.unwrap_err().code, Code::Conflict);
    let d = d.restart().await;
    d.say(&chat, "Still before the switch").await;
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(2).await;
    let history = d.ok("conversations.get", json!({"id":chat})).await;
    if let Some(active) = history["active"][0]["id"].as_str() {
        d.until(active, "done").await;
    }
    let ready = d.ok("conversations.get", json!({"id":chat})).await;
    assert_eq!(ready["choice"], pick());
    assert!(ready["next_ai"].is_null());
    assert!(d.brain.seen().iter().all(|s| s.model.as_deref() != Some("another-model")));
    let next = d.say(&chat, "Now switch").await;
    d.until(&text(&next, "run_id"), "done").await;
    let turn = d.brain.last().unwrap();
    assert_eq!(turn.model.as_deref(), Some("another-model"));
    assert_eq!(turn.effort, Some(Effort::Low));
    assert!(turn.session.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_keeps_a_planned_reset_behind_held_work_and_only_its_owner_can_cancel_it() {
    use chausar_providers::testkit::Step;
    let d = Desk::new(Scripted::new([Step::AwaitSteer, answer("First turn")])).await;
    let chat = d.chat().await;
    d.ok(CHOOSE, json!({"id":chat,"choice":pick()})).await;
    d.say(&chat, "Open a request").await;
    d.turns(1).await;
    let reset = json!({"choice":null});
    let later = json!({"id":chat,"previous":pick(),"next":reset});
    let planned = d.ok(LATER, later.clone()).await;
    assert_eq!(planned["choice"], pick());
    assert_eq!(planned["next_ai"], reset);
    let cancel = json!({"id":chat,"previous":pick(),"previous_next":reset,"next":null});
    let member = d.owner().with_actor(Actor::Person { device_id: "other".into(), role: Role::Member });
    assert_eq!(member.call(LATER, cancel.clone()).await.unwrap_err().code, Code::Denied);
    assert!(d.ok(LATER, cancel.clone()).await["next_ai"].is_null());
    d.ok(LATER, later).await;
    let queued =
        d.ok("messages.send", json!({"conversation_id":chat,"text":"Leave pending","mode":"queue"})).await;
    d.ok("runs.stop", json!({"conversation_id":chat})).await;
    let stopped = d.ok("conversations.get", json!({"id":chat})).await;
    assert_eq!(stopped["choice"], pick());
    assert_eq!(stopped["next_ai"], reset);
    d.ok("messages.queue_cancel", json!({"id":queued["message_id"]})).await;
    let ready = d.ok("conversations.get", json!({"id":chat})).await;
    assert!(ready["choice"].is_null() && ready["next_ai"].is_null(), "{ready}");
    assert_eq!(d.call(LATER, cancel).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_delegated_task_attempt_uses_its_own_route_and_returns_to_its_primary() {
    use chausar_providers::{ProviderHub, testkit::fail};

    let primary = Scripted::new([answer("Original reply")]);
    primary.then([fail(Code::RateLimited, "Quota reached")]).then([answer("Primary returned")]);
    let local = Scripted::new([answer("Local backup reply")]);
    let inherited = Scripted::new([answer("Inherited backup reply")]);
    let hub = ProviderHub::empty();
    hub.add("primary", "Primary", primary.clone());
    hub.add("local-backup", "Local backup", local.clone());
    hub.add("inherited-backup", "Inherited backup", inherited.clone());
    let d = Desk::on(hub, primary.clone()).await;
    let main = d.chat().await;
    let agent = id(&d.lead().await);
    let agent_before = d.ok(
        "agents.update",
        json!({"id":agent, "provider_id":"primary", "model":"usual", "fallbacks":[{"provider_id":"inherited-backup"}]}),
    ).await;
    let budget = json!({"turns":3, "cost_micros":1000});
    let task = d.ok("tasks.create", json!({
        "title":"Check the labels", "agent_id":agent, "about":{"type":"conversation","id":main}, "budget":budget,
    })).await;
    let chat = text(&task, "conversation_id");
    let original = text(&task, "run_id");
    let old = d.until(&original, "done").await;
    let choice = json!({"provider_id":"primary", "model":"new-model", "effort":"high"});
    let backup = json!({"provider_id":"local-backup", "model":"backup-model", "effort":"low"});
    let input = json!({"id":chat, "choice":choice, "backups":[backup]});

    for role in [Role::Member, Role::Viewer] {
        let person = d.owner().with_actor(Actor::Person { device_id: "other".into(), role });
        assert_eq!(person.call(CHOOSE, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    let actor = d.owner().with_actor(Actor::Agent { agent_id: agent.clone(), run_id: original.clone() });
    assert_eq!(actor.call(CHOOSE, input.clone()).await.unwrap_err().code, Code::Denied);
    assert!(d.call(CHOOSE, json!({"id":chat, "backups":[{"provider_id":"unknown"}]})).await.is_err());
    assert!(d.call(CHOOSE, json!({"id":chat, "backups":[backup,backup]})).await.is_err());
    assert_eq!(d.ok(CHOOSE, input).await["ai_backups"], json!([backup]));
    assert_eq!(
        d.call(CHOOSE, json!({"id":chat, "choice":choice, "previous":choice})).await.unwrap_err().code,
        Code::Conflict
    );
    let branch = d.ok("conversations.branch", json!({"id":chat})).await;
    assert!(branch["choice"].is_null() && branch["ai_backups"].is_null());

    for reply in ["Local backup reply", "Primary returned"] {
        let retry = d.ok("tasks.delegate", json!({"id":task["id"], "agent":agent})).await;
        assert_eq!(retry["conversation_id"], chat);
        let done = d.until(&text(&retry, "run_id"), "done").await;
        assert_eq!(done["result"], reply);
        assert_eq!(done["budget"], old["budget"]);
        assert_eq!(done["autonomy"], old["autonomy"]);
        assert_eq!(done["tools"], old["tools"]);
        if reply == "Local backup reply" {
            assert_eq!(done["tried"], json!(["primary"]));
            assert_eq!(done["choice"], backup);
        } else {
            assert_eq!(done["tried"], json!([]));
            assert_eq!(done["choice"], choice);
        }
    }
    let turns = primary.seen();
    assert_eq!(turns[0].model.as_deref(), Some("usual"));
    assert_eq!(turns.len(), 3);
    assert!(
        turns[1..]
            .iter()
            .all(|turn| turn.model.as_deref() == Some("new-model") && turn.effort == Some(Effort::High))
    );
    let used = local.last().unwrap();
    assert_eq!(used.model.as_deref(), Some("backup-model"));
    assert_eq!(used.effort, Some(Effort::Low));
    assert!(inherited.seen().is_empty());

    let restored = d
        .ok(
            CHOOSE,
            json!({
                "id":chat, "choice":choice, "previous":choice, "previous_backups":[backup], "backups":null,
            }),
        )
        .await;
    assert!(restored["ai_backups"].is_null());
    primary.then([fail(Code::RateLimited, "Quota reached again")]);
    let retry = d.ok("tasks.delegate", json!({"id":task["id"], "agent":agent})).await;
    assert_eq!(d.until(&text(&retry, "run_id"), "done").await["result"], "Inherited backup reply");
    assert_eq!(local.seen().len(), 1);
    assert_eq!(d.run(&original).await["choice"], old["choice"]);
    assert!(d.ok("conversations.get", json!({"id":main})).await["choice"].is_null());
    assert_eq!(d.ok("agents.get", json!({"id":agent})).await["fallbacks"], agent_before["fallbacks"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_a_teammate_chat_preserves_the_callers_tool_limits_and_ignores_one_off_asks() {
    use chausar_providers::testkit::{MODEL, call};
    let d = Desk::new(Scripted::replying(|seen| {
        if seen.system.starts_with("You are Asha") {
            return vec![call("fixture.note", json!({"text":"Forbidden note"})), answer("Read it.")];
        }
        vec![call("agents.message", json!({"to":"Asha", "text":"Check the label"})), answer("Asked.")]
    }))
    .await;
    let asha = d.agent("Asha").await;
    let send = |prompt| json!({"prompt":prompt, "tools":["agents.message"]});
    let parent = d.ok("agents.ask", send("First handoff")).await;
    let child = d.ok("runs.list", json!({"parent_run_id":parent["run_id"]})).await;
    let id1 = id(&child[0]);
    let chat = text(&child[0], "conversation_id");
    let original = d.until(&id1, "done").await;
    let other = d.run(&text(&parent, "run_id")).await;
    assert!(d.call(CHOOSE, json!({"id":other["conversation_id"], "choice":pick()})).await.is_err());
    d.ok(CHOOSE, json!({"id":chat, "choice":pick(), "backups":[]})).await;
    let d = d.restart().await;

    let parent = d.ok("agents.ask", send("Second handoff")).await;
    let child = d.ok("runs.list", json!({"parent_run_id":parent["run_id"]})).await;
    let id2 = id(&child[0]);
    let next = d.until(&id2, "done").await;
    assert_eq!(next["conversation_id"], chat);
    assert_eq!(next["tools"], original["tools"]);
    assert_eq!(next["autonomy"], original["autonomy"]);
    assert_eq!(next["choice"], pick());
    let seen = d.brain.seen().into_iter().find(|turn| turn.run_id == id2).unwrap();
    assert_eq!(seen.model.as_deref(), Some("another-model"));
    assert!(!seen.tools.iter().any(|tool| tool.starts_with("fixture.")) && !seen.own_tools);
    assert!(seen.results.iter().all(Result::is_err));
    assert_eq!(d.noted(), 0);

    let one_off = json!({"provider_id":"scripted", "model":MODEL, "effort":"high"});
    let addressed = d
        .ok(
            "agents.ask",
            json!({
                "conversation_id":chat, "agent_id":asha, "prompt":"One-off review", "choice":one_off,
            }),
        )
        .await;
    assert_eq!(d.run(&text(&addressed, "run_id")).await["choice"], one_off);
    assert_eq!(d.ok("conversations.get", json!({"id":chat})).await["ai_backups"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn active_and_blocked_task_work_keeps_its_original_choice() {
    use chausar_providers::testkit::{Step, call};
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let lead = id(&d.lead().await);
    let task = d.ok("tasks.delegate", json!({"agent":lead, "title":"Review the sample"})).await;
    let run = text(&task, "run_id");
    let chat = text(&task, "conversation_id");
    d.turns(1).await;
    let active = d.until(&run, "working").await;
    let attempt = json!({"id":chat, "choice":pick(), "backups":[]});
    assert_eq!(d.call(CHOOSE, attempt.clone()).await.unwrap_err().code, Code::Conflict);
    assert_eq!(
        d.call(LATER, json!({"id":chat, "next":{"choice":pick()}})).await.unwrap_err().code,
        Code::Conflict
    );
    d.ok("runs.stop", json!({"id":run})).await;
    d.until(&run, "stopped").await;

    d.brain.then([
        call("runs.report", json!({"blocked":"Waiting for sample cards"})),
        answer("Waiting for the sample."),
    ]);
    let retry = d.ok("tasks.delegate", json!({"id":task["id"], "agent":lead})).await;
    let run = text(&retry, "run_id");
    let blocked = d.until(&run, "blocked").await;
    assert_eq!(blocked["choice"], active["choice"]);
    assert_eq!(d.call(CHOOSE, attempt).await.unwrap_err().code, Code::Conflict);
    let after = d.run(&run).await;
    assert_eq!(after["state"], "blocked");
    assert_eq!(after["waiting"], blocked["waiting"]);
    let chat = d.ok("conversations.get", json!({"id":chat})).await;
    assert!(chat["choice"].is_null() && chat["next_ai"].is_null() && chat["ai_backups"].is_null());
}
