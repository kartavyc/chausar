//! Real ticks, workflow steps and agent turns. Only the two AI accounts are scripted.
use chausar_agents::run::live::Live;
use chausar_kernel::{Actor, Code, Ctx, DAY, HOUR, Role, testkit};
use chausar_providers::backend::{Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::{Effort, ModelInfo};
use chausar_providers::testkit::{Account, Scripted, answer, fail};
use serde_json::{Value, json};
use std::sync::Arc;

struct Desk {
    owner: Ctx,
    agent: Value,
    usual: Arc<Scripted>,
    other: Arc<Scripted>,
    account: Arc<Account>,
}

fn health(model: &str) -> Health {
    let mut h = Health::new(Found::Proven);
    h.models.push(ModelInfo {
        id: model.into(),
        name: model.into(),
        description: None,
        hosted: None,
        context_window: None,
        max_output: None,
        efforts: vec![Effort::Low, Effort::High],
        is_default: true,
        capabilities: Default::default(),
    });
    h
}
fn pick() -> Value {
    json!({"provider_id":"studio","model":"notes","effort":"low"})
}
async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}
impl Desk {
    async fn new() -> Self {
        let usual = Scripted::replying(|_| vec![answer("Usual reply")]);
        let other = Scripted::replying(|_| vec![answer("Studio reply")]);
        let account = Account::beyond(other.clone(), health("notes"), Some("A test program"), None);
        let mut modules = chausar_engine::modules();
        let p = modules.iter_mut().find(|m| m.name() == "providers").unwrap();
        *p = Box::new(Providers::only(vec![
            ("usual", "Everyday", ProviderKind::Program, Account::new(usual.clone(), health("daily"))),
            ("studio", "Studio", ProviderKind::Program, account.clone()),
        ]));
        let k = testkit::kernel(modules).await;
        let ws =
            call(&testkit::owner(&k), "workspaces.create", json!({"name":"Garden","kind":"business"})).await;
        let owner = k.ctx(Actor::Owner, ws["id"].as_str());
        for id in ["usual", "studio"] {
            let p = call(&owner, "providers.connect", json!({"id":id})).await;
            assert_eq!(p["state"], "ready", "{p}");
        }
        call(&owner, "providers.allow_work", json!({"id":"studio","allowed":true})).await;
        call(&owner, "providers.set_default", json!({"id":"usual","model":"daily","effort":"high"})).await;
        call(&owner, "providers.set_fallback", json!({"providers":[{"id":"usual","model":"daily"}]})).await;
        let agent = call(
            &owner,
            "agents.create",
            json!({
                "name":"Mira","provider_id":"usual","model":"daily","effort":"high",
                "autonomy":"suggest","tools":["objects.query"],"skills":["@none"]
            }),
        )
        .await;
        assert_eq!((usual.seen().len(), other.seen().len()), (1, 1), "only connection tests");
        Self { owner, agent, usual, other, account }
    }
    fn input(&self, choice: Value) -> Value {
        json!({"title":"Weekday review","schedule":{"cron":"0 11 * * 1-5","timezone":"Asia/Kolkata"},
            "quiet":true,"catch_up":"skip","do":{"agent_id":self.agent["id"],"prompt":"Review open work","choice":choice}})
    }
    async fn save(&self, choice: Value) -> Value {
        call(&self.owner, "routines.save", self.input(choice)).await
    }
    async fn row(&self, r: &Value) -> Value {
        call(&self.owner, "routines.get", json!({"id":r["id"]})).await
    }
    async fn edit(&self, r: &Value, choice: Value) -> Value {
        let mut input = self.input(choice);
        input["id"] = r["id"].clone();
        input["expected"] = self.row(r).await["revision"].clone();
        input
    }
    async fn wait_for(&self, r: &Value, outcome: &str) -> Value {
        let id = r["id"].as_str().unwrap();
        let now = self.owner.k.now();
        testkit::eventually(outcome, || self.owner.read(|db| {
            Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM routine_log WHERE routine_id=? AND due_at=? AND outcome=?)",
                chausar_kernel::rusqlite::params![id, now, outcome], |row| row.get(0))?)
        }).unwrap()).await;
        self.row(r).await
    }
    async fn queue(&self, manual: Option<&Value>) -> tokio::sync::OwnedSemaphorePermit {
        let live = self.owner.k.ext::<Live>().unwrap();
        let count = live.permits.available_permits();
        let held = live.permits.clone().acquire_many_owned(count as u32).await.unwrap();
        if let Some(r) = manual {
            call(&self.owner, "routines.run_now", json!({"id":r["id"], "expected":r["revision"]})).await;
        } else {
            self.owner.k.clock().advance(HOUR);
        }
        testkit::eventually("agent waiting for its first turn", || {
            self.owner
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM runs WHERE kind='ask' AND state='working' AND turn=0)",
                        [],
                        |row| row.get(0),
                    )?)
                })
                .unwrap()
        })
        .await;
        held
    }
}

#[tokio::test]
async fn a_due_turn_uses_the_revised_account_then_follows_the_agent_without_moving_a_chat() {
    let d = Desk::new().await;
    let c = &d.owner;
    let chat = call(c, "conversations.create", json!({"agent_ids":[d.agent["id"]]})).await;
    let r = d.save(Value::Null).await;
    assert_eq!(r["next_at"], testkit::START + HOUR);
    assert!(r["do"].get("choice").is_none());
    let held = d.queue(None).await;
    let edit = d.edit(&r, pick()).await;
    let updated = call(c, "routines.save", edit.clone()).await;
    assert_ne!(updated["hash"], r["hash"]);
    assert_eq!(c.call("routines.save", edit).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.other.seen().len(), 1);
    drop(held);
    let row = d.wait_for(&r, "done").await;
    assert_eq!(row["last"]["source"], "schedule");
    assert_eq!(row["last"]["note"], "Studio reply");
    assert_eq!(d.usual.seen().len(), 1);
    let seen = d.other.last().unwrap();
    assert!(seen.text().contains("Review open work"));
    assert_eq!((seen.model.as_deref(), seen.effort), (Some("notes"), Some(Effort::Low)));
    let run = call(c, "runs.get", json!({"id":seen.run_id})).await;
    assert_eq!(run["choice"], pick());
    assert_eq!(run["autonomy"], "suggest");
    assert_ne!(run["conversation_id"], chat["id"]);
    assert_eq!(call(c, "agents.get", json!({"id":d.agent["id"]})).await["provider_id"], "usual");
    assert!(call(c, "conversations.get", json!({"id":chat["id"]})).await["choice"].is_null());
    let sent = call(c, "messages.send", json!({"conversation_id":chat["id"],"text":"Ordinary chat"})).await;
    testkit::eventually("chat reply", || d.usual.last().is_some_and(|s| s.run_id == sent["run_id"])).await;
    assert_eq!(d.usual.last().unwrap().effort, Some(Effort::High));
    call(c, "routines.pause", json!({"id":r["id"],"expected":row["revision"]})).await;
    c.k.clock().advance(DAY);
    assert!(d.row(&r).await["next_at"].is_null());
    let reset = call(c, "routines.save", d.edit(&r, Value::Null).await).await;
    assert_eq!(reset["state"], "paused");
    let resumed = call(c, "routines.resume", json!({"id":r["id"],"hash":reset["hash"]})).await;
    assert_eq!(resumed["next_at"], testkit::START + 2 * DAY + HOUR);
    c.k.clock().advance(DAY);
    let row = d.wait_for(&r, "done").await;
    assert_eq!(row["last"]["note"], "Usual reply");
    assert_eq!(d.usual.last().unwrap().model.as_deref(), Some("daily"));
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (3, 2));
    let history = call(c, "routines.history", json!({"id":r["id"]})).await;
    assert_eq!(history.as_array().unwrap().len(), 2);
    c.k.shutdown().await;
}

#[tokio::test]
async fn revoked_access_and_retired_models_fail_in_history_without_using_a_backup() {
    let d = Desk::new().await;
    let c = &d.owner;
    let r = d.save(pick()).await;
    let held = d.queue(None).await;
    call(c, "providers.allow_work", json!({"id":"studio","allowed":false})).await;
    drop(held);
    let row = d.wait_for(&r, "failed").await;
    assert_eq!(row["state"], "failing");
    assert!(row["last"]["note"].as_str().unwrap().contains("unavailable"));
    call(c, "routines.pause", json!({"id":r["id"]})).await;
    assert!(c.call("routines.resume", json!({"id":r["id"]})).await.is_err());
    call(c, "providers.allow_work", json!({"id":"studio","allowed":true})).await;
    call(c, "routines.resume", json!({"id":r["id"]})).await;
    d.account.becomes(health("replaced"));
    call(c, "providers.detect", json!({"id":"studio"})).await;
    c.k.clock().advance(DAY);
    d.wait_for(&r, "failed").await;
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    c.k.shutdown().await;
}

#[tokio::test]
async fn a_provider_rejecting_the_request_does_not_redirect_it_or_leave_the_routine_waiting() {
    let d = Desk::new().await;
    let r = d.save(json!({"provider_id":"studio","model":"notes"})).await;
    d.other.then([fail(Code::AuthRequired, "Sign in again.")]);
    d.owner.k.clock().advance(HOUR);
    d.wait_for(&r, "failed").await;
    assert_eq!(d.other.last().unwrap().effort, None, "no effort inherited from the agent");
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 2));
    d.owner.k.shutdown().await;
}

#[tokio::test]
async fn only_the_owner_can_bind_or_clear_a_supported_choice_for_a_separate_check_in() {
    let d = Desk::new().await;
    let c = &d.owner;
    for bad in [
        json!({"provider_id":"studio","model":"unknown"}),
        json!({"provider_id":"studio","model":"notes","effort":"medium"}),
        json!({"provider_id":"studio","model":"notes","effrot":"low"}),
        json!({"provider_id":"unknown","model":"notes"}),
        json!({"provider_id":"studio"}),
    ] {
        assert!(c.call("routines.save", d.input(bad)).await.is_err());
    }
    let mut once = d.input(pick());
    once["schedule"] = json!({"at":"2026-01-06T11:00"});
    assert!(c.call("routines.save", once).await.is_err());
    let mut linked = d.input(pick());
    linked["do"]["conversation_id"] = json!("chat");
    assert!(c.call("routines.save", linked).await.is_err());
    let r = d.save(pick()).await;
    let mut paused = d.input(pick());
    paused["paused"] = json!(true);
    let mut imported = paused.clone();
    imported["origin"] = json!("playbook:sample");
    assert_eq!(c.call("routines.save", imported).await.unwrap_err().code, Code::Denied);
    let mut clear = d.edit(&r, Value::Null).await;
    clear["paused"] = json!(true);
    for (id, role) in [("member", Role::Member), ("viewer", Role::Viewer)] {
        c.write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
                 VALUES(?1,?1,?1,?1,0,?2)",
                [id, &json!([c.workspace()?]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
        let actor = c.k.ctx(Actor::Person { device_id: id.into(), role }, c.workspace().ok());
        for input in [&paused, &clear] {
            assert_eq!(actor.call("routines.save", input.clone()).await.unwrap_err().code, Code::Denied);
        }
    }
    for level in ["suggest", "prepare", "within_limits", "autonomous"] {
        let a = call(c, "agents.create", json!({"name":level,"autonomy":level})).await;
        let agent = c.clone().with_actor(Actor::Agent {
            agent_id: a["id"].as_str().unwrap().into(),
            run_id: "run_test".into(),
        });
        for input in [&paused, &clear] {
            assert_eq!(agent.call("routines.save", input.clone()).await.unwrap_err().code, Code::Denied);
        }
    }
    assert_eq!(d.row(&r).await["do"]["choice"], pick());
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    c.k.shutdown().await;
}

#[tokio::test]
async fn changed_work_cannot_send_an_old_prompt_to_a_new_account() {
    let d = Desk::new().await;
    let r = d.save(Value::Null).await;
    let held = d.queue(None).await;
    let mut edit = d.edit(&r, pick()).await;
    edit["do"]["prompt"] = json!("Different work");
    call(&d.owner, "routines.save", edit).await;
    drop(held);
    let row = d.wait_for(&r, "failed").await;
    assert!(row["last"]["note"].as_str().unwrap().contains("changed"));
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    d.owner.k.shutdown().await;
}

#[tokio::test]
async fn following_the_agent_reads_its_profile_after_the_wait() {
    let d = Desk::new().await;
    let r = d.save(Value::Null).await;
    let held = d.queue(None).await;
    call(
        &d.owner,
        "agents.update",
        json!({"id":d.agent["id"],"provider_id":"studio","model":"notes","effort":"low"}),
    )
    .await;
    drop(held);
    d.wait_for(&r, "done").await;
    let seen = d.other.last().unwrap();
    assert_eq!((seen.model.as_deref(), seen.effort), (Some("notes"), Some(Effort::Low)));
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 2));
    d.owner.k.shutdown().await;
}

#[tokio::test]
async fn a_paused_copy_keeps_the_reviewed_choice_and_checks_it_before_resume() {
    let d = Desk::new().await;
    let c = &d.owner;
    let original = d.row(&d.save(pick()).await).await;
    assert!(original["reads"].as_array().unwrap().iter().any(|s| {
        s.as_str().is_some_and(|s| s.contains("studio") && s.contains("notes") && s.contains("low"))
    }));
    let agent = call(c, "agents.get", json!({"id":d.agent["id"]})).await;
    let copy = call(
        c,
        "agents.duplicate",
        json!({
            "id":agent["id"], "name":"Second", "expected":agent["copy_revision"],
            "check_ins":{(original["id"].as_str().unwrap()):original["revision"]}
        }),
    )
    .await;
    let rows = call(c, "routines.list", json!({})).await;
    let paused = rows.as_array().unwrap().iter().find(|r| r["do"]["agent_id"] == copy["id"]).unwrap();
    assert_eq!(paused["state"], "paused");
    assert_eq!(paused["do"]["choice"], pick());
    call(c, "providers.allow_work", json!({"id":"studio","allowed":false})).await;
    let resume = json!({"id":paused["id"], "hash":paused["hash"]});
    assert_eq!(c.call("routines.resume", resume).await.unwrap_err().code, Code::Conflict);
    assert!(d.row(paused).await["next_at"].is_null());
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    c.k.shutdown().await;
}

#[tokio::test]
async fn an_explicit_model_without_effort_does_not_inherit_the_same_accounts_default() {
    let d = Desk::new().await;
    let r = d.save(json!({"provider_id":"usual","model":"daily"})).await;
    d.owner.k.clock().advance(HOUR);
    d.wait_for(&r, "done").await;
    let turn = d.usual.last().unwrap();
    assert_eq!((turn.model.as_deref(), turn.effort), (Some("daily"), None));
    assert_eq!(d.other.seen().len(), 1);
    d.owner.k.shutdown().await;
}

#[tokio::test]
async fn a_manual_run_cannot_change_accounts_after_review() {
    let d = Desk::new().await;
    let r = d.row(&d.save(pick()).await).await;
    let held = d.queue(Some(&r)).await;
    let open = d.row(&r).await;
    let again = call(&d.owner, "routines.run_now", json!({"id":r["id"],"expected":r["revision"]})).await;
    assert_eq!(again["id"], open["run_id"]);
    call(&d.owner, "routines.save", d.edit(&r, Value::Null).await).await;
    let changed = d.row(&r).await;
    assert_ne!(changed["revision"], changed["run_revision"]);
    let press = json!({"id":r["id"], "expected":changed["revision"]});
    assert_eq!(d.owner.call("routines.run_now", press).await.unwrap_err().code, Code::Conflict);
    assert_eq!(d.row(&r).await["run_id"], open["run_id"]);
    drop(held);
    let row = d.wait_for(&r, "failed").await;
    assert_eq!(row["last"]["source"], "manual");
    assert!(row["last"]["note"].as_str().unwrap().contains("changed"));
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    d.owner.k.shutdown().await;
}

#[tokio::test]
async fn pausing_before_the_first_turn_stops_a_queued_check() {
    let d = Desk::new().await;
    let r = d.save(pick()).await;
    let held = d.queue(None).await;
    call(&d.owner, "routines.pause", json!({"id":r["id"]})).await;
    drop(held);
    let paused = d.wait_for(&r, "failed").await;
    assert_eq!(paused["state"], "paused");
    assert!(paused["next_at"].is_null());
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1));
    d.owner.k.shutdown().await;
}

#[tokio::test]
async fn no_first_turn_after_the_deadline_even_if_the_worker_is_still_catching_up() {
    let d = Desk::new().await;
    let mut input = d.input(pick());
    input["ends_at"] = json!(d.owner.k.now() + 2 * HOUR);
    let r = call(&d.owner, "routines.save", input).await;
    let held = d.queue(None).await;
    d.owner.k.clock().advance(HOUR);
    drop(held);
    d.wait_for(&r, "cutoff").await;
    testkit::eventually("closed occurrence", || {
        d.owner
            .read(|db| {
                Ok(db.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM runs WHERE kind='ask' AND state IN ('queued','working','waiting'))",
        [],|row| row.get(0))?)
            })
            .unwrap()
    })
    .await;
    assert_eq!((d.usual.seen().len(), d.other.seen().len()), (1, 1), "only the connection tests");
    d.owner.k.shutdown().await;
}

#[path = "check_in_ai/workflow.rs"]
mod workflow;
