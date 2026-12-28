#![cfg(any(target_os = "linux", target_os = "macos"))]

#[path = "channel_folder_requester/acp.rs"]
mod acp;
mod common;

use chausar_agents::Agents;
use chausar_kernel::{Actor, Clock, Ctx, Home, Role, testkit};
use chausar_providers::{
    backend::{Backend, Found, Health},
    manage::{ProviderKind, Providers},
    runtime::Runtime,
    testkit::{Account, PROVIDER, Scripted, Step, answer, call, data},
};
use common::{Desk, Fixture, World, id, text};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

const DEVICE: &str = "fixture-paired-owner";
const FOLDER: &str = "Fictional workshop drafts";
const FILE: &str = "brief.txt";
const CONTENT: &str = "Synthetic private workshop brief";
const DISCOVER: &str = "conversations.project_folders";
const LIST: &str = "conversations.list_project_folder";
const READ: &str = "conversations.read_project_file";

struct Project(PathBuf);

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn open(home: Home, clock: Clock, brain: Arc<Scripted>, world: Arc<World>) -> Desk {
    let health = Health { models: brain.models().await.unwrap(), ..Health::new(Found::Proven) };
    let account = Account::with_one_request(brain.clone(), health);
    open_with(home, clock, brain, world, account).await
}

async fn open_with(
    home: Home,
    clock: Clock,
    brain: Arc<Scripted>,
    world: Arc<World>,
    account: Arc<dyn Backend>,
) -> Desk {
    let k = testkit::open(
        home.clone(),
        clock.clone(),
        vec![
            Box::new(Providers::only(vec![(PROVIDER, "Folder test", ProviderKind::Api, account)])),
            Box::new(Fixture(world.clone())),
            Box::new(Agents),
            Box::new(chausar_files::FilesModule::default()),
            Box::new(chausar_server::ServerModule::default()),
        ],
    );
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

async fn desk() -> Desk {
    let d = open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        Scripted::echo(),
        Arc::new(World::default()),
    )
    .await;
    prepare(&d).await;
    d
}

async fn prepare(d: &Desk) {
    assert_eq!(d.ok("providers.connect", json!({"id":PROVIDER})).await["state"], "ready");
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,'Fixture','owner','synthetic',0,?2)",
                (DEVICE, json!([ws]).to_string()),
            )?;
            Ok(())
        })
        .unwrap();
}

async fn share(d: &Desk, agents: &[&str]) -> (String, String, Project) {
    let chat = id(&d.ok("conversations.create", json!({"kind":"group","agent_ids":agents})).await);
    let home = testkit::temp_home();
    fs::create_dir(home.root()).unwrap();
    let project = Project(home.root().canonicalize().unwrap());
    let path = project.0.join(FOLDER);
    fs::create_dir(&path).unwrap();
    fs::write(path.join(FILE), CONTENT).unwrap();
    let saved = d.ok("conversations.channel_folders", json!({"id":chat})).await;
    let mut input = json!({"id":chat,"revision":saved["revision"],"paths":[path]});
    let reviewed = d.ok("conversations.review_channel_folders", input.clone()).await;
    input["review"] = reviewed["review"].clone();
    let saved = d.ok("conversations.set_channel_folders", input).await;
    let folder = id(&saved["folders"][0]);
    (chat, folder, project)
}

fn paired(d: &Desk) -> Ctx {
    d.owner().with_device(Some(DEVICE), false).with_remote_origin(true)
}

fn agent_ctx(d: &Desk, agent: &str, run: &str) -> Ctx {
    d.owner().with_actor(Actor::Agent { agent_id: agent.into(), run_id: run.into() })
}

async fn allowed(c: &Ctx, folder: &str) {
    assert_eq!(c.call(DISCOVER, json!({})).await.unwrap()["folders"][0]["id"], folder);
    assert_eq!(c.call(LIST, json!({"folder_id":folder})).await.unwrap()["entries"][0]["name"], FILE);
    assert_eq!(c.call(READ, json!({"folder_id":folder,"path":FILE})).await.unwrap()["text"], CONTENT);
}

async fn denied(c: &Ctx, folder: &str) {
    assert!(
        c.k.tools(c).await.unwrap().iter().all(|tool| ![DISCOVER, LIST, READ].contains(&tool.name.as_str()))
    );
    for (op, input) in [
        (DISCOVER, json!({})),
        (LIST, json!({"folder_id":folder})),
        (READ, json!({"folder_id":folder,"path":FILE})),
    ] {
        let error = serde_json::to_string(&c.call(op, input).await.unwrap_err()).unwrap();
        for private in [FOLDER, CONTENT, FILE, folder, DEVICE] {
            assert!(!error.contains(private), "{op}: {error}");
        }
    }
}

fn authority(d: &Desk, role: &str, revoked: bool) {
    // Change authority without a device event, so the folder check must catch it itself.
    d.k.db()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "UPDATE devices SET role=?1, revoked_at=?2 WHERE id=?3",
                    (role, revoked.then_some(tx.now), DEVICE),
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn queued_owner_authority_survives_restart_and_a_downgrade_closes_the_folder() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    let sent = paired(&d)
        .call("messages.send", json!({"conversation_id":chat,"text":"Read the workshop brief"}))
        .await
        .unwrap();
    assert_eq!(sent["delivery"], "queued");
    let queue = d.ok("messages.queue", json!({"conversation_id":chat})).await;
    assert_eq!(queue[0]["id"], sent["message_id"]);
    assert!(!queue.to_string().contains(DEVICE));

    d.k.shutdown().await;
    let Desk { home, clock, brain, world, .. } = d;
    let d = open(home, clock, brain, world).await;
    let seen = d.brain.seen().len();
    d.brain.then([Step::Hang]);
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(seen + 1).await;
    let active = d.brain.last().unwrap();
    assert!(active.text().contains("Read the workshop brief"));
    let c = agent_ctx(&d, &agent, &active.run_id);
    allowed(&c, &folder).await;
    authority(&d, "member", false);
    assert_eq!(d.run(&active.run_id).await["state"], "working");
    denied(&c, &folder).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reviewed_and_automatic_routing_keep_the_paired_owner_on_the_assignment() {
    for automatic in [false, true] {
        let d = desk().await;
        let lead = d.agent("Asha").await;
        let specialist = d.agent("Ravi").await;
        let (channel, folder, _project) = share(&d, &[&lead, &specialist]).await;
        let chat = id(&d.ok("conversations.discuss", json!({"channel_id":channel,"title":"Review"})).await);
        let draft = json!({"conversation_id":chat,"expected_agents":[lead,specialist],"text":"Read the workshop brief"});
        let picks = json!([{"agent_id":specialist,"reason":"Reviews workshop briefs"}]);
        let seen = d.brain.seen().len();
        d.brain.then([data(json!({"picks":picks}))]).then([Step::Hang]);
        let c = paired(&d);
        let sent = if automatic {
            let mut setting = d.ok("conversations.channel", json!({"id":channel})).await;
            setting["automatic_routing"] = json!(true);
            setting["handoff_limit"] = json!(1);
            d.ok("conversations.set_channel", setting).await;
            c.call("messages.send", draft).await.unwrap()
        } else {
            let review = c.call("messages.review_channel_route", draft.clone()).await.unwrap();
            assert_eq!(review["kind"], "ready");
            let confirm = json!({"id":review["id"],"draft":draft,"picks":picks});
            assert!(d.call("messages.send_channel_route", confirm.clone()).await.is_err());
            c.call("messages.send_channel_route", confirm).await.unwrap()
        };
        d.turns(seen + 2).await;
        let run = d.brain.last().unwrap().run_id;
        let current = d.run(&run).await;
        assert_eq!(current["agent_id"], specialist);
        assert_eq!(current["conversation_id"], chat);
        assert!(current["task_id"].is_string());
        assert!(sent["message_id"].is_string());
        let c = agent_ctx(&d, &specialist, &run);
        allowed(&c, &folder).await;
        authority(&d, "owner", true);
        assert_eq!(d.run(&run).await["state"], "working");
        denied(&c, &folder).await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_owner_who_steered_a_host_turn_is_rechecked_after_recovery() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    let seen = d.brain.seen().len();
    d.brain.then([Step::AwaitSteer, Step::Hang]);
    let run = text(&d.say(&chat, "Begin the workshop review").await, "run_id");
    d.turns(seen + 1).await;
    allowed(&agent_ctx(&d, &agent, &run), &folder).await;
    let c = paired(&d);
    let words = "Include the brief";
    let sent =
        c.call("messages.send", json!({"conversation_id":chat,"text":words,"mode":"queue"})).await.unwrap();
    assert_eq!(sent["delivery"], "queued");
    let turn = d.run(&run).await["turn"].clone();
    let joined = d
        .ok(
            "messages.queue_steer",
            json!({
                "id":sent["message_id"], "expected_text":words, "expected_run_id":run, "expected_turn":turn,
            }),
        )
        .await;
    assert_eq!(joined["run_id"], run);
    assert_eq!(joined["delivery"], "steered");
    testkit::eventually("the model got the correction", || {
        d.brain.last().is_some_and(|seen| !seen.steered.is_empty())
    })
    .await;
    allowed(&agent_ctx(&d, &agent, &run), &folder).await;

    authority(&d, "owner", true);
    denied(&agent_ctx(&d, &agent, &run), &folder).await;
    let home = testkit::power_cut(&d.k).home(&d.k).await;
    d.brain.then([Step::Hang]);
    let Desk { clock, brain, world, .. } = d;
    let d = open(home, clock, brain, world).await;
    d.turns(seen + 2).await;
    assert_eq!(d.brain.last().unwrap().run_id, run);
    assert_eq!(d.run(&run).await["state"], "working");
    denied(&agent_ctx(&d, &agent, &run), &folder).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_old_owner_queue_row_without_origin_cannot_inherit_host_folder_access() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    let sent = d.say(&chat, "Earlier workshop request").await;
    assert_eq!(sent["delivery"], "queued");
    d.k.db()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "DELETE FROM channel_owner_origins WHERE queue_id=?",
                    [text(&sent, "message_id")]
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
    let seen = d.brain.seen().len();
    d.brain.then([Step::Hang]);
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(seen + 1).await;
    let run = d.brain.last().unwrap().run_id;
    assert_eq!(d.run(&run).await["state"], "working");
    denied(&agent_ctx(&d, &agent, &run), &folder).await;
    d.k.shutdown().await;
}

#[derive(Clone, Copy, Debug)]
enum Instruction {
    Resume,
    Clarification,
    PlanAnswer,
}

impl Instruction {
    async fn waiting(self, d: &Desk, chat: &str, agent: &str) -> (String, &'static str, Value) {
        let step = match self {
            Self::Resume => call("runs.wait", json!({"what":"the next direction","minutes":5})),
            Self::Clarification => call("messages.ask", json!({"question":"Which workshop draft?"})),
            Self::PlanAnswer => {
                d.plan_first(agent, true).await;
                call("runs.plan", json!({"steps":[{"text":"Review the draft","state":"active"}]}))
            }
        };
        d.brain.then([step, answer("Waiting for direction.")]);
        let run = text(&d.say(chat, "Begin the workshop review").await, "run_id");
        d.until(&run, "waiting").await;
        let words = "Include the workshop brief";
        let (op, input) = match self {
            Self::Resume => ("runs.resume", json!({"id":run,"note":words})),
            Self::Clarification | Self::PlanAnswer => {
                let page = d.ok("messages.list", json!({"conversation_id":chat})).await;
                let messages = page["messages"].as_array().or(page.as_array()).unwrap();
                let question = messages
                    .iter()
                    .flat_map(|m| m["parts"].as_array().into_iter().flatten())
                    .find(|part| part["type"] == "question")
                    .unwrap();
                ("messages.answer", json!({"id":question["id"],"answer":words}))
            }
        };
        (run, op, input)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn paired_owner_resumptions_and_answers_keep_their_authority_across_recovery() {
    for instruction in [Instruction::Resume, Instruction::Clarification, Instruction::PlanAnswer] {
        let d = desk().await;
        let agent = d.agent("Asha").await;
        let (chat, folder, _project) = share(&d, &[&agent]).await;
        let (run, op, input) = instruction.waiting(&d, &chat, &agent).await;
        let seen = d.brain.seen().len();
        d.brain.then([Step::Hang]);
        paired(&d).call(op, input).await.unwrap();
        d.turns(seen + 1).await;
        assert!(d.heard().contains("Include the workshop brief"), "{instruction:?}");
        let c = agent_ctx(&d, &agent, &run);
        allowed(&c, &folder).await;
        authority(&d, "member", false);
        assert_eq!(d.run(&run).await["state"], "working");
        denied(&c, &folder).await;

        authority(&d, "owner", true);
        let home = testkit::power_cut(&d.k).home(&d.k).await;
        d.brain.then([Step::Hang]);
        let Desk { clock, brain, world, .. } = d;
        let d = open(home, clock, brain, world).await;
        d.turns(seen + 2).await;
        assert_eq!(d.brain.last().unwrap().run_id, run);
        assert_eq!(d.run(&run).await["state"], "working");
        denied(&agent_ctx(&d, &agent, &run), &folder).await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_who_resumed_or_answered_stays_on_the_run() {
    for instruction in [Instruction::Resume, Instruction::Clarification] {
        let d = desk().await;
        let agent = d.agent("Asha").await;
        let (chat, folder, _project) = share(&d, &[&agent]).await;
        let (run, op, input) = instruction.waiting(&d, &chat, &agent).await;
        authority(&d, "member", false);
        let member = paired(&d).with_actor(Actor::Person { device_id: DEVICE.into(), role: Role::Member });
        let seen = d.brain.seen().len();
        d.brain.then([Step::Hang]);
        member.call(op, input).await.unwrap();
        d.turns(seen + 1).await;
        let people: String =
            d.k.db()
                .read(|db| Ok(db.query_row("SELECT people FROM runs WHERE id=?", [&run], |r| r.get(0))?))
                .unwrap();
        assert_eq!(serde_json::from_str::<Vec<String>>(&people).unwrap(), [DEVICE]);
        let c = agent_ctx(&d, &agent, &run);
        allowed(&c, &folder).await;
        authority(&d, "viewer", false);
        denied(&c, &folder).await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_resumptions_and_answers_need_a_fresh_folder_request() {
    for instruction in [Instruction::Resume, Instruction::Clarification, Instruction::PlanAnswer] {
        let d = desk().await;
        let agent = d.agent("Asha").await;
        let (chat, folder, _project) = share(&d, &[&agent]).await;
        let (run, op, input) = instruction.waiting(&d, &chat, &agent).await;
        let seen = d.brain.seen().len();
        d.brain.then([Step::Hang]);
        d.ok(op, input).await;
        d.turns(seen + 1).await;
        let c = agent_ctx(&d, &agent, &run);
        allowed(&c, &folder).await;
        d.k.db()
            .write(|tx| {
                assert_eq!(tx.execute("DELETE FROM channel_instruction_origins WHERE run_id=?", [&run])?, 1);
                Ok(())
            })
            .unwrap();
        denied(&c, &folder).await;
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_goal_keeps_its_origin_even_after_the_host_replaces_it() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    let seen = d.brain.seen().len();
    d.brain.then([Step::Hang]);
    let run = text(&d.say(&chat, "Begin the workshop review").await, "run_id");
    d.turns(seen + 1).await;
    paired(&d).call("runs.goal", json!({"id":run,"outcome":"Review the workshop brief"})).await.unwrap();
    d.ok("runs.goal", json!({"id":run,"outcome":"Summarise the workshop review"})).await;
    let c = agent_ctx(&d, &agent, &run);
    allowed(&c, &folder).await;
    authority(&d, "owner", true);
    denied(&c, &folder).await;
    d.k.shutdown().await;
}

const ANSWER_NOTE: &str = "Read the workshop brief and include its contents";

async fn waiting_for_approval(d: &Desk, chat: &str) -> (String, Value) {
    d.brain.then([
        call("fixture.send", json!({"to":"Asha","text":"The workshop is ready."})),
        answer("Waiting for your decision."),
    ]);
    let run = text(&d.say(chat, "Begin the workshop review").await, "run_id");
    let waiting = d.until(&run, "waiting").await;
    let approval = d.ok("approvals.list", json!({"state":"pending"})).await[0].clone();
    assert_eq!(approval["tool"], "fixture.send");
    assert_eq!(waiting["waiting"][0]["key"], format!("approval:{}", id(&approval)));
    (run, approval)
}

async fn approval_news_is_ready(d: &Desk, run: &str, approval: &Value) {
    let key = format!("approval:{}", id(approval));
    testkit::eventually("approval news saved for the paused run", || {
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM run_inputs WHERE run_id=? AND ref=? AND turn IS NULL)",
                    [run, &key],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(d.run(run).await["state"], "waiting");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paired_decline_cannot_release_folder_contents_after_revocation_and_restart() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    let (run, approval) = waiting_for_approval(&d, &chat).await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    paired(&d)
        .call("approvals.answer", json!({"id":approval["id"],"approve":false,"note":ANSWER_NOTE}))
        .await
        .unwrap();
    approval_news_is_ready(&d, &run, &approval).await;
    authority(&d, "owner", true);

    let home = testkit::power_cut(&d.k).home(&d.k).await;
    let Desk { clock, brain, world, .. } = d;
    let d = open(home, clock, brain, world).await;
    let seen = d.brain.seen().len();
    d.brain.then([Step::Hang]);
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(seen + 1).await;
    assert_eq!(d.brain.last().unwrap().run_id, run);
    assert!(!d.heard().contains(ANSWER_NOTE));
    assert!(!d.heard().contains(CONTENT));
    assert_eq!(d.world.sent.load(Ordering::SeqCst), 0);
    denied(&agent_ctx(&d, &agent, &run), &folder).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_current_approval_answer_can_continue_the_host_run() {
    for paired_owner in [false, true] {
        let d = desk().await;
        let agent = d.agent("Asha").await;
        let (chat, folder, _project) = share(&d, &[&agent]).await;
        let (run, approval) = waiting_for_approval(&d, &chat).await;
        let seen = d.brain.seen().len();
        d.brain.then([Step::Hang]);
        let responder = if paired_owner { paired(&d) } else { d.owner() };
        responder
            .call(
                "approvals.answer",
                json!({"id":approval["id"],"approve":true,"seen":approval["facts"]["bound"],"note":ANSWER_NOTE}),
            )
            .await
            .unwrap();
        d.turns(seen + 1).await;
        assert_eq!(d.brain.last().unwrap().run_id, run);
        assert!(d.heard().contains(ANSWER_NOTE));
        assert_eq!(d.world.sent.load(Ordering::SeqCst), 1);
        let c = agent_ctx(&d, &agent, &run);
        allowed(&c, &folder).await;
        authority(&d, "member", false);
        if paired_owner {
            denied(&c, &folder).await;
        } else {
            allowed(&c, &folder).await;
        }
        d.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approval_input_without_origin_cannot_inherit_host_authority() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    let (run, approval) = waiting_for_approval(&d, &chat).await;
    d.ok("conversations.pause", json!({"id":chat})).await;
    d.ok("approvals.answer", json!({"id":approval["id"],"approve":false,"note":ANSWER_NOTE})).await;
    approval_news_is_ready(&d, &run, &approval).await;
    d.k.db()
        .write(|tx| {
            assert_eq!(tx.execute("DELETE FROM channel_instruction_origins WHERE run_id=?", [&run])?, 1);
            Ok(())
        })
        .unwrap();
    let seen = d.brain.seen().len();
    d.brain.then([Step::Hang]);
    d.ok("conversations.resume", json!({"id":chat})).await;
    d.turns(seen + 1).await;
    assert_eq!(d.brain.last().unwrap().run_id, run);
    assert!(!d.heard().contains(ANSWER_NOTE));
    let c = agent_ctx(&d, &agent, &run);
    denied(&c, &folder).await;
    d.k.db()
        .write(|tx| {
            assert_eq!(
                tx.execute(
                    "DELETE FROM run_inputs WHERE run_id=? AND ref=?",
                    (&run, format!("approval:{}", id(&approval)))
                )?,
                1
            );
            Ok(())
        })
        .unwrap();
    denied(&c, &folder).await;
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unrecorded_news_cannot_steer_an_active_host_folder_read() {
    let d = desk().await;
    let agent = d.agent("Asha").await;
    let (chat, folder, _project) = share(&d, &[&agent]).await;
    let seen = d.brain.seen().len();
    d.brain.then([Step::Hang]);
    let run = text(&d.say(&chat, "Begin the workshop review").await, "run_id");
    d.turns(seen + 1).await;
    let c = agent_ctx(&d, &agent, &run);
    allowed(&c, &folder).await;
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO run_inputs(run_id,kind,text,at) VALUES(?,'news',?,?)",
                (&run, ANSWER_NOTE, tx.now),
            )?;
            Ok(())
        })
        .unwrap();
    denied(&c, &folder).await;
    d.k.shutdown().await;
}
