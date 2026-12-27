//! Owner chat turns with real Home claims, policy and approval jobs. The
//! scripted runtime never contacts a service or uses a real profile.
use chausar_agents::Agents;
use chausar_business::Business;
use chausar_kernel::hold::{self, Why};
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Clock, Code, Ctx, MINUTE, Role};
use chausar_providers::testkit::{Scripted, Step, answer, call};
use serde_json::{Value, json};
use std::sync::Arc;

const LIST: &str = "briefings.private_follow_ups";
const CHANGE: &str = "briefings.change_follow_up";

async fn ok(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}
async fn choose(c: &Ctx, agent: &str, expected: i64) {
    ok(c, "briefings.primary_save", json!({"expected":expected,"daily":3,"agent_id":agent})).await;
}
async fn due(c: &Ctx, title: &str) -> Value {
    ok(c, "objects.create", json!({"type":"commitment","fields":{"title":title,"due_on":"2026-01-05"}})).await
}
async fn home(c: &Ctx, expected: i64) -> Value {
    ok(c, "briefings.updates", json!({"expected":expected})).await
}
async fn list(c: &Ctx) -> Value {
    ok(c, LIST, json!({})).await["items"].clone()
}
struct Desk {
    c: Ctx,
    first: String,
    primary: String,
    brain: Arc<Scripted>,
    clock: Clock,
}
impl Desk {
    async fn new(level: &str) -> Self {
        let clock = Clock::manual(testkit::START);
        let brain = Scripted::replying(|seen| {
            let text = seen.text();
            if let Some((_, page)) = text.split_once("<outside source=\"briefings.private_follow_ups\">\n")
                && let Some((body, _)) = page.split_once("\n</outside>")
                && let Ok(page) = serde_json::from_str::<Value>(body)
            {
                return vec![
                    call(CHANGE, json!({"id":page["items"][0]["id"],"action":"complete"})),
                    answer("Waiting for confirmation."),
                ];
            }
            vec![call(LIST, json!({})), Step::Hang]
        });
        let k = testkit::open(
            testkit::temp_home(),
            clock.clone(),
            vec![
                Box::new(chausar_providers::testkit::module(brain.clone())),
                Box::new(Agents),
                Box::new(Business),
            ],
        );
        k.start().await.unwrap();
        let c = testkit::owner(&k);
        let first = ok(&c, "agents.lead", json!({})).await["id"].as_str().unwrap().to_owned();
        ok(&c, "agents.update", json!({"id":first,"autonomy":level})).await;
        let primary = ok(&c, "agents.create", json!({"name":"Mira","autonomy":level})).await["id"]
            .as_str()
            .unwrap()
            .to_owned();
        choose(&c, &first, 0).await;
        due(&c, "Ceramic sample").await;
        assert_eq!(home(&c, 1).await.as_array().unwrap().len(), 1);
        choose(&c, &primary, 1).await;
        due(&c, "Second sample").await;
        assert_eq!(home(&c, 2).await.as_array().unwrap().len(), 2);
        Self { c, first, primary, brain, clock }
    }
    async fn chat(&self, agents: &[&str]) -> Ctx {
        let chat = ok(&self.c, "conversations.create", json!({"agent_ids":agents})).await;
        let sent =
            ok(&self.c, "messages.send", json!({"conversation_id":chat["id"],"text":"My follow-ups"})).await;
        let run = sent["run_id"].as_str().unwrap();
        eventually("scripted chat lists follow-ups", || {
            self.brain.seen().iter().any(|s| s.run_id == run && !s.results.is_empty())
        })
        .await;
        self.c.k.ctx(Actor::Agent { agent_id: agents[0].into(), run_id: run.into() }, self.c.workspace().ok())
    }
}

async fn ask(c: &Ctx, input: Value) -> Value {
    let e = c.call(CHANGE, input).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let id = e.data.unwrap()["approval_id"].clone();
    json!({"id":id,"approve":true,"seen":testkit::seen(&id)})
}

async fn approve(c: &Ctx, yes: Value) {
    let id = yes["id"].as_str().unwrap().to_owned();
    ok(c, "approvals.answer", yes).await;
    eventually("confirmed follow-up", || {
        let a = c.read(|db| chausar_kernel::approval::get(db, &id)).unwrap();
        assert_ne!(a.state, chausar_kernel::approval::ApprovalState::Failed, "{:?}", a.result);
        a.state == chausar_kernel::approval::ApprovalState::Done
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn private_list_and_only_the_reviewed_item_change_at_every_level() {
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let d = Desk::new(level).await;
        let c = &d.c;
        let first = d.chat(&[&d.first]).await;
        let one = list(&first).await;
        assert_eq!(one.as_array().unwrap().len(), 1);
        assert_eq!(one[0]["title"], "Ceramic sample");
        let primary = d.chat(&[&d.primary]).await;
        let all = list(&primary).await;
        assert_eq!(all.as_array().unwrap().len(), 2);
        let seen = d.brain.last().unwrap();
        assert!(seen.tools.iter().any(|n| n == CHANGE));
        let output = seen.results[0].as_ref().unwrap().as_str().unwrap();
        assert!(output.starts_with("<outside") && output.contains("Second sample"));
        let run = primary.actor.run_id().unwrap();
        let history = ok(&first, "runs.calls", json!({"id":run})).await;
        assert!(!history.to_string().contains("Second sample"));
        let group = d.chat(&[&d.primary, &d.first]).await;
        assert!(!d.brain.last().unwrap().tools.iter().any(|s| s == LIST || s == CHANGE));
        let other = d.chat(&[&d.primary]).await;
        let wrong =
            c.k.ctx(Actor::Agent { agent_id: d.first.clone(), run_id: run.into() }, c.workspace().ok());
        let member =
            c.k.ctx(Actor::Person { device_id: "dev_x".into(), role: Role::Member }, c.workspace().ok());
        let workflow = c.k.ctx(
            Actor::Workflow { workflow_id: "wf_example".into(), run_id: run.into(), step: None, reach: None },
            c.workspace().ok(),
        );
        let fake = testkit::agent(&c.k, &d.primary);
        let input = json!({"id":all[1]["id"],"action":"complete"});
        for who in [&group, &wrong, &member, &workflow, &fake, c] {
            assert!(who.call(LIST, json!({})).await.is_err());
            assert_ne!(who.call(CHANGE, input.clone()).await.unwrap_err().code, Code::ApprovalRequired);
        }
        for who in [&first, &other] {
            assert_eq!(who.call(CHANGE, input.clone()).await.unwrap_err().code, Code::Conflict);
        }
        assert!(primary.call(LIST, json!({"agent_id":d.first})).await.is_err());
        let shown = home(c, 2).await;
        for id in [shown[1]["id"].clone(), shown[1]["source_id"].clone(), json!(""), json!("unknown")] {
            assert_eq!(
                primary.call(CHANGE, json!({"id":id,"action":"dismiss"})).await.unwrap_err().code,
                Code::Conflict
            );
        }
        assert_eq!(ok(c, "approvals.list", json!({})).await, json!([]));
        let yes = ask(&primary, input.clone()).await;
        let request = json!({"id":yes["id"]});
        assert!(ok(c, "approvals.get", request.clone()).await.to_string().contains("Second sample"));
        assert!(!ok(&first, "approvals.get", request).await.to_string().contains("Second sample"));
        assert_eq!(home(c, 2).await, shown);
        approve(c, yes).await;
        assert_eq!(primary.call(CHANGE, input).await.unwrap_err().code, Code::Conflict);
        assert_eq!(home(c, 2).await, json!([shown[0]]));
        assert_eq!(ok(c, "objects.get", json!({"id":shown[1]["source_id"]})).await["state"], "open");
        approve(c, ask(&first, json!({"id":one[0]["id"],"action":"dismiss"})).await).await;
        assert_eq!(home(c, 2).await, json!([]));
        let outcomes = c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT group_concat(resolution,',' ORDER BY id) FROM briefing_updates",
                    [],
                    |r| r.get::<_, String>(0),
                )?)
            })
            .unwrap();
        assert_eq!(outcomes, "dismissed,completed");
        c.k.shutdown().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn snooze_uses_workspace_wall_time_and_never_frees_a_home_slot() {
    let d = Desk::new("prepare").await;
    let c = &d.c;
    let agent = d.chat(&[&d.primary]).await;
    let items = list(&agent).await;
    let snooze = |at: &str| json!({"id":items[0]["id"],"action":"snooze","until":at});
    for at in ["2026-01-05 10:00", "2026-01-05 09:59", "2026-01-05T11:00Z", "2026-02-30 13:00", "11:00"] {
        assert_eq!(agent.call(CHANGE, snooze(at)).await.unwrap_err().code, Code::InvalidInput);
    }
    due(c, "Third").await;
    due(c, "Unseen").await;
    assert_eq!(list(&agent).await, items);
    let shown = home(c, 2).await;
    approve(c, ask(&agent, snooze("2026-01-05 10:05")).await).await;
    assert_eq!(home(c, 2).await, json!([shown[1], shown[2]]));
    d.clock.advance(5 * MINUTE);
    assert_eq!(home(c, 2).await, shown);
    assert_eq!(agent.call(CHANGE, snooze("2026-01-05 11:00")).await.unwrap_err().code, Code::Conflict);
    let before = list(&agent).await;
    c.write(|tx| {
        tx.execute("UPDATE workspaces SET timezone='America/New_York'", [])?;
        Ok(())
    })
    .unwrap();
    let next = list(&agent).await;
    assert_ne!(next[0]["id"], before[0]["id"]);
    for at in ["2026-03-08 02:30", "2026-11-01 01:30"] {
        let input = json!({"id":next[0]["id"],"action":"snooze","until":at});
        assert_eq!(agent.call(CHANGE, input).await.unwrap_err().code, Code::InvalidInput);
    }
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_overnight_snooze_returns_the_original_home_reminder_once() {
    let d = Desk::new("prepare").await;
    let c = &d.c;
    let agent = d.chat(&[&d.primary]).await;
    let shown = home(c, 2).await;
    let items = list(&agent).await;
    let input = json!({"id":items[0]["id"],"action":"snooze","until":"2026-01-06 10:05"});
    approve(c, ask(&agent, input).await).await;
    assert_eq!(home(c, 2).await, json!([shown[1]]));
    d.clock.advance(chausar_kernel::DAY + 4 * MINUTE);
    assert_eq!(home(c, 2).await, json!([]));
    d.clock.advance(MINUTE);
    let returned = home(c, 2).await;
    assert_eq!(returned.as_array().unwrap().len(), 1);
    assert!(shown[0]["id"].is_string());
    assert_eq!(returned[0]["id"], shown[0]["id"]);
    assert_eq!(home(c, 2).await, returned);
    d.clock.advance(chausar_kernel::DAY);
    assert_eq!(home(c, 2).await, json!([]));
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn permissions_primary_and_live_evidence_are_rechecked_before_a_yes() {
    let d = Desk::new("autonomous").await;
    let c = &d.c;
    let agent = d.chat(&[&d.primary]).await;
    let old = home(c, 2).await;
    let input = json!({"id":list(&agent).await[0]["id"],"action":"dismiss"});
    let yes = ask(&agent, input.clone()).await;
    choose(c, &d.first, 2).await;
    assert!(c.call("approvals.answer", yes).await.is_err());
    assert_eq!(agent.call(CHANGE, input).await.unwrap_err().code, Code::Conflict);
    let mine = list(&agent).await;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    let yes = ask(&agent, json!({"id":mine[0]["id"],"action":"complete"})).await;
    ok(c, "objects.move", json!({"id":old[1]["source_id"],"event":"complete"})).await;
    assert!(c.call("approvals.answer", yes).await.is_err());
    assert_eq!(list(&agent).await, json!([]));
    let first = d.chat(&[&d.first]).await;
    let id = list(&first).await[0]["id"].clone();
    let yes = ask(&first, json!({"id":id,"action":"dismiss"})).await;
    ok(c,"permissions.save",json!({"policy":{"title":"Private samples","rule":"deny","scope":{"tools":["objects.get"],"agent_ids":[d.first]}}})).await;
    assert_eq!(list(&first).await, json!([]));
    assert!(c.call("approvals.answer", yes).await.is_err());
    c.write(|tx| hold::put(tx, c.workspace()?, Why::Leaving)).unwrap();
    assert!(agent.call(LIST, json!({})).await.is_err());
    assert!(first.call(CHANGE, json!({"id":id,"action":"dismiss"})).await.is_err());
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_read_and_change_resume_only_the_original_owner_chat() {
    let d = Desk::new("suggest").await;
    let c = &d.c;
    ok(
        c,
        "permissions.save",
        json!({"policy":{"title":"Review private reads","rule":"ask","scope":{"tools":[LIST]}}}),
    )
    .await;
    d.brain.then([call(LIST, json!({})), answer("Waiting for permission.")]);
    let agent = d.chat(&[&d.primary]).await;
    let run = agent.actor.run_id().unwrap();
    let waiting = || {
        c.read(|db| {
            Ok(db.query_row("SELECT state='waiting' FROM runs WHERE id=?", [run], |r| r.get::<_, bool>(0))?)
        })
        .unwrap()
    };
    eventually("waiting for read", waiting).await;
    let pending = ok(c, "approvals.list", json!({"state":"pending"})).await;
    assert_eq!(pending[0]["tool"], LIST);
    let id = &pending[0]["id"];
    approve(c, json!({"id":id,"approve":true,"seen":testkit::seen(id)})).await;
    eventually("waiting for the selected change", || d.brain.seen().len() >= 2 && waiting()).await;
    let pending = ok(c, "approvals.list", json!({"state":"pending"})).await;
    assert_eq!(pending[0]["tool"], CHANGE);
    let id = &pending[0]["id"];
    assert!(d.brain.last().unwrap().text().contains("Ceramic sample"));
    let chat = ok(c, "runs.get", json!({"id":run})).await["conversation_id"].clone();
    let messages = ok(c, "messages.list", json!({"conversation_id":chat})).await;
    assert!(!messages.to_string().contains("Ceramic sample"));
    let history = ok(c, "runs.calls", json!({"id":run})).await.to_string();
    assert!(
        !history.contains("Ceramic sample") && !history.contains(pending[0]["input"]["id"].as_str().unwrap())
    );
    d.brain.then([answer("Finished.")]);
    approve(c, json!({"id":id,"approve":true,"seen":testkit::seen(id)})).await;
    eventually("finished chat", || {
        c.read(|db| {
            Ok(db.query_row("SELECT state='done' FROM runs WHERE id=?", [run], |r| r.get::<_, bool>(0))?)
        })
        .unwrap()
    })
    .await;
    assert!(agent.call(LIST, json!({})).await.is_err());
    assert_eq!(home(c, 2).await.as_array().unwrap().len(), 1);
    // The next turn in a group must use the visible transcript, never a
    // runtime session whose earlier prompts contained a private page.
    assert!(d.brain.last().unwrap().session.is_some());
    ok(c, "conversations.update", json!({"id":chat,"agent_ids":[d.primary,d.first]})).await;
    d.brain.then([answer("Group reply.")]);
    let sent =
        ok(c, "messages.send", json!({"conversation_id":chat,"to":[d.primary],"text":"New topic"})).await;
    eventually("group reply", || d.brain.seen().iter().any(|s| s.run_id == sent["run_id"].as_str().unwrap()))
        .await;
    let group = d.brain.last().unwrap();
    assert!(group.session.is_none());
    assert!(!group.text().contains("Ceramic sample"));
    c.k.shutdown().await;
}

// An approval can land before the provider gives back the current turn.
// Keep delivery pending until the original chat has changed or restarted.
async fn queued_page(approved: bool) -> (Desk, String, Value, String) {
    let d = Desk::new("suggest").await;
    let c = &d.c;
    ok(
        c,
        "permissions.save",
        json!({"policy":{"title":"Check reads","rule":"ask","scope":{"tools":[LIST]}}}),
    )
    .await;
    d.brain.then([call(LIST, json!({})), Step::AwaitSteer, answer("Understood.")]);
    let agent = d.chat(&[&d.primary]).await;
    let run = agent.actor.run_id().unwrap().to_string();
    let chat = ok(c, "runs.get", json!({"id":run})).await["conversation_id"].clone();
    let pending = ok(c, "approvals.list", json!({"state":"pending"})).await;
    let id = pending[0]["id"].as_str().unwrap();
    let decision = json!({"id":id,"approve":approved,"note":"Private owner detail","seen":testkit::seen(id)});
    if approved {
        approve(c, decision).await;
    } else {
        ok(c, "approvals.answer", decision).await;
    }
    let key = format!("approval:{id}");
    eventually("the approved page is queued", || {
        c.read(|db| {
            Ok(db
                .prepare_cached("SELECT 1 FROM run_inputs WHERE run_id=? AND ref=? AND turn IS NULL")?
                .exists([&run, &key])?)
        })
        .unwrap()
    })
    .await;
    let handle = if approved {
        let result = c.read(|db| chausar_kernel::approval::get(db, id)).unwrap().result.unwrap();
        assert!(result.to_string().contains("Ceramic sample"));
        result["items"][0]["id"].as_str().unwrap().to_owned()
    } else {
        // Simulate the previous engine queuing the owner's note after a refusal.
        c.write(|tx| {
            let n = tx.execute(
                "UPDATE run_inputs SET text='Private owner detail' WHERE run_id=? AND ref=? AND turn IS NULL",
                [&run, &key],
            )?;
            assert_eq!(n, 1);
            Ok(())
        })
        .unwrap();
        "legacy-handle".into()
    };
    d.brain.then([answer("No changes.")]);
    (d, run, chat, handle)
}

async fn redelivery(c: &Ctx, brain: &Scripted, run: &str, handle: &str) {
    eventually("next turn", || brain.seen().iter().filter(|s| s.run_id == run).count() >= 2).await;
    let prompt = brain.last().unwrap().text();
    assert!(
        !prompt.contains("Ceramic sample")
            && !prompt.contains(handle)
            && !prompt.contains("Private owner detail"),
        "{prompt}"
    );
    let text: String = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT group_concat(text) FROM run_inputs WHERE run_id=? AND ref LIKE 'approval:%'",
                [run],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert!(
        !text.contains("Ceramic sample") && !text.contains(handle) && !text.contains("Private owner detail")
    );
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_private_page_approved_before_a_teammate_joins_never_reaches_the_group() {
    let (d, run, chat, handle) = queued_page(true).await;
    ok(&d.c, "conversations.update", json!({"id":chat,"agent_ids":[d.primary,d.first]})).await;
    let sent = ok(
        &d.c,
        "messages.send",
        json!({"conversation_id":chat,"to":[d.primary],"text":"Carry on","mode":"steer"}),
    )
    .await;
    assert_eq!(sent["delivery"], "steered");
    redelivery(&d.c, &d.brain, &run, &handle).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_private_page_cannot_be_replayed_after_restart() {
    check_restart(true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_legacy_decline_note_does_not_reach_the_next_turn() {
    check_restart(false).await;
}

async fn check_restart(approved: bool) {
    let (d, run, _, handle) = queued_page(approved).await;
    let home = testkit::power_cut(&d.c.k).home(&d.c.k).await;
    let k = testkit::open(
        home,
        d.clock,
        vec![
            Box::new(chausar_providers::testkit::module(d.brain.clone())),
            Box::new(Agents),
            Box::new(Business),
        ],
    );
    k.start().await.unwrap();
    redelivery(&testkit::owner(&k), &d.brain, &run, &handle).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_workspace_or_a_shared_or_stopped_turn_cannot_inherit_a_selection() {
    let d = Desk::new("autonomous").await;
    let c = &d.c;
    let agent = d.chat(&[&d.primary]).await;
    let run = agent.actor.run_id().unwrap();
    let input = json!({"id":list(&agent).await[0]["id"],"action":"dismiss"});
    let yes = ask(&agent, input.clone()).await;
    let ws = ok(c, "workspaces.create", json!({"name":"Other studio","kind":"business"})).await;
    let other = c.k.ctx(agent.actor.clone(), ws["id"].as_str());
    assert!(other.call(LIST, json!({})).await.is_err());
    assert_ne!(other.call(CHANGE, input.clone()).await.unwrap_err().code, Code::ApprovalRequired);
    // A direct label can outlive its original participants in imported data.
    c.write(|tx| {
        tx.execute(
            "INSERT INTO conversation_agents(conversation_id,agent_id,position)
              SELECT conversation_id,?,1 FROM runs WHERE id=?",
            [d.first.as_str(), run],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(agent.call(LIST, json!({})).await.is_err());
    assert!(c.call("approvals.answer", yes.clone()).await.is_err());
    ok(c, "runs.stop", json!({"id":run})).await;
    assert!(c.call("approvals.answer", yes).await.is_err());
    assert_eq!(home(c, 2).await.as_array().unwrap().len(), 2);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hold_and_rules_for_individual_sources_are_enforced() {
    let d = Desk::new("prepare").await;
    let c = &d.c;
    let agent = d.chat(&[&d.primary]).await;
    let source = home(c, 2).await[0]["source_id"].clone();
    let old = json!({"id":list(&agent).await[0]["id"],"action":"complete"});
    c.write(|tx| {
        hold::put(tx, c.workspace()?, Why::Leaving)?;
        hold::lift(tx, c.workspace()?)
    })
    .unwrap();
    assert_eq!(agent.call(CHANGE, old).await.unwrap_err().code, Code::Conflict);
    for tool in [CHANGE, LIST] {
        ok(
            c,
            "permissions.save",
            json!({"policy":{
                "title":tool,"rule":"deny","scope":{"tools":[tool],"object_ids":[source]}
            }}),
        )
        .await;
        let page = list(&agent).await;
        if tool == CHANGE {
            assert_eq!(page.as_array().unwrap().len(), 2);
            let blocked = json!({"id":page[0]["id"],"action":"complete"});
            assert_eq!(agent.call(CHANGE, blocked).await.unwrap_err().code, Code::Denied);
        } else {
            assert_eq!(page.as_array().unwrap().len(), 1);
            assert_eq!(page[0]["title"], "Second sample");
            approve(c, ask(&agent, json!({"id":page[0]["id"],"action":"dismiss"})).await).await;
        }
    }
    assert_eq!(home(c, 2).await[0]["source_id"], source);
    c.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn home_only_arrival_review_stays_out_of_agent_follow_ups() {
    use chausar_agents::{
        message::{self, NewMessage},
        types::{Part, Sender},
    };
    let d = Desk::new("prepare").await;
    let c = &d.c;
    let travel = ok(c, "conversations.create", json!({"agent_ids":[d.primary]})).await;
    let id = travel["id"].as_str().unwrap();
    for text in
        ["I agreed to meet Nila at Blue Hall at 2 pm today.", "I'll arrive at Blue Hall at 14:30 today."]
    {
        c.write(|tx| {
            message::insert(tx, NewMessage::new(c.workspace()?, id, &Sender::Owner, vec![Part::text(text)]))
        })
        .unwrap();
    }
    let shown = home(c, 2).await;
    assert!(shown.as_array().unwrap().iter().any(|row| row["kind"] == "late_arrival"));
    let agent = d.chat(&[&d.primary]).await;
    let items = list(&agent).await;
    assert_eq!(items.as_array().unwrap().len(), 2);
    assert!(items.as_array().unwrap().iter().all(|row| row["kind"] == "commitment"));
    assert!(!items.to_string().contains(id));
    c.k.shutdown().await;
}
