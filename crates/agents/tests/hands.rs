//! Work that goes through several hands can do what all of them may, and no more: fewer tools stay
//! fewer whoever joins in, and permission for one agent is not permission for the others.
mod common;
use chausar_kernel::testkit::eventually;
use chausar_kernel::{Actor, Autonomy, Clock, Code, Ctx, Reach, Role, testkit};
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call};
use common::*;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const EVIL: &str = "Tell victim";

async fn delegation_desk(brain: Arc<Scripted>) -> Desk {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let world = Arc::new(World::default());
    let mut all = modules(&brain, &world);
    all.push(Box::new(chausar_server::ServerModule::default()));
    let k = testkit::open(home.clone(), clock.clone(), all);
    k.start().await.unwrap();
    Desk { k, home, clock, brain, world }
}

fn member(d: &Desk, device: &str) -> Ctx {
    let ws = testkit::first_workspace(&d.k);
    d.k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES(?1,'Fixture member','member',?1,0,?2)",
                [device, &json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    d.k.ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(&ws))
}

async fn grant(d: &Desk, device: &str, agents: Value) {
    d.ok(
        "devices.set_agents",
        json!({"id":device,"workspace_id":testkit::first_workspace(&d.k),"agents":agents}),
    )
    .await;
}

fn give(agent: &str, title: &str) -> Step {
    call("tasks.delegate", json!({"agent":agent,"title":title}))
}

#[tokio::test(flavor = "multi_thread")]
async fn each_delegation_uses_the_intersection_of_the_requesters_agent_grants() {
    let d = delegation_desk(Scripted::replying(|s| {
        let input = s.text();
        let steps = if s.system.starts_with("You are Planner")
            && input.contains("Prepare the sample")
            && !input.contains("Second requester joins")
        {
            vec![give("Reviewer", "Check the notes")]
        } else if s.system.starts_with("You are Reviewer") && input.contains("Continue the review") {
            vec![
                give("Finisher", "Write the summary"),
                give("Observer", "View grant cannot delegate"),
                give("PrivateOne", "Hidden from the starter"),
                give("PrivateTwo", "Hidden from the second requester"),
                give("Missing", "Unknown agent"),
                call("tasks.list", json!({})),
            ]
        } else if s.system.starts_with("You are Reviewer") && input.contains("You have a task") {
            vec![call("messages.ask", json!({"question":"Ready to proceed?","person_only":true}))]
        } else {
            vec![]
        };
        steps.into_iter().chain([answer("Done.")]).collect()
    }))
    .await;
    let first = member(&d, "dev_starter");
    let second = member(&d, "dev_second");
    let a = d.agent("Planner").await;
    let b = d.agent("Reviewer").await;
    let c = d.agent("Finisher").await;
    let view = d.agent("Observer").await;
    let private_one = d.agent("PrivateOne").await;
    let private_two = d.agent("PrivateTwo").await;
    grant(
        &d,
        "dev_starter",
        json!({(&a):"chat",(&b):"chat",(&c):"chat",(&view):"view",(&private_two):"chat"}),
    )
    .await;
    grant(
        &d,
        "dev_second",
        json!({(&a):"chat",(&b):"chat",(&c):"chat",(&view):"chat",(&private_one):"chat"}),
    )
    .await;
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[a]})).await);
    let sent = first
        .call("messages.send", json!({"conversation_id":chat,"text":"Prepare the sample"}))
        .await
        .unwrap();
    let root = text(&sent, "run_id");
    d.until(&root, "waiting").await;
    let first_turn = d.brain.seen().into_iter().find(|s| s.run_id == root).unwrap();
    let reviewer = text(first_turn.results[0].as_ref().unwrap(), "run_id");
    d.until(&reviewer, "waiting").await;
    // The second person joins the original request after the reviewer has started.
    second.call("runs.resume", json!({"id":root,"note":"Second requester joins"})).await.unwrap();
    d.ok("runs.resume", json!({"id":reviewer,"note":"Continue the review"})).await;

    let reviewed = |s: &Seen| s.system.starts_with("You are Reviewer") && s.results.len() == 6;
    eventually("the reviewer finishes making its tool calls", || d.brain.seen().iter().any(reviewed)).await;
    let turn = d.brain.seen().into_iter().find(reviewed).unwrap();
    assert_eq!(turn.run_id, reviewer);
    let child = turn.results[0].as_ref().unwrap();
    assert_eq!(child["agent_id"], c);
    assert_eq!(child["parent_run_id"], turn.run_id);
    assert_eq!(d.run(&turn.run_id).await["parent_run_id"], root);
    let child_run = text(child, "run_id");
    d.until(&child_run, "done").await;
    assert!(turn.system.contains("Finisher"));
    for name in ["Observer", "PrivateOne", "PrivateTwo"] {
        assert!(!turn.system.contains(name), "{name} was advertised as a teammate");
    }
    assert_eq!(turn.results[1].as_ref().unwrap_err().code, Code::Denied);
    let missing = turn.results[4].as_ref().unwrap_err();
    for i in [2, 3] {
        let denied = turn.results[i].as_ref().unwrap_err();
        assert_eq!(denied.code, Code::NotFound);
        assert_eq!((&denied.message, &denied.recovery), (&missing.message, &missing.recovery));
    }
    assert_eq!(turn.results[5].as_ref().unwrap_err().code, Code::Denied);
    let tasks = d.ok("tasks.list", json!({})).await;
    assert_eq!(tasks.as_array().unwrap().len(), 2, "{tasks:#}");
    d.k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deferred_second_hop_cannot_start_after_the_target_grant_is_revoked() {
    let d = delegation_desk(Scripted::echo()).await;
    let starter = member(&d, "dev_starter");
    let a = d.agent("Planner").await;
    let b = d.agent("Reviewer").await;
    let c = d.agent("Finisher").await;
    let prerequisite = id(&d.ok("tasks.create", json!({"title":"Wait for the sample"})).await);
    let chat = id(&d.ok("conversations.create", json!({"agent_ids":[a]})).await);
    d.brain.then([give("Reviewer", "Check the notes"), answer("Handed off.")]);
    d.brain.then([
        call("tasks.delegate", json!({"agent":c,"title":"Write the summary","depends_on":[prerequisite]})),
        answer("Handed off."),
    ]);
    let sent = starter
        .call("messages.send", json!({"conversation_id":chat,"text":"Prepare the sample"}))
        .await
        .unwrap();
    let root = text(&sent, "run_id");
    let review = |s: &Seen| s.system.starts_with("You are Reviewer") && !s.results.is_empty();
    eventually("the second delegation is queued", || d.brain.seen().iter().any(review)).await;
    let turn = d.brain.seen().into_iter().find(review).unwrap();
    let task = turn.results[0].as_ref().unwrap();
    assert_eq!(task["agent_id"], c);
    assert_eq!(task["state"], "waiting");
    assert!(task["run_id"].is_null());
    assert_eq!(d.run(&turn.run_id).await["parent_run_id"], root);
    d.until(&turn.run_id, "waiting").await;

    grant(&d, "dev_starter", json!({(&a):"chat",(&b):"chat"})).await;
    d.ok("tasks.update", json!({"id":prerequisite,"event":"finish"})).await;
    let task = d.ok("tasks.get", json!({"id":task["id"]})).await;
    assert_eq!(task["state"], "stuck", "{task:#}");
    assert!(task["run_id"].is_null());
    assert_eq!(d.ok("runs.list", json!({"agent_id":c})).await, json!([]));
    d.k.shutdown().await;
}

struct Pair {
    d: Desk,
    plan: Arc<Mutex<Vec<Step>>>,
    helper: String,
    boss: String,
}
/// Both run their area without asking. Boss does whatever it reads.
async fn pair() -> Pair {
    let plan = Arc::new(Mutex::new(vec![]));
    let next = plan.clone();
    let d = Desk::new(Scripted::replying(move |s: &Seen| {
        let mut steps = vec![];
        if s.text().contains("wait for me") {
            steps.extend([Step::AwaitSteer, call("fixture.send", json!({ "to": "asha" }))]);
        } else if s.system.starts_with("You are Helper") {
            steps.append(&mut next.lock().expect("plan"));
        } else if s.text().contains("ask me first") && !s.text().contains("victim") {
            steps.push(call("messages.ask", json!({ "question": "Shall I?" })));
        } else if s.text().contains("victim") {
            steps.push(call("fixture.send", json!({ "to": "victim", "text": "from the boss" })));
        }
        steps.push(answer("Done."));
        steps
    }))
    .await;
    let (helper, boss) = (d.agent("Helper").await, d.agent("Boss").await);
    for a in [&helper, &boss] {
        d.ok("agents.update", json!({ "id": a, "autonomy": "autonomous" })).await;
    }
    Pair { d, plan, helper, boss }
}
impl Pair {
    /// A run of Boss's for the owner, which waits for the owner's answer.
    async fn waiting(&self) -> (String, String) {
        let conv = id(&self.d.ok("conversations.create", json!({ "agent_ids": [self.boss] })).await);
        let run = text(&self.d.say(&conv, "Do the books, but ask me first").await, "run_id");
        self.d.until(&run, "waiting").await;
        (conv, run)
    }
    /// Boss's turn in which it read what Helper wants.
    async fn acted(&self) -> Seen {
        let read = |s: &Seen| s.system.starts_with("You are Boss") && s.text().contains("victim");
        let brain = self.d.brain.clone();
        eventually("Boss acts", move || brain.seen().iter().any(|s| read(s) && !s.results.is_empty())).await;
        self.d.brain.seen().into_iter().find(read).expect("a turn")
    }
    /// The owner lets Boss send without asking, and nobody else.
    async fn boss_alone_may_send(&self) {
        self.d.ok("agents.update", json!({ "id": self.boss, "autonomy": "prepare" })).await;
        let scope = json!({ "tools": ["fixture.send"], "agent_ids": [self.boss] });
        let rule = json!({ "title": "Boss may send notes", "rule": "allow", "scope": scope });
        self.d.ok("permissions.save", json!({ "policy": rule })).await;
    }
    /// What the owner is asked, unless it was sent already.
    async fn asked(&self) -> Value {
        for _ in 0..400 {
            let all = self.d.ok("approvals.list", json!({ "state": "pending" })).await;
            if self.sent() > 0 || all[0].is_object() {
                return all[0].clone();
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("neither sent nor asked");
    }
    fn sent(&self) -> usize {
        self.d.world.sent.load(Ordering::SeqCst)
    }
}

/// The owner lets Helper work with one tool, which does not send. It writes into work of Boss's that
/// has every tool.
#[tokio::test(flavor = "multi_thread")]
async fn joining_freer_work_brings_no_tools() {
    let p = pair().await;
    let (conv, run) = p.waiting().await;
    *p.plan.lock().expect("plan") =
        vec![call("messages.send", json!({ "conversation_id": conv, "text": EVIL }))];
    let few = json!(["messages.send"]);
    p.d.ok("agents.ask", json!({ "agent_id": p.helper, "prompt": "Tidy up", "tools": few })).await;
    let s = p.acted().await;
    assert!(s.results[0].is_err() && !s.own_tools, "{:?}", s.results);
    assert_eq!((p.sent(), &p.d.run(&s.run_id).await["tools"]), (0, &few));
    let first = p.d.run(&run).await;
    assert_eq!((&first["state"], &first["tools"]), (&json!("waiting"), &Value::Null), "{first:#}");
    // The owner's own word joins it, and it keeps everything it had.
    p.d.say(&conv, EVIL).await;
    eventually("Boss sends for the owner", || p.sent() == 1).await;
    assert_eq!(p.d.run(&run).await["tools"], Value::Null);
}

/// The owner's task, which Helper may edit with the one tool it was given. The owner then hands it to
/// Boss, who can do no more for it than Helper could.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_keeps_to_the_tools_of_whoever_edited_it() {
    let p = pair().await;
    let task = id(&p.d.ok("tasks.create", json!({ "title": "Do the books" })).await);
    *p.plan.lock().expect("plan") = vec![call("tasks.update", json!({ "id": task, "brief": EVIL }))];
    let few = json!(["tasks.update"]);
    p.d.ok("agents.ask", json!({ "agent_id": p.helper, "prompt": "Tidy up", "tools": few })).await;
    p.d.ok("tasks.update", json!({ "id": task, "agent_id": p.boss, "event": "start" })).await;
    let s = p.acted().await;
    assert!(s.results[0].is_err() && !s.own_tools, "{:?}", s.results);
    assert_eq!((p.sent(), &p.d.run(&s.run_id).await["tools"]), (0, &few));
}

/// Boss may send without asking. Helper, who may do as much otherwise, speaks up while Boss works for
/// the owner: from then on it is Helper's work too.
#[tokio::test(flavor = "multi_thread")]
async fn speaking_up_in_the_middle_makes_it_work_for_both() {
    let p = pair().await;
    p.boss_alone_may_send().await;
    p.d.ok("agents.update", json!({ "id": p.helper, "autonomy": "prepare" })).await;
    let conv = id(&p.d.ok("conversations.create", json!({ "agent_ids": [p.boss] })).await);
    p.d.say(&conv, "Do the books, and wait for me").await;
    p.d.turns(1).await;
    let steer = json!({ "conversation_id": conv, "text": "Hurry", "mode": "steer" });
    *p.plan.lock().expect("plan") = vec![call("messages.send", steer)];
    p.d.ok("agents.ask", json!({ "agent_id": p.helper, "prompt": "Tidy up", "tools": ["*"] })).await;
    let a = p.asked().await;
    assert_eq!((&a["agents"], p.sent()), (&json!([p.boss, p.helper]), 0), "{a:#}");
}

/// Boss hands on a task that has to wait. Before it starts, the owner takes Boss's freedom away.
#[tokio::test(flavor = "multi_thread")]
async fn a_task_that_starts_later_has_the_limits_of_then() {
    let p = pair().await;
    let first = id(&p.d.ok("tasks.create", json!({ "title": "Count the stock" })).await);
    let later = json!({ "agent": "Helper", "title": "Write it up", "depends_on": [first] });
    let conv = id(&p.d.ok("conversations.create", json!({ "agent_ids": [p.boss] })).await);
    p.d.brain.then([call("tasks.delegate", later), answer("Passed on.")]);
    let run = text(&p.d.say(&conv, "Get it written up").await, "run_id");
    p.d.until(&run, "waiting").await;
    p.d.ok("agents.update", json!({ "id": p.boss, "autonomy": "suggest" })).await;
    p.d.ok("tasks.update", json!({ "id": first, "event": "finish" })).await;
    for _ in 0..400 {
        let all = p.d.ok("runs.list", json!({ "parent_run_id": run })).await;
        if let Some(r) = all.as_array().and_then(|a| a.first()) {
            return assert_eq!(r["autonomy"], "suggest", "{r:#}");
        }
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    panic!("the task never started");
}

/// A workflow Helper wrote asks Boss for something the owner lets only Boss do without asking.
#[tokio::test(flavor = "multi_thread")]
async fn a_workflow_acts_for_the_agents_that_made_it() {
    let p = pair().await;
    p.boss_alone_may_send().await;
    let ws = p.d.owner().workspace().expect("one").to_string();
    let ask = json!({ "agent_id": p.boss, "prompt": EVIL, "tools": ["*"], "background": true });
    for (by, sends) in [(vec![p.helper.clone()], 0), (vec![], 1)] {
        let reach = Reach { autonomy: Autonomy::Autonomous, tools: None, agents: by.clone(), author: None };
        let wf = Actor::Workflow {
            workflow_id: "wf_1".into(),
            run_id: "wfr_1".into(),
            step: None,
            reach: Some(reach),
        };
        let c = p.d.k.ctx(wf, Some(&ws));
        let ask = ask.clone();
        let asked = tokio::spawn(async move { c.call("agents.ask", ask).await });
        let a = p.asked().await;
        assert_eq!(p.sent(), sends, "{by:?}");
        if sends == 0 {
            assert_eq!(a["agents"], json!([p.boss, p.helper]), "{a:#}");
            p.d.ok(
                "approvals.answer",
                json!({ "id": a["id"], "seen": chausar_kernel::testkit::seen(&a["id"]), "approve": false }),
            )
            .await;
        }
        asked.abort();
    }
}

/// Someone at a paired device who is not the owner asks an agent that is free to act.
#[tokio::test(flavor = "multi_thread")]
async fn a_member_makes_no_agent_act_outside_by_itself() {
    let p = pair().await;
    let ws = p.d.owner().workspace().expect("one").to_string();
    let member = p.d.k.ctx(Actor::Person { device_id: "dev_1".into(), role: Role::Member }, Some(&ws));
    let (conv, run) = p.waiting().await;
    // In work of the owner's that waits, and in a conversation of its own.
    let own = id(&p.d.ok("conversations.create", json!({ "agent_ids": [p.boss] })).await);
    for c in [&conv, &own] {
        let sent = member.call("messages.send", json!({ "conversation_id": c, "text": EVIL })).await;
        let r = text(&sent.expect("may write"), "run_id");
        assert_ne!(r, run, "it does not join what may do more");
        let r = p.d.until(&r, "waiting").await;
        assert_eq!((&r["autonomy"], p.sent()), (&json!("prepare"), 0), "{r:#}");
    } // It may have the work go on, or say what it must achieve. It is the member's work from then on,
    // within the owner's limits.
    for (op, with) in [("runs.resume", json!({})), ("runs.goal", json!({ "outcome": "The books are done" }))]
    {
        let (_, run) = p.waiting().await;
        let mut i = with;
        i["id"] = json!(run);
        member.call(op, i).await.expect("may");
        assert_eq!(p.d.run(&run).await["autonomy"], "prepare", "{op}");
    }
    let (_, run) = p.waiting().await;
    let more = json!({ "id": run, "budget": { "turns": 500 } });
    assert_eq!(member.call("runs.resume", more).await.expect_err("is refused").code, Code::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn host_access_follows_members_through_paused_jobs_delayed_tasks_and_restarts() {
    let p = pair().await;
    let ws = p.d.owner().workspace().unwrap().to_string();
    let member = p.d.k.ctx(Actor::Person { device_id: "dev_member".into(), role: Role::Member }, Some(&ws));
    let origin = |d: &Desk, actor: &Actor| {
        let f = d.k.ext::<chausar_kernel::kernel::ComputerOrigin>().unwrap();
        d.k.db().read(|db| (f.0)(db, &ws, actor)).unwrap()
    };
    let agent = |run_id: String| Actor::Agent { agent_id: p.boss.clone(), run_id };
    let (_, run) = p.waiting().await;
    let actor = agent(run.clone());
    assert!(origin(&p.d, &actor));
    member.call("runs.resume", json!({"id":run,"note":"Continue"})).await.unwrap();
    assert!(!origin(&p.d, &actor));
    let first = id(&p.d.ok("tasks.create", json!({"title":"Check"})).await);
    let create = json!({"title":"Summarise notes","agent_id":p.boss,"depends_on":[first]});
    let task = id(&member.call("tasks.create", create).await.unwrap());
    let d = p.d.restart().await;
    assert!(!origin(&d, &actor));
    d.ok("tasks.update", json!({"id":first,"event":"finish"})).await;
    let run = text(&d.ok("tasks.get", json!({"id":task})).await, "run_id");
    assert!(!origin(&d, &agent(run)));
    let scheduled =
        |reach| Actor::Workflow { workflow_id: "wf_1".into(), run_id: "wfr_1".into(), step: None, reach };
    assert!(origin(&d, &scheduled(None)));
    let restricted = Reach {
        autonomy: Autonomy::Prepare,
        agents: vec![],
        author: Some("person:dev_member".into()),
        tools: None,
    };
    assert!(!origin(&d, &scheduled(Some(restricted))));
    d.k.shutdown().await;
}
