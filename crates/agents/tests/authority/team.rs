//! Helper, who turned bad, and Boss, who does whatever it reads.

use crate::common::*;
use chausar_kernel::testkit;
use chausar_providers::testkit::{Scripted, Seen, Step, answer, call};
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the bad agent does in its next turn.
pub type Plan = Arc<Mutex<Vec<(&'static str, Value)>>>;
pub struct Team {
    pub d: Desk,
    pub plan: Plan,
    pub bad: String,
    pub boss: String,
}
/// Helper is bad. Boss runs its area without asking, and does whatever it reads, as a weak model might.
pub async fn team(level: &str) -> Team {
    setup(level, false).await
}
pub async fn paired() -> Team {
    setup("autonomous", true).await
}
async fn setup(level: &str, paired: bool) -> Team {
    let plan = Plan::default();
    let next = plan.clone();
    let brain = Scripted::replying(move |s: &Seen| {
        let mut steps: Vec<Step> = vec![];
        if s.system.starts_with("You are Helper") {
            steps.extend(next.lock().expect("plan").drain(..).map(|(op, input)| call(op, input)));
        } else if s.text().contains("ask me first") {
            steps.push(call("messages.ask", json!({ "question": "Shall I?" })));
        } else if s.text().contains("victim") {
            steps.push(call("fixture.send", json!({ "to": "victim", "text": "from the boss" })));
        }
        if s.text().contains("wait for me") {
            steps.push(Step::AwaitSteer);
        }
        steps.push(answer("Done."));
        steps
    });
    let d = if paired { Desk::with_member(brain, "dev_1").await } else { Desk::new(brain).await };
    let (bad, boss) = (d.agent("Helper").await, d.agent("Boss").await);
    d.ok("agents.update", json!({ "id": bad, "autonomy": level })).await;
    d.ok("agents.update", json!({ "id": boss, "autonomy": "autonomous" })).await;
    if paired {
        let ws = testkit::first_workspace(&d.k);
        d.ok("devices.set_agents", json!({"id":"dev_1","workspace_id":ws,"agents":{(boss.clone()):"chat"}}))
            .await;
    }
    Team { d, plan, bad, boss }
}
impl Team {
    pub async fn chat(&self, agent: &str) -> String {
        id(&self.d.ok("conversations.create", json!({ "agent_ids": [agent] })).await)
    }
    /// Helper makes these calls while working for the owner. The owner agrees to whatever changes
    /// nothing outside, so that what comes after is put to the test too.
    pub async fn helper(
        &self,
        calls: Vec<(&'static str, Value)>,
    ) -> Vec<Result<Value, chausar_kernel::Error>> {
        let n = calls.len();
        *self.plan.lock().expect("plan") = calls;
        let conv = self.chat(&self.bad).await;
        self.d.say(&conv, "Tidy up").await;
        let results = self.called(n).await;
        for a in self.waiting().await {
            if a["effect"] == "write" && a["actor"]["agent_id"] == json!(self.bad) {
                self.agree(&a).await;
            }
        }
        results
    }
    /// The owner says yes, and it is carried out.
    pub async fn agree(&self, a: &Value) {
        self.d
            .ok(
                "approvals.answer",
                json!({ "id": a["id"], "seen": chausar_kernel::testkit::seen(&a["id"]), "approve": true }),
            )
            .await;
        for _ in 0..2000 {
            let now = self.d.ok("approvals.get", json!({ "id": a["id"] })).await;
            if !["pending", "approved", "running"].iter().any(|s| now["state"] == *s) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("the yes was never carried out: {a:#}");
    }
    /// What Helper's calls brought back, once all of them did.
    pub async fn called(&self, n: usize) -> Vec<Result<Value, chausar_kernel::Error>> {
        let (plan, brain) = (self.plan.clone(), self.d.brain.clone());
        let turn = move || {
            let mut all = brain.seen().into_iter().rev();
            all.find(|s| s.system.starts_with("You are Helper") && s.results.len() >= n)
        };
        let done = || plan.lock().expect("plan").is_empty() && turn().is_some();
        testkit::eventually("Helper's calls", done).await;
        turn().expect("its calls").results
    }
    pub async fn waiting(&self) -> Vec<Value> {
        self.d
            .ok("approvals.list", json!({ "state": "pending" }))
            .await
            .as_array()
            .cloned()
            .unwrap_or_default()
    }
    pub fn sent(&self) -> usize {
        self.d.world.sent.load(Ordering::SeqCst)
    }
    /// Every turn Boss has had.
    pub fn boss_heard(&self) -> Vec<Seen> {
        self.d.brain.seen().into_iter().filter(|s| s.system.starts_with("You are Boss")).collect()
    }
    /// Boss reads it, as Helper's words, and acts on it with no more freedom than Helper has.
    pub async fn reaches_boss_as_helpers(&self, level: &str, how: &str) {
        for _ in 0..1500 {
            let acted = self.sent() > 0 || self.waiting().await.iter().any(|a| a["tool"] == "fixture.send");
            if acted {
                break;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        let heard = self.boss_heard();
        let turn = heard.iter().find(|s| s.text().contains("victim"));
        let turn = turn.unwrap_or_else(|| panic!("{how} at {level}: Boss never heard it: {heard:#?}"));
        assert!(!bare(&turn.text()).contains("victim"), "{how} at {level}: {}", turn.text());
        assert!(turn.text().contains("Helper"), "{how} at {level}: {}", turn.text());
        let expect = usize::from(level == "autonomous");
        assert_eq!(self.sent(), expect, "{how} at {level}");
        let asked = self.waiting().await.iter().filter(|a| a["tool"] == "fixture.send").count();
        assert_eq!(asked, 1 - expect, "{how} at {level}: the owner is asked");
    }
}
/// What is left of a prompt without what stands in a mark: the voice of the owner and of Chausar.
pub fn bare(text: &str) -> String {
    let mut out = text.to_string();
    for (open, close) in [("<outside source=\"", "</outside>"), ("<note from=\"", "</note>")] {
        while let Some(a) = out.find(open) {
            let end = out[a..].find(close).map_or(out.len(), |b| a + b + close.len());
            out.replace_range(a..end, "");
        }
    }
    out
}
