//! An opted-in channel makes one selection and tracks each answer as a root task.
mod common;

use chausar_kernel::{Actor, Code, Role, testkit};
use chausar_providers::testkit::{Scripted, Step, answer, data, fail};
use common::*;
use serde_json::{Value, json};
use std::time::Duration;

async fn team(d: &Desk) -> (String, [String; 3]) {
    let lead = d.agent("Leela").await;
    let design = id(&d.ok("agents.create", json!({"name":"Asha","role":"Design"})).await);
    let research = id(&d.ok("agents.create", json!({"name":"Ravi","role":"Research"})).await);
    let team = [lead, design, research];
    (id(&d.ok("conversations.create", json!({"agent_ids":team})).await), team)
}

async fn setting(d: &Desk, chat: &str) -> Value {
    d.ok("conversations.channel", json!({"id":chat})).await
}

async fn enable(d: &Desk, chat: &str, limit: u32) {
    let mut change = setting(d, chat).await;
    change["automatic_routing"] = json!(true);
    change["handoff_limit"] = json!(limit);
    assert_eq!(d.ok("conversations.set_channel", change).await["automatic_routing"], true);
}

async fn settled(d: &Desk, message: &str) {
    let k = d.k.clone();
    let id = message.to_owned();
    testkit::eventually("channel routing settles", move || {
        k.db()
            .read(|db| {
                Ok(db
                    .prepare_cached("SELECT 1 FROM channel_route_requests WHERE id=? AND state='settled'")?
                    .exists([&id])?)
            })
            .unwrap()
    })
    .await;
}

async fn runs(d: &Desk, chat: &str) -> Vec<Value> {
    d.ok("runs.list", json!({"conversation_id":chat})).await.as_array().unwrap().clone()
}

// The default scripted desk intentionally has no usage store. Use the real
// account and metering module for both sides of this restart.
async fn metered_desk(previous: Option<Desk>) -> Desk {
    use chausar_agents::Agents;
    use chausar_kernel::Clock;
    use chausar_providers::{
        backend::{Found, Health},
        manage::{ProviderKind, Providers},
        runtime::Runtime,
        testkit::{Account, PROVIDER},
    };
    use std::sync::Arc;

    let fresh = previous.is_none();
    let (home, clock, brain, world) = match previous {
        Some(Desk { k, home, clock, brain, world }) => {
            k.shutdown().await;
            (home, clock, brain, world)
        }
        None => (
            testkit::temp_home(),
            Clock::manual(testkit::START),
            Scripted::echo(),
            Arc::new(World::default()),
        ),
    };
    let health = Health { models: brain.models().await.unwrap(), ..Health::new(Found::Proven) };
    let account = Account::with_one_request(brain.clone(), health);
    let k = testkit::open(
        home.clone(),
        clock.clone(),
        vec![
            Box::new(Providers::only(vec![(PROVIDER, "Channel test", ProviderKind::Api, account)])),
            Box::new(Fixture(world.clone())),
            Box::new(Agents),
        ],
    );
    k.start().await.unwrap();
    let desk = Desk { k, home, clock, brain, world };
    if fresh {
        assert_eq!(desk.ok("providers.connect", json!({"id":PROVIDER})).await["state"], "ready");
    }
    desk
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replayed_send_reuses_one_selection_and_two_independent_tasks_in_the_discussion() {
    let d = metered_desk(None).await;
    // Connecting a metered provider performs one separate account check.
    let setup = d.brain.seen();
    assert_eq!(setup.len(), 1);
    assert!(setup[0].run_id.starts_with("test_"));
    let (channel, [lead, design, research]) = team(&d).await;
    assert_eq!(setting(&d, &channel).await["automatic_routing"], false);
    enable(&d, &channel, 2).await;
    let chat = id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":"Workshop"})).await);
    d.brain
        .then([data(json!({"picks":[
            {"agent_id":design,"reason":"Can review the poster"},
            {"agent_id":research,"reason":"Can check the audience"}
        ]}))])
        .then([answer("Move the title to the left.")])
        .then([answer("Offer an example for new visitors.")]);
    let request = json!({
        "conversation_id":chat, "text":"Review the layout and the audience.",
        "expected_agents":[lead,design,research], "request_id":uuid::Uuid::new_v4().to_string()
    });
    let (one, two) =
        tokio::join!(d.call("messages.send", request.clone()), d.call("messages.send", request.clone()));
    let sent = one.unwrap();
    assert_eq!(sent, two.unwrap());
    let request_message = text(&sent, "message_id");
    settled(&d, &request_message).await;
    let roots = runs(&d, &chat).await;
    assert_eq!(roots.len(), 2);
    let answers = [(design, "Move the title to the left."), (research, "Offer an example for new visitors.")];
    for (agent, result) in answers {
        let root = roots.iter().find(|r| r["agent_id"] == agent).unwrap();
        assert_eq!(root["id"], root["root_run_id"]);
        assert!(root["parent_run_id"].is_null());
        d.until(&id(root), "done").await;
        let task = d.ok("tasks.get", json!({"id":root["task_id"]})).await;
        assert_eq!(task["state"], "done");
        assert_eq!(task["agent_id"], agent);
        assert_eq!(task["result"], result);
        assert_eq!(task["run_id"], root["id"]);
        assert_eq!(task["about"]["id"], chat);
        assert!(task["parent_id"].is_null());
    }
    assert_ne!(roots[0]["task_id"], roots[1]["task_id"]);
    let transcript = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let transcript = transcript.as_array().unwrap();
    assert_eq!(transcript.len(), 4);
    let notice = transcript.iter().find(|m| m["sender"]["kind"] == "chausar").unwrap();
    assert_eq!(notice["parts"][0]["text"], "Leela chose these recipients.");
    for root in &roots {
        let answer = transcript.iter().find(|m| m["run_id"] == root["id"]).unwrap();
        assert_eq!(answer["reply_to"], request_message);
        assert!(
            notice["parts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["kind"] == "task" && p["id"] == root["task_id"])
        );
    }
    let seen = &d.brain.seen()[setup.len()..];
    assert_eq!(seen.len(), 3);
    assert!(seen[0].session.is_none() && seen[0].history.is_empty() && seen[0].tools.is_empty());
    assert!(!seen[0].network && !seen[0].own_tools && !seen[0].had_mcp);
    assert!(seen[0].text().contains("Design") && seen[0].text().contains("Research"));
    assert!(!seen[2].text().contains("Move the title to the left."));
    assert!(!seen[2].history.iter().any(|p| p.text.contains("Move the title to the left.")));
    let charged =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*), sum(cost_micros) FROM usage_records WHERE run_id=?",
                    [seen[0].run_id.as_str()],
                    |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
                )?)
            })
            .unwrap();
    assert_eq!(charged, (1, 50));

    let d = metered_desk(Some(d)).await;
    assert_eq!(d.ok("messages.send", request.clone()).await, sent);
    let mut changed = request;
    changed["text"] = json!("A different message under the same request ID.");
    assert_eq!(d.call("messages.send", changed).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.brain.seen().len(), setup.len() + 3);
    assert_eq!(runs(&d, &chat).await.len(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unusable_completed_selection_is_charged_once_and_never_marked_uncertain() {
    let d = metered_desk(None).await;
    let (chat, _) = team(&d).await;
    enable(&d, &chat, 2).await;
    d.brain.then([answer("This is not a list of recipients.")]);
    let request = json!({
        "conversation_id":chat, "text":"Review the poster.",
        "request_id":uuid::Uuid::new_v4().to_string()
    });
    let sent = d.ok("messages.send", request.clone()).await;
    let message = text(&sent, "message_id");
    settled(&d, &message).await;
    assert_eq!(d.ok("messages.send", request).await, sent);
    assert!(runs(&d, &chat).await.is_empty());
    let route = format!("route:{message}");
    let records =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT r.state, r.attempts, count(u.turn), sum(u.cost_micros)
             FROM receipts r JOIN usage_records u ON r.key=u.run_id
             WHERE r.key=? AND r.tool='agents.route_channel' GROUP BY r.id",
                    [&route],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                            r.get::<_, i64>(3)?,
                        ))
                    },
                )?)
            })
            .unwrap();
    assert_eq!(records, ("confirmed".into(), 1, 1, 50));
    assert_eq!(d.brain.seen().iter().filter(|s| s.run_id == route).count(), 1);
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert_eq!(messages.as_array().unwrap().len(), 2);
    assert_eq!(messages[0]["sender"]["kind"], "chausar");
    assert!(messages[0]["parts"][0]["text"].as_str().unwrap().contains("could not choose recipients"));
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn manual_default_mentions_replies_the_only_available_agent_and_zero_limit_use_no_selection() {
    let d = Desk::new(Scripted::replying(|_| vec![answer("Ready.")])).await;
    let (chat, [lead, design, research]) = team(&d).await;
    let direct = |a: Value| text(&a, "run_id");
    let before = direct(d.say(&chat, "Prepare the workshop.").await);
    assert_eq!(d.until(&before, "done").await["agent_id"], lead);
    let mut owner_change = setting(&d, &chat).await;
    owner_change["automatic_routing"] = json!(true);
    let bogus_member =
        d.owner().with_actor(Actor::Person { device_id: "unpaired".into(), role: Role::Member });
    assert!(bogus_member.call("conversations.set_channel", owner_change.clone()).await.is_err());
    assert_eq!(setting(&d, &chat).await["automatic_routing"], false);
    d.ok("conversations.set_channel", owner_change).await;

    let sent = d.say(&chat, "@Ravi provide an example.").await;
    assert_eq!(d.until(&direct(sent), "done").await["agent_id"], research);
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    let follow = d
        .ok(
            "messages.send",
            json!({
                "conversation_id":chat,"reply_to":messages[0]["id"],"text":"Add one example."
            }),
        )
        .await;
    assert_eq!(d.until(&direct(follow), "done").await["agent_id"], research);

    let picked =
        d.ok("messages.send", json!({"conversation_id":chat,"to":[design],"text":"Review the title."})).await;
    assert_eq!(d.until(&direct(picked), "done").await["agent_id"], design);
    d.ok("agents.pause", json!({"id":lead})).await;
    d.ok("agents.pause", json!({"id":design})).await;
    let sole = direct(d.say(&chat, "Confirm the checklist.").await);
    assert_eq!(d.until(&sole, "done").await["agent_id"], research);
    d.ok("agents.resume", json!({"id":lead})).await;
    enable(&d, &chat, 0).await;
    let no_handoffs = direct(d.say(&chat, "Confirm the time.").await);
    assert_eq!(d.until(&no_handoffs, "done").await["agent_id"], lead);
    assert_eq!(d.brain.seen().len(), 6);
    assert!(d.brain.seen().iter().all(|turn| !turn.system.contains("Choose which team members")));
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_roster_during_the_sample_leaves_a_notice_and_no_tasks() {
    let d = Desk::new(Scripted::echo()).await;
    let (chat, [lead, design, research]) = team(&d).await;
    enable(&d, &chat, 8).await;
    d.brain.then([
        Step::Pause(Duration::from_secs(2)),
        data(json!({"picks":[{"agent_id":design,"reason":"Design review"}]})),
    ]);
    let sent = d.say(&chat, "Review how it looks.").await;
    d.turns(1).await;
    d.ok(
        "conversations.update",
        json!({"id":chat,"expected_agents":[lead,design,research],"agent_ids":[lead,research]}),
    )
    .await;
    settled(&d, &text(&sent, "message_id")).await;
    let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
    assert_eq!(messages[0]["sender"]["kind"], "chausar");
    assert!(text(&messages[0]["parts"][0], "text").contains("team changed"));
    assert!(runs(&d, &chat).await.is_empty());
    assert_eq!(d.brain.seen().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn malformed_over_limit_and_uncertain_selections_do_not_dispatch_or_retry() {
    let d = Desk::new(Scripted::echo()).await;
    let (chat, [lead, design, research]) = team(&d).await;
    enable(&d, &chat, 1).await;
    let cases = [
        vec![data(json!({"picks":[
            {"agent_id":design,"reason":"Design review"},
            {"agent_id":research,"reason":"Audience review"}
        ]}))],
        vec![data(json!({"picks":[{"agent_id":"not-a-member","reason":"A guess"}]}))],
        vec![fail(Code::Unavailable, "Fixture provider lost its reply")],
    ];
    for steps in cases {
        d.brain.then(steps);
        let input = json!({
            "conversation_id":chat,"text":"Review the layout.","request_id":uuid::Uuid::new_v4().to_string()
        });
        let sent = d.ok("messages.send", input.clone()).await;
        settled(&d, &text(&sent, "message_id")).await;
        assert_eq!(d.ok("messages.send", input).await, sent);
    }
    assert_eq!(d.brain.seen().len(), 3);
    assert!(runs(&d, &chat).await.is_empty());

    d.brain.then([data(json!({"picks":[]}))]).then([answer("What would you like us to check?")]);
    let sent = d.say(&chat, "Could you help?").await;
    settled(&d, &text(&sent, "message_id")).await;
    let roots = runs(&d, &chat).await;
    assert_eq!(roots.len(), 1);
    assert_eq!(d.until(&id(&roots[0]), "done").await["agent_id"], lead);
    assert_eq!(d.brain.seen().len(), 5);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bot_cannot_enable_routing_or_spend_the_channel_opt_in() {
    let d = Desk::new(Scripted::replying(|_| vec![Step::Hang])).await;
    let (chat, [lead, _, _]) = team(&d).await;
    let active = d.say(&chat, "@Leela wait for details.").await;
    let run = text(&active, "run_id");
    d.turns(1).await;
    let bot = d.owner().with_actor(Actor::Agent { agent_id: lead.clone(), run_id: run });
    let mut change = setting(&d, &chat).await;
    change["automatic_routing"] = json!(true);
    for autonomy in ["suggest", "prepare", "within_limits", "autonomous"] {
        d.ok("agents.update", json!({"id":lead,"autonomy":autonomy})).await;
        assert!(bot.call("conversations.set_channel", change.clone()).await.is_err());
    }
    assert_eq!(setting(&d, &chat).await["automatic_routing"], false);
    enable(&d, &chat, 8).await;
    let _ = bot
        .call(
            "messages.send",
            json!({
                "conversation_id":chat,"text":"Could someone review this?",
                "request_id":uuid::Uuid::new_v4().to_string()
            }),
        )
        .await;
    let jobs =
        d.k.db()
            .read(|db| {
                Ok(db.query_row("SELECT count(*) FROM jobs WHERE kind='agents.route_channel'", [], |r| {
                    r.get::<_, i64>(0)
                })?)
            })
            .unwrap();
    assert_eq!(jobs, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn disabling_and_reenabling_while_waiting_requires_a_new_request() {
    let d = Desk::new(Scripted::echo()).await;
    let (chat, [_, design, _]) = team(&d).await;
    enable(&d, &chat, 8).await;
    d.brain.then([
        Step::Pause(Duration::from_secs(2)),
        data(json!({"picks":[{"agent_id":design,"reason":"Design review"}]})),
    ]);
    let sent = d.say(&chat, "Review the sign.").await;
    d.turns(1).await;
    let mut change = setting(&d, &chat).await;
    change["automatic_routing"] = json!(false);
    d.ok("conversations.set_channel", change).await;
    enable(&d, &chat, 8).await;
    settled(&d, &text(&sent, "message_id")).await;
    assert!(runs(&d, &chat).await.is_empty());
    assert_eq!(d.brain.seen().len(), 1);
}

mod lifecycle {
    use super::*;
    use chausar_kernel::{Clock, Result};
    use chausar_providers::{
        ProviderHub,
        runtime::{Capabilities, Ended, ModelInfo, Runtime, TurnEvent, TurnRequest},
        testkit::PROVIDER,
    };
    use std::sync::Arc;
    use tokio::sync::{Notify, mpsc};

    const STALE: &str =
        "Routing stopped because the request or team changed. Send a new message with an @mention.";
    const INTERRUPTED: &str = "The lead could not choose recipients. Send a new message with an @mention.";

    struct HeldSample {
        brain: Arc<Scripted>,
        release: Arc<Notify>,
    }

    #[async_trait::async_trait]
    impl Runtime for HeldSample {
        fn capabilities(&self) -> Capabilities {
            self.brain.capabilities()
        }

        fn supports_one_request(&self) -> bool {
            true
        }

        async fn models(&self) -> Result<Vec<ModelInfo>> {
            self.brain.models().await
        }

        async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
            self.brain.turn(req, events).await
        }

        async fn turn_once(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
            let response = self.brain.turn_once(req, events).await?;
            self.release.notified().await;
            Ok(response)
        }
    }

    async fn held_desk() -> (Desk, Arc<Notify>) {
        let (home, clock, brain, world) = (
            testkit::temp_home(),
            Clock::manual(testkit::START),
            Scripted::echo(),
            Arc::new(World::default()),
        );
        let mut all = modules(&brain, &world);
        all.push(Box::new(chausar_server::ServerModule::default()));
        let k = testkit::open(home.clone(), clock.clone(), all);
        let release = Arc::new(Notify::new());
        k.ext::<ProviderHub>().unwrap().add(
            PROVIDER,
            "Held sample",
            Arc::new(HeldSample { brain: brain.clone(), release: release.clone() }),
        );
        k.start().await.unwrap();
        (Desk { k, home, clock, brain, world }, release)
    }

    fn request(chat: &str) -> Value {
        json!({
            "conversation_id":chat,"text":"Review the sign.","request_id":uuid::Uuid::new_v4().to_string()
        })
    }

    async fn assert_stopped(d: &Desk, chat: &str, message: &str, expected: &str) {
        settled(d, message).await;
        let messages = d.ok("messages.list", json!({"conversation_id":chat})).await;
        assert_eq!(messages.as_array().unwrap().len(), 2);
        let notice = &messages[0];
        assert_eq!(notice["sender"]["kind"], "chausar");
        assert_eq!(notice["reply_to"], message);
        assert_eq!(notice["parts"].as_array().unwrap().len(), 1);
        assert_eq!(notice["parts"][0]["text"], expected);
        assert!(runs(d, chat).await.is_empty());
        let tasks: i64 =
            d.k.db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT count(*) FROM tasks WHERE origin='channel-routing' AND about->>'$.id'=?",
                        [chat],
                        |r| r.get(0),
                    )?)
                })
                .unwrap();
        assert_eq!(tasks, 0);
        assert_eq!(d.brain.seen().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn archiving_and_restoring_invalidates_a_held_choice_in_a_channel_or_discussion() {
        for (discussion, archive_parent) in [(false, false), (true, false), (true, true)] {
            let (d, release) = held_desk().await;
            let (channel, [_, design, _]) = team(&d).await;
            enable(&d, &channel, 2).await;
            let chat = if discussion {
                id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":"Workshop"})).await)
            } else {
                channel.clone()
            };
            let archived = if archive_parent { &channel } else { &chat };
            d.brain.then([data(json!({"picks":[{"agent_id":design,"reason":"Design review"}]}))]);
            let input = request(&chat);
            let sent = d.ok("messages.send", input.clone()).await;
            d.turns(1).await;
            assert_eq!(d.ok("conversations.archive", json!({"id":archived})).await["state"], "archived");
            assert_eq!(d.ok("conversations.restore", json!({"id":archived})).await["state"], "open");
            assert_eq!(d.ok("conversations.get", json!({"id":chat})).await["state"], "open");
            release.notify_one();
            assert_stopped(&d, &chat, &text(&sent, "message_id"), STALE).await;
            assert_eq!(d.ok("messages.send", input).await, sent);

            d.brain
                .then([data(json!({"picks":[{"agent_id":design,"reason":"Design review"}]}))])
                .then([answer("Make the title larger.")]);
            let fresh = d.ok("messages.send", request(&chat)).await;
            assert_ne!(fresh["message_id"], sent["message_id"]);
            d.turns(2).await;
            release.notify_one();
            settled(&d, &text(&fresh, "message_id")).await;
            let assignments = runs(&d, &chat).await;
            assert_eq!(assignments.len(), 1);
            assert_eq!(d.until(&id(&assignments[0]), "done").await["agent_id"], design);
            assert_eq!(d.brain.seen().len(), 3);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn revoking_the_member_or_their_agent_access_discards_a_held_choice() {
        for revoke_device in [false, true] {
            let (d, release) = held_desk().await;
            let ws = testkit::first_workspace(&d.k);
            d.k.db()
                .write(|tx| {
                    tx.execute("UPDATE workspaces SET kind='business' WHERE id=?", [&ws])?;
                    tx.execute(
                        "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                         VALUES('Mina','Mina','member','fixture-mina',0,?)",
                        [json!([ws]).to_string()],
                    )?;
                    Ok(())
                })
                .unwrap();
            let member = d.k.ctx(Actor::Person { device_id: "Mina".into(), role: Role::Member }, Some(&ws));
            let (chat, [lead, design, research]) = team(&d).await;
            enable(&d, &chat, 2).await;
            d.brain.then([data(json!({"picks":[{"agent_id":design,"reason":"Design review"}]}))]);
            let input = request(&chat);
            let sent = member.call("messages.send", input.clone()).await.unwrap();
            d.turns(1).await;
            if revoke_device {
                d.ok("devices.revoke", json!({"id":"Mina"})).await;
            } else {
                d.ok(
                    "devices.set_agents",
                    json!({"id":"Mina","workspace_id":ws,"agents":{(lead):"chat",(design):"view",(research):"chat"}}),
                )
                .await;
            }
            release.notify_one();
            assert_stopped(&d, &chat, &text(&sent, "message_id"), STALE).await;
            assert!(member.call("messages.send", input).await.is_err());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_crash_after_receipt_confirmation_leaves_no_assignment_and_never_resamples() {
        for saved_step in [false, true] {
            let d = Desk::new(Scripted::echo()).await;
            let (chat, [_, design, _]) = team(&d).await;
            enable(&d, &chat, 2).await;
            // Stop commits past the chosen crash point on this writer only. Recovery opens a new
            // connection to the real durable receipt and, in the second case, the saved step.
            d.k.db()
                .write(|tx| {
                    tx.execute_batch(
                        "CREATE TEMP TRIGGER interrupt_routing BEFORE UPDATE OF state ON main.channel_route_requests
                         BEGIN SELECT RAISE(ABORT,'fixture interruption'); END;
                         CREATE TEMP TRIGGER interrupt_routing_job BEFORE UPDATE OF state ON main.jobs
                         WHEN OLD.kind='agents.route_channel' AND NEW.state IN ('done','failed')
                         BEGIN SELECT RAISE(ABORT,'fixture interruption'); END;",
                    )?;
                    if !saved_step {
                        tx.execute_batch(
                            "CREATE TEMP TRIGGER interrupt_selection_step BEFORE INSERT ON main.job_steps
                             WHEN NEW.name='selection'
                             BEGIN SELECT RAISE(ABORT,'fixture interruption'); END;",
                        )?;
                    }
                    Ok(())
                })
                .unwrap();
            d.brain.then([data(json!({"picks":[{"agent_id":design,"reason":"Design review"}]}))]);
            let input = request(&chat);
            let sent = d.ok("messages.send", input.clone()).await;
            let message = text(&sent, "message_id");
            let receipt_key = format!("route:{message}");
            let job_key = format!("agents.route_channel:{message}");
            testkit::eventually("route receipt is confirmed at the crash point", || {
                d.k.db()
                    .read(|db| {
                        Ok(db
                            .prepare_cached(
                                "SELECT 1 FROM receipts r JOIN jobs j ON j.dedupe=?2
                                 WHERE r.key=?1 AND r.state='confirmed' AND r.response='null' AND j.state='running'
                                   AND ?3=EXISTS(SELECT 1 FROM job_steps s
                                                 WHERE s.job_id=j.id AND s.name='selection' AND s.output='null')",
                            )?
                            .exists(rusqlite::params![receipt_key, job_key, saved_step])?)
                    })
                    .unwrap()
            })
            .await;
            assert!(runs(&d, &chat).await.is_empty());
            let d = d.crash().await;
            assert_stopped(&d, &chat, &message, INTERRUPTED).await;
            assert_eq!(d.ok("messages.send", input).await, sent);
            let receipt: (String, i64, i64) =
                d.k.db()
                    .read(|db| {
                        Ok(db.query_row(
                            "SELECT r.state,r.attempts,j.attempts FROM receipts r JOIN jobs j ON j.dedupe=?2
                         WHERE r.key=?1",
                            [&receipt_key, &job_key],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )?)
                    })
                    .unwrap();
            assert_eq!(receipt, ("confirmed".into(), 1, 2));
        }
    }
}
