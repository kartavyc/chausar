//! A discussion is a clean timeline with the team's current routing rules.
mod common;
use chausar_kernel::{Actor, Code};
use chausar_providers::testkit::{Scripted, Step, answer};
use common::*;
use serde_json::{Value, json};

async fn group(d: &Desk) -> (String, String, String) {
    let first = d.agent("Asha").await;
    let next = d.agent("Ravi").await;
    let channel =
        id(&d.ok("conversations.create", json!({"title":"Workshop","agent_ids":[first,next]})).await);
    (channel, first, next)
}
async fn discussion(d: &Desk, channel: &str, title: &str) -> String {
    id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":title})).await)
}
async fn get(d: &Desk, id: &str) -> Value {
    d.ok("conversations.get", json!({"id":id})).await
}

#[tokio::test(flavor = "multi_thread")]
async fn timelines_tasks_and_read_positions_are_independent_but_lead_and_settings_follow_the_team() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Acknowledged")])).await;
    let (channel, a, b) = group(&d).await;
    let private = d.chat().await;
    chausar_kernel::testkit::agent(&d.k, &b)
        .call("memory.save", json!({"text":"The estimate is secretCanary","private":true}))
        .await
        .unwrap();
    for (chat, phrase) in [(&private, "privateCanary"), (&channel, "parentCanary")] {
        let sent = d.say(chat, phrase).await;
        d.until(&text(&sent, "run_id"), "done").await;
    }
    let one = discussion(&d, &channel, "Art").await;
    let two = discussion(&d, &channel, "Costs").await;
    let c = get(&d, &one).await;
    assert!(c["parent_id"].is_null());
    assert_eq!(c["channel_id"], channel);
    assert_eq!(c["agent_ids"], json!([a, b]));
    assert_eq!(c["preview"], "");
    assert_eq!(c["unread"], 0);
    let choice = json!({"provider_id":"scripted","model":"another-model","effort":"low"});
    d.ok("conversations.choose_ai", json!({"id":channel,"choice":choice})).await;
    assert!(
        d.call("conversations.choose_ai", json!({"id":one,"previous":choice,"choice":null})).await.is_err()
    );
    let settings = json!({"id":channel,"revision":"","purpose":"Parent notes","picture":null,"folder":"Design","quiet":true});
    d.ok("conversations.set_channel", settings.clone()).await;
    assert!(d.call("conversations.set_channel", settings).await.is_err());
    d.ok("conversations.update", json!({"id":channel,"agent_ids":[b,a]})).await;
    d.ok("agents.update", json!({"id":b,"notify":"everything"})).await;
    let d = d.restart().await;
    for child in [&one, &two] {
        let c = get(&d, child).await;
        assert_eq!(c["agent_ids"], json!([b, a]));
        assert_eq!(c["choice"], choice);
        assert_eq!(c["channel_quiet"], true);
        let sent = d.say(child, if child == &one { "artCanary" } else { "estimate" }).await;
        let run = d.until(&text(&sent, "run_id"), "done").await;
        assert_eq!(run["agent_id"], b);
        let seen = d.brain.last().unwrap();
        assert!(seen.session.is_none());
        assert_eq!(seen.model.as_deref(), Some("another-model"));
        for word in ["privateCanary", "parentCanary", "Parent notes", "secretCanary"] {
            assert!(!seen.text().contains(word));
        }
        if child == &two {
            assert!(!seen.text().contains("artCanary"));
        }
    }
    let alerts = || d.ok("runs.notices", json!({}));
    assert_eq!(alerts().await, json!([]));
    let mut settings = d.ok("conversations.channel", json!({"id":channel})).await;
    settings["quiet"] = json!(false);
    d.ok("conversations.set_channel", settings).await;
    assert_eq!(alerts().await.as_array().unwrap().len(), 2);
    d.ok("conversations.read", json!({"id":one})).await;
    assert_eq!(alerts().await[0]["conversation_id"], two);
    assert_eq!(get(&d, &one).await["unread"], 0);
    assert_eq!(get(&d, &two).await["unread"], 1);
    assert_eq!(get(&d, &channel).await["unread"], 1);
    let about = json!({"type":"conversation","id":one});
    d.ok("tasks.create", json!({"title":"Poster","about":about})).await;
    for chat in [&channel, &one, &two] {
        let board = d.ok("tasks.board", json!({"conversation_id":chat})).await;
        assert_eq!(board["tasks"].as_array().unwrap().len(), usize::from(chat == &one));
    }
    let list = d.ok("conversations.list", json!({"channel_id":channel,"agent_id":b})).await;
    assert_eq!(list.as_array().unwrap().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn archive_restores_only_its_own_discussions_and_keeps_their_pauses_across_restart() {
    let d = Desk::new(Scripted::echo()).await;
    let (parent, _, _) = group(&d).await;
    let open = discussion(&d, &parent, "Open").await;
    let paused = discussion(&d, &parent, "Paused").await;
    let closed = discussion(&d, &parent, "Closed").await;
    d.ok("conversations.pause", json!({"id":paused})).await;
    d.say(&paused, "Keep waiting").await;
    d.ok("conversations.archive", json!({"id":closed})).await;
    d.ok("conversations.archive", json!({"id":parent})).await;
    for id in [&open, &closed, &paused] {
        assert_eq!(get(&d, id).await["state"], "archived");
        assert!(d.call("conversations.restore", json!({"id":id})).await.is_err());
        assert!(d.call("messages.send", json!({"conversation_id":id,"text":"Wake"})).await.is_err());
    }
    assert!(d.call("conversations.remove", json!({"id":parent})).await.is_err());
    let d = d.restart().await;
    d.ok("conversations.restore", json!({"id":parent})).await;
    assert_eq!(get(&d, &open).await["state"], "open");
    assert_eq!(get(&d, &paused).await["state"], "paused");
    assert_eq!(get(&d, &closed).await["state"], "archived");
    assert!(d.brain.seen().is_empty());
    d.ok("conversations.restore", json!({"id":closed})).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_an_agent_stops_work_and_refuses_old_drafts_replies_tasks_and_queued_mentions() {
    let brain = Scripted::new([answer("Original")]);
    brain.then([Step::Hang]);
    let d = Desk::new(brain).await;
    let (parent, a, b) = group(&d).await;
    let id = discussion(&d, &parent, "Proposal").await;
    let sent = d.say(&id, "Start").await;
    d.until(&text(&sent, "run_id"), "done").await;
    let messages = d.ok("messages.list", json!({"conversation_id":id})).await;
    let reply = messages.as_array().unwrap().iter().find(|m| m["sender"]["kind"] == "agent").unwrap();
    let run = text(&d.say(&id, "Wait").await, "run_id");
    d.turns(2).await;
    for text in ["Implicit lead", "@Asha only", "@everyone"] {
        d.ok("messages.send", json!({"conversation_id":id,"text":text,"mode":"queue"})).await;
    }
    d.ok("conversations.update", json!({"id":parent,"agent_ids":[b]})).await;
    assert_eq!(d.run(&run).await["state"], "stopped");
    assert_eq!(get(&d, &id).await["agent_ids"], json!([b]));
    let pending = d.ok("messages.queue", json!({"conversation_id":id})).await;
    assert_eq!(pending.as_array().unwrap().len(), 3);
    for item in pending.as_array().unwrap() {
        assert_eq!(item["reason"], "recipient_unavailable");
        assert!(d.call("messages.queue_continue", json!({"id":item["id"]})).await.is_err());
    }
    for i in [
        json!({"conversation_id":id,"text":"Old","expected_agents":[a,b]}),
        json!({"conversation_id":id,"text":"Old","to":[a]}),
        json!({"conversation_id":id,"text":"Old","reply_to":reply["id"]}),
    ] {
        assert_eq!(d.call("messages.send", i).await.unwrap_err().code, Code::Conflict);
    }
    assert!(
        d.call("tasks.create", json!({"title":"Old","agent_id":a,"about":{"type":"conversation","id":id}}))
            .await
            .is_err()
    );
    assert!(
        d.call("agents.ask", json!({"conversation_id":id,"agent_id":a,"prompt":"Old","background":true}))
            .await
            .is_err()
    );
    assert!(d.call("conversations.update", json!({"id":id,"agent_ids":[a]})).await.is_err());
    assert_eq!(d.brain.seen().len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_agent_cannot_finish_or_restart_an_assignment_from_a_discussion() {
    let d = Desk::new(Scripted::new([Step::Hang])).await;
    let (parent, a, b) = group(&d).await;
    let chat = discussion(&d, &parent, "Booth").await;
    let task = d
        .ok(
            "tasks.create",
            json!({"title":"Prepare the booth","agent_id":a,
        "about":{"type":"conversation","id":chat}}),
        )
        .await;
    let run = text(&task, "run_id");
    d.turns(1).await;
    d.ok("conversations.update", json!({"id":parent,"agent_ids":[b]})).await;
    assert_eq!(d.run(&run).await["state"], "stopped");
    assert!(d.call("runs.resume", json!({"id":run})).await.is_err());
    assert!(d.call("tasks.delegate", json!({"id":task["id"],"agent":a})).await.is_err());
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_discussion_cannot_be_a_private_import_branch_or_agent_created_back_door() {
    let d = Desk::new(Scripted::echo()).await;
    let (parent, a, _) = group(&d).await;
    let child = discussion(&d, &parent, "First").await;
    let direct = d.chat().await;
    let remote = id(&d.ok("workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await);
    let elsewhere = d.k.ctx(Actor::Owner, Some(&remote));
    for (op, input) in [
        ("conversations.discuss", json!({"channel_id":parent,"title":"Across"})),
        ("conversations.channel", json!({"id":parent})),
        ("conversations.get", json!({"id":child})),
    ] {
        assert_eq!(elsewhere.call(op, input).await.unwrap_err().code, Code::NotFound);
    }
    let branch = id(&d.ok("conversations.branch", json!({"id":parent})).await);
    for id in [&direct, &child, &branch] {
        assert!(d.call("conversations.discuss", json!({"channel_id":id,"title":"Wrong"})).await.is_err());
    }
    assert!(
        d.call("conversations.discuss", json!({"channel_id":parent,"title":"Wrong","parent_id":direct}))
            .await
            .is_err()
    );
    let mut settings = d.ok("conversations.channel", json!({"id":parent})).await;
    settings["folder"] = json!("../elsewhere");
    assert!(d.call("conversations.set_channel", settings.clone()).await.is_err());
    settings["folder"] = json!("");
    settings["picture"] = json!("https://invalid.test/picture");
    assert!(d.call("conversations.set_channel", settings.clone()).await.is_err());
    settings["picture"] = Value::Null;
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":a,"autonomy":level})).await;
        let run = text(&d.say(&child, "Check").await, "run_id");
        d.until(&run, "done").await;
        let ctx = d.owner().with_actor(Actor::Agent { agent_id: a.clone(), run_id: run });
        for (op, i) in [
            ("conversations.discuss", json!({"channel_id":parent,"title":"Forged"})),
            ("conversations.channel", json!({"id":parent})),
            ("conversations.set_channel", settings.clone()),
        ] {
            assert!(ctx.call(op, i).await.is_err());
        }
    }
}
