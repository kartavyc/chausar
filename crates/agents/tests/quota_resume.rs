//! Managed accounts and real task, timer and permission jobs. No network or local programs.
use chausar_agents::{
    Agents,
    run::{self, Run, RunState},
};
use chausar_kernel::{
    Actor, Clock, Code, Ctx, Error, HOUR, MINUTE, Ms,
    testkit::{self, START, eventually},
};
use chausar_providers::{
    backend::{Found, Health, Limit},
    manage::{ProviderKind, Providers},
    runtime::{Effort, Runtime},
    testkit::{Account, MODEL, Scripted, Step, answer},
};
use serde_json::json;
use std::sync::Arc;

struct Task {
    c: Ctx,
    id: String,
    run: String,
    account: Arc<Account>,
    brain: Arc<Scripted>,
    other: Arc<Account>,
    spare: Arc<Scripted>,
    other_checks: (usize, usize),
}

fn window(used_percent: f64, resets_at: Option<Ms>) -> Limit {
    Limit { name: "Plan".into(), used_percent, credits_available: None, resets_at, window_minutes: Some(300) }
}

impl Task {
    async fn limited(until: Ms) -> Self {
        let brain = Scripted::new([answer("Connected")]);
        let spare = Scripted::new([answer("Connected")]);
        let health = Health { models: brain.models().await.unwrap(), ..Health::new(Found::Proven) };
        let account = Account::beyond(brain.clone(), health.clone(), Some("Needs workspace access"), None);
        let other = Account::new(spare.clone(), health);
        let providers = Providers::only(vec![
            ("first", "Workshop", ProviderKind::Api, account.clone()),
            ("second", "Spare", ProviderKind::Api, other.clone()),
        ]);
        let k = testkit::open(
            testkit::temp_home(),
            Clock::manual(START),
            vec![Box::new(providers), Box::new(Agents)],
        );
        k.start().await.unwrap();
        eventually("initial discovery", || account.glances() > 0 && other.glances() > 0).await;
        let owner = testkit::owner(&k);
        for id in ["first", "second"] {
            assert_eq!(owner.call("providers.connect", json!({"id":id})).await.unwrap()["state"], "ready");
        }
        let ws = owner.call("workspaces.create", json!({"kind":"business","name":"Workshop"})).await.unwrap();
        let c = k.ctx(Actor::Owner, ws["id"].as_str());
        c.call("providers.allow_work", json!({"id":"first","allowed":true})).await.unwrap();
        c.call("providers.set_default", json!({"id":"first","model":MODEL,"effort":"high"})).await.unwrap();
        let agent = c.call("agents.create", json!({"name":"Planner"})).await.unwrap();
        brain
            .then([Step::Fail(Error::new(Code::RateLimited, "Plan full").data(json!({"retry_at":until})))])
            .then([answer("Draft ready")]);
        let task =
            c.call("tasks.create", json!({"title":"Review the draft","agent_id":agent["id"]})).await.unwrap();
        let t = Self {
            c,
            id: task["id"].as_str().unwrap().into(),
            run: task["run_id"].as_str().unwrap().into(),
            account,
            brain,
            other_checks: (other.checks(), other.glances()),
            other,
            spare,
        };
        t.parked(Some(until)).await;
        // Both defaults and backups can change while a task is waiting.
        t.c.call("providers.set_default", json!({"id":"second"})).await.unwrap();
        t.c.call("providers.set_fallback", json!({"providers":[{"id":"second"}]})).await.unwrap();
        t
    }

    fn current(&self) -> Run {
        self.c.k.db().read(|db| run::get(db, &self.run)).unwrap()
    }

    async fn parked(&self, until: Option<Ms>) {
        let key = if until.is_some() { "provider-limit:first" } else { "provider:first" };
        eventually("the scheduler parked the provider job", || {
            self.c
                .k
                .db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM jobs WHERE state='waiting' AND wait_for=? AND run_at=?)",
                        rusqlite::params![key, until.unwrap_or(0)],
                        |row| row.get::<_, bool>(0),
                    )?)
                })
                .unwrap()
        })
        .await;
        let r = self.current();
        assert_eq!(r.state, RunState::Waiting);
        assert_eq!(r.waiting.len(), 1);
        assert_eq!(r.waiting[0].until, until);
        assert_eq!(r.waiting[0].key, "provider:first");
        assert_eq!(r.turn, 1);
        assert_eq!(self.brain.seen().len(), 2); // connection test and the limited turn
        assert_eq!(self.spare.seen().len(), 1);
    }

    async fn reading(&self, limits: Vec<Limit>) {
        self.account.becomes(Health { limits, ..Health::new(Found::Proven) });
        self.c.call("providers.detect", json!({"id":"first"})).await.unwrap();
    }

    async fn recovered(&self) {
        eventually("the original task finished", || self.current().state == RunState::Done).await;
        let task = self.c.call("tasks.get", json!({"id":self.id})).await.unwrap();
        assert_eq!(task["state"], "done");
        assert_eq!(task["run_id"], self.run);
        assert_eq!(task["attempts"], 1);
        assert_eq!(self.current().result.as_deref(), Some("Draft ready"));
        let seen = self.brain.seen();
        assert_eq!(seen.len(), 3);
        for turn in &seen[1..] {
            assert_eq!(turn.run_id, self.run);
            assert_eq!(turn.model.as_deref(), Some(MODEL));
            assert_eq!(turn.effort, Some(Effort::High));
        }
        assert_eq!(self.spare.seen().len(), 1);
        assert_eq!((self.other.checks(), self.other.glances()), self.other_checks);
        self.c.k.shutdown().await;
    }
}

#[tokio::test]
async fn a_new_full_window_extends_the_same_wait_until_the_plan_recovers() {
    let due = START + 2 * MINUTE;
    let t = Task::limited(due).await;
    let wait = t.current().waiting[0].id.clone();
    let checks = t.account.checks();
    // A seemingly free plan and a wake hint cannot shorten the original hold.
    t.reading(vec![window(40.0, Some(due + HOUR))]).await;
    assert_eq!(t.c.k.db().write(|tx| tx.wake_jobs("provider-limit:first")).unwrap(), 1);
    t.parked(Some(due)).await;
    t.c.k.clock().advance(MINUTE);
    t.reading(vec![window(100.0, Some(due)), window(100.0, Some(due + HOUR))]).await;
    t.c.k.clock().advance(MINUTE);
    t.parked(Some(due + 5 * MINUTE)).await;
    assert_eq!(t.current().waiting[0].id, wait);
    t.reading(vec![window(40.0, Some(due + HOUR))]).await;
    t.c.k.clock().advance(5 * MINUTE);
    t.recovered().await;
    assert_eq!(t.account.checks(), checks + 3, "only the three explicit health updates");
}

#[tokio::test]
async fn a_stale_undated_reading_cannot_hold_a_task_forever() {
    let t = Task::limited(START + MINUTE).await;
    t.reading(vec![window(100.0, None)]).await;
    t.c.k.clock().advance(MINUTE);
    t.parked(Some(START + 6 * MINUTE)).await;
    t.c.k.clock().advance(HOUR - MINUTE);
    t.recovered().await;
}

#[tokio::test]
async fn restoring_workspace_access_rechecks_quota_before_resuming() {
    let due = START + MINUTE;
    let t = Task::limited(due).await;
    t.c.call("providers.allow_work", json!({"id":"first","allowed":false})).await.unwrap();
    t.c.k.clock().advance(MINUTE);
    t.parked(None).await;
    t.reading(vec![window(100.0, Some(due + MINUTE))]).await;
    t.c.call("providers.allow_work", json!({"id":"first","allowed":true})).await.unwrap();
    t.parked(Some(due + MINUTE)).await;
    t.c.k.clock().advance(MINUTE);
    t.recovered().await;
}
