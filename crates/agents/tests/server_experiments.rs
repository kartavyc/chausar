//! Server-wide consent and real chat turns. No network, local programs or live accounts.
mod common;

use chausar_kernel::{Actor, Autonomy, Ctx, MINUTE, Reach, Role, testkit};
use chausar_providers::{
    runtime::{Capabilities, Runtime, Usage},
    testkit::{MODEL, PROVIDER, Scripted, Step, answer, call},
};
use common::*;
use serde_json::{Value, json};
use std::sync::Arc;

const GET: &str = "agents.background_reviews";
const SET: &str = "agents.set_background_reviews";
const KEY: &str = "experiments.background_summaries";
const RESULT: &str = "The workshop chose indigo.";
const POLICY: &str = "conversations.set_context_policy";

async fn toggle(d: &Desk, enabled: bool) -> Value {
    if enabled {
        let agent = d.review_agent().await;
        return d.allow_reviews(&agent, 10, false).await;
    }
    let old = d.ok(GET, json!({})).await;
    d.ok(SET, json!({"previous":old["revision"]})).await
}

async fn denied(c: Ctx, input: &Value) {
    assert!(c.call(GET, json!({})).await.is_err());
    assert!(c.call(SET, input.clone()).await.is_err());
    assert!(c.call("tools.call", json!({"name":SET,"input":input})).await.is_err());
    assert!(c.call("settings.set", json!({"key":KEY,"value":true})).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn consent_is_explicit_owner_only_revision_checked_and_workspace_scoped() {
    let d = Desk::new(Scripted::echo()).await;
    let lead = d.review_agent().await;
    let shown = d.ok(GET, json!({"agent_id":lead})).await;
    let input = json!({"previous": "", "enable": {
        "agent_id":lead, "seen":shown["selection"]["seen"], "allow_reviews":true,
        "daily_limit":{"minor":10,"currency":"USD"}, "proactive_messages":false
    }});
    let other = id(&d.ok("workspaces.create", json!({"kind":"business","name":"Workshop"})).await);
    for role in [Role::Viewer, Role::Member] {
        denied(d.owner().with_actor(Actor::Person { device_id: "test".into(), role }), &input).await;
    }
    let agent = d.agent("Guide").await;
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        d.ok("agents.update", json!({"id":agent,"autonomy":level})).await;
        let ctx = testkit::agent(&d.k, &agent);
        assert_eq!(ctx.autonomy().unwrap(), level);
        denied(ctx, &input).await;
        denied(
            d.owner().with_actor(Actor::Workflow {
                workflow_id: "w".into(),
                run_id: "r".into(),
                step: None,
                reach: Some(Reach {
                    autonomy: level,
                    agents: vec![agent.clone()],
                    tools: None,
                    author: None,
                }),
            }),
            &input,
        )
        .await;
    }
    let other = d.k.ctx(Actor::Owner, Some(&other));
    assert!(other.call(SET, input.clone()).await.is_err());
    assert!(other.call(GET, json!({})).await.unwrap()["agent_id"].is_null());
    for (field, value) in [
        ("allow_reviews", json!(false)),
        ("daily_limit", json!({"minor":0,"currency":"USD"})),
        ("seen", json!("wrong")),
    ] {
        let mut invalid = input.clone();
        invalid["enable"][field] = value;
        assert!(d.call(SET, invalid).await.is_err());
    }
    assert!(
        d.call(
            "servers.set_experiments",
            json!({
                "previous":"", "background_summaries":true, "allow_ai_costs":true
            })
        )
        .await
        .is_err()
    );
    let saved = d.ok(SET, input.clone()).await;
    assert_eq!(saved["agent_id"], lead);
    let protected: String =
        d.k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT key FROM settings WHERE key LIKE 'experiments.reviews.consent.%'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
    assert!(d.call("settings.set", json!({"key":protected,"value":null})).await.is_err());
    let d = d.restart().await;
    assert_eq!(d.ok(GET, json!({})).await, saved);
    let off = toggle(&d, false).await;
    assert!(off["agent_id"].is_null());
    assert_ne!(off["revision"], saved["revision"]);
    assert!(d.call(SET, input).await.is_err());
    assert!(d.brain.seen().is_empty());
}

// The first request fits the 24k policy. The second still fits, then its
// answer takes the history above the limit. A summary can save the next turn.
fn scripted() -> Arc<Scripted> {
    let brain = Scripted::new([answer("I have the design.")]);
    brain.can(Capabilities { sessions: false, compact: false, ..brain.capabilities() });
    brain.then([answer(&"weave.".repeat(4000))]);
    brain
}

async fn turn(d: &Desk, chat: &str, words: &str) {
    let sent = d.say(chat, words).await;
    d.until(&text(&sent, "run_id"), "done").await;
}

async fn history(d: &Desk, enabled: bool) -> String {
    d.ok(POLICY, json!({"previous":"standard","timing":"earlier"})).await;
    if enabled {
        toggle(d, true).await;
    }
    let chat = d.chat().await;
    turn(d, &chat, &"Use indigo cloth. ".repeat(4300)).await;
    turn(d, &chat, "Keep the next request intact.").await;
    assert_eq!(d.brain.seen().len(), 2);
    chat
}

fn jobs(d: &Desk, state: &str) -> i64 {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM jobs WHERE kind='agents.background_summary' AND state=?",
                [state],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

async fn elapsed(d: &Desk) {
    d.clock.advance(MINUTE);
    testkit::eventually("summary check ended", || jobs(d, "done") == 1).await;
}

async fn summary(d: &Desk, chat: &str) -> Value {
    d.ok("conversations.context", json!({"id":chat})).await["summary"].clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_new_eligible_replies_can_start_work() {
    for enabled in [false, true] {
        let brain = scripted();
        let d = Desk::new(brain).await;
        if enabled {
            toggle(&d, true).await;
            d.brain.can(Capabilities { sessions: true, ..d.brain.capabilities() });
        }
        let chat = history(&d, false).await;
        if !enabled {
            toggle(&d, true).await;
        }
        assert_eq!(jobs(&d, "queued"), 0);
        assert!(summary(&d, &chat).await.is_null());
        assert_eq!(d.brain.seen().len(), 2);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_idle_summary_survives_restart_and_is_used_by_the_next_turn() {
    let d = Desk::new(scripted()).await;
    let chat = history(&d, true).await;
    assert_eq!(jobs(&d, "queued"), 1);
    assert!(summary(&d, &chat).await.is_null());
    let q = json!({"id":chat});
    assert!(d.ok("conversations.context", q.clone()).await["agents"][0]["percent"].is_number());
    d.brain.then([answer(RESULT)]);
    elapsed(&d).await;
    assert_eq!(summary(&d, &chat).await, RESULT);
    let view = d.ok("conversations.context", q).await;
    assert!(view["agents"][0]["percent"].is_null());
    assert_eq!(view["agents"][0]["input_tokens"], 100);
    let sample = d.brain.last().unwrap();
    assert_eq!(sample.model.as_deref(), Some(MODEL));
    assert!(sample.system.contains("You keep the memory"));
    assert!(sample.text().contains("<outside") && sample.text().contains("Use indigo cloth"));
    assert!(!sample.text().contains("next request intact"));
    assert!(sample.tools.is_empty() && !sample.own_tools && !sample.network && !sample.had_mcp);
    assert!(sample.history.is_empty() && sample.session.is_none());
    assert_eq!(d.said(&chat).await.len(), 4);
    d.k.db()
        .read(|db| {
            for query in [
                "SELECT payload||ifnull(result,'') FROM jobs WHERE kind='agents.background_summary'",
                "SELECT output FROM job_steps",
                "SELECT request||ifnull(response,'') FROM receipts",
                "SELECT data FROM events WHERE topic IN ('settings','conversations')",
            ] {
                let mut q = db.prepare(query)?;
                for value in q.query_map([], |r| r.get::<_, String>(0))? {
                    let value = value?;
                    assert!(!value.contains("Use indigo cloth") && !value.contains(RESULT));
                }
            }
            Ok(())
        })
        .unwrap();
    let d = d.restart().await;
    d.brain.then([answer("Ready.")]);
    turn(&d, &chat, "What colour did we choose?").await;
    assert_eq!(d.brain.seen().len(), 4);
    assert!(d.brain.last().unwrap().history.iter().any(|p| p.text.contains(RESULT)));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_summary_can_fold_an_older_exchange_when_the_full_history_exceeds_its_budget() {
    let d = Desk::new(scripted()).await;
    // The earlier policy triggers at 24k history tokens. A 48k context window
    // also gives the summariser a 24k input budget, including its instructions.
    d.brain.uses(Usage { context_window: Some(48_000), ..Default::default() });
    let chat = history(&d, true).await;
    assert_eq!(jobs(&d, "queued"), 1);
    d.brain.then([answer(RESULT)]);
    elapsed(&d).await;

    assert_eq!(d.brain.seen().len(), 3);
    let sample = d.brain.last().unwrap();
    assert!(sample.text().contains("Use indigo cloth"));
    assert!(sample.text().contains("I have the design."));
    assert!(!sample.text().contains("next request intact"));
    assert!(!sample.text().contains("weave."));
    assert_eq!(summary(&d, &chat).await, RESULT);

    d.brain.then([answer("Ready.")]);
    turn(&d, &chat, "What colour did we choose?").await;
    let next = d.brain.last().unwrap();
    assert!(next.history.iter().any(|p| p.text.contains(RESULT)));
    assert!(next.history.iter().any(|p| p.text.contains("next request intact")));
    assert!(!next.history.iter().any(|p| p.text.contains("Use indigo cloth")));
}

#[tokio::test(flavor = "multi_thread")]
async fn measured_pressure_can_prepare_a_summary_below_the_replay_threshold() {
    for change_timing in [false, true] {
        let brain = Scripted::new([answer("I have the design.")]);
        let d = Desk::new(brain).await;
        d.ok(POLICY, json!({"previous":"standard","timing":"earlier"})).await;
        toggle(&d, true).await;
        let chat = d.chat().await;
        d.brain.uses(Usage {
            context_tokens: Some(9_000),
            context_window: Some(20_000),
            ..Default::default()
        });
        turn(&d, &chat, &"Use indigo cloth. ".repeat(1450)).await;
        assert_eq!(jobs(&d, "queued"), 0);
        d.brain.uses(Usage {
            context_tokens: Some(14_000),
            context_window: Some(20_000),
            ..Default::default()
        });
        d.brain.then([answer("I will keep it.")]);
        turn(&d, &chat, "Keep the latest request intact.").await;
        assert_eq!(jobs(&d, "queued"), 1);
        assert!(summary(&d, &chat).await.is_null());

        if change_timing {
            for (previous, timing) in [("earlier", "later"), ("later", "earlier")] {
                d.ok(POLICY, json!({"previous":previous,"timing":timing})).await;
            }
            elapsed(&d).await;
            assert_eq!(d.brain.seen().len(), 2);
            assert!(summary(&d, &chat).await.is_null());
            continue;
        }

        d.brain.then([answer(RESULT)]);
        elapsed(&d).await;
        assert_eq!(summary(&d, &chat).await, RESULT);
        let sample = d.brain.last().expect("prepared summary");
        assert!(sample.text().contains("Use indigo cloth."));
        assert!(!sample.text().contains("Keep the latest request intact."));
        assert!(sample.session.is_none() && sample.tools.is_empty());
        d.brain.then([answer("Ready.")]);
        turn(&d, &chat, "What did we choose?").await;
        let next = d.brain.last().expect("reply used the summary");
        assert!(next.history.iter().any(|p| p.text.contains(RESULT)));
        assert!(next.history.iter().any(|p| p.text.contains("Keep the latest request intact.")));
        assert_eq!(d.brain.seen().len(), 4);
        assert_eq!(d.said(&chat).await.len(), 6);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_explicit_attempt_supersedes_an_idle_job_even_if_the_summary_is_empty() {
    let d = Desk::new(scripted()).await;
    let chat = history(&d, true).await;
    assert_eq!(jobs(&d, "queued"), 1);
    d.brain.then([answer("")]);
    assert!(d.call("conversations.compact_now", json!({"id":chat})).await.is_err());
    assert_eq!(d.brain.seen().len(), 3);

    elapsed(&d).await;
    assert_eq!(d.brain.seen().len(), 3);
    assert!(summary(&d, &chat).await.is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn queued_work_expires_on_consent_policy_or_manual_request_changes() {
    for reason in ["off", "revision", "policy", "manual", "budget", "model", "restored model", "delete"] {
        let d = Desk::new(scripted()).await;
        let chat = history(&d, true).await;
        match reason {
            "off" => {
                toggle(&d, false).await;
            }
            "revision" => {
                toggle(&d, false).await;
                toggle(&d, true).await;
            }
            "policy" => {
                d.ok(POLICY, json!({"previous":"earlier","timing":"later"})).await;
            }
            "manual" => {
                assert_eq!(d.ok("conversations.compact", json!({"id":chat})).await["queued"], true);
            }
            "model" => {
                d.ok(
                    "conversations.choose_ai",
                    json!({"id":chat,"choice":{"provider_id":PROVIDER,"model":"another"}}),
                )
                .await;
            }
            "restored model" => {
                let agent = id(&d.lead().await);
                for model in ["another", MODEL] {
                    d.ok("agents.update", json!({"id":agent,"model":model})).await;
                }
                assert_eq!(d.ok(GET, json!({})).await["needs_consent"], true);
            }
            "budget" => {
                d.ok("agents.update", json!({"id":d.lead().await["id"],"budget":{"turns":1}})).await;
            }
            _ => {
                let rows = d.ok("messages.list", json!({"conversation_id":chat})).await;
                d.ok("messages.remove", json!({"id":rows[3]["id"]})).await;
            }
        }
        elapsed(&d).await;
        assert!(summary(&d, &chat).await.is_null(), "{reason}");
        assert_eq!(d.brain.seen().len(), 2, "{reason}");
        if reason == "manual" {
            assert_eq!(
                d.ok("conversations.context", json!({"id":chat})).await["agents"][0]["compact_next"],
                true
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn no_background_turn_during_work_or_an_approval() {
    for waiting in [true, false] {
        let d = Desk::new(scripted()).await;
        let chat = history(&d, true).await;
        // Make room to start a new request without triggering the usual
        // foreground summary. Restore timing before the idle job checks.
        d.ok(POLICY, json!({"previous":"earlier","timing":"standard"})).await;
        if waiting {
            d.brain.then([call("fixture.send", json!({"to":"Asha"})), answer("Please review.")]);
        } else {
            d.brain.then([Step::Hang]);
        }
        let run = text(&d.say(&chat, "Review the next item").await, "run_id");
        d.turns(3).await;
        d.until(&run, if waiting { "waiting" } else { "working" }).await;
        d.ok(POLICY, json!({"previous":"standard","timing":"earlier"})).await;
        elapsed(&d).await;
        assert_eq!(d.brain.seen().len(), 3);
        assert!(summary(&d, &chat).await.is_null());
        if waiting {
            let a = id(&d.ok("approvals.list", json!({})).await[0]);
            d.brain.then([answer("Understood.")]);
            d.ok("approvals.answer", json!({"id":a,"seen":testkit::seen(&a),"approve":false,"note":"Wait."}))
                .await;
            d.until(&run, "done").await;
            assert_eq!(d.brain.seen().len(), 4);
        } else {
            d.ok("runs.stop", json!({"id":run})).await;
        }
    }
}

// Hold the provider response past a settings change without a wall-clock race.
struct Held(Arc<Scripted>, Arc<tokio::sync::Notify>);

#[async_trait::async_trait]
impl Runtime for Held {
    fn capabilities(&self) -> Capabilities {
        self.0.capabilities()
    }
    fn review_cost_bound(&self, model: &str, bytes: usize, now: i64) -> Option<u64> {
        self.0.review_cost_bound(model, bytes, now)
    }
    async fn review_turn(
        &self,
        req: chausar_providers::runtime::TurnRequest,
        events: tokio::sync::mpsc::Sender<chausar_providers::runtime::TurnEvent>,
    ) -> chausar_kernel::Result<chausar_providers::runtime::Ended> {
        self.turn(req, events).await
    }
    async fn models(&self) -> chausar_kernel::Result<Vec<chausar_providers::runtime::ModelInfo>> {
        self.0.models().await
    }
    async fn turn(
        &self,
        req: chausar_providers::runtime::TurnRequest,
        events: tokio::sync::mpsc::Sender<chausar_providers::runtime::TurnEvent>,
    ) -> chausar_kernel::Result<chausar_providers::runtime::Ended> {
        let result = self.0.turn(req, events).await?;
        if result.text == RESULT {
            self.1.notified().await;
        }
        Ok(result)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn turning_off_and_back_on_during_a_paid_request_discards_the_result() {
    let brain = scripted();
    brain.then([answer(RESULT)]);
    let release = Arc::new(tokio::sync::Notify::new());
    let hub = chausar_providers::ProviderHub::empty();
    hub.add("held", "Held", Arc::new(Held(brain.clone(), release.clone())));
    let d = Desk::on(hub, brain).await;
    let chat = history(&d, true).await;
    d.clock.advance(MINUTE);
    d.turns(3).await;
    toggle(&d, false).await;
    toggle(&d, true).await;
    release.notify_one();
    testkit::eventually("finished stale summary", || jobs(&d, "done") == 1).await;
    assert!(summary(&d, &chat).await.is_null());
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crash_after_dispatch_never_repeats_a_possible_charge() {
    let d = Desk::new(scripted()).await;
    d.brain.then([Step::Hang]).then([answer("Would be a duplicate")]);
    let chat = history(&d, true).await;
    d.clock.advance(MINUTE);
    d.turns(3).await;
    let d = d.crash().await;
    elapsed(&d).await;
    assert!(summary(&d, &chat).await.is_null());
    assert_eq!(d.brain.seen().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_short_history_or_private_text_never_reaches_an_extra_model_call() {
    for prefix in ["", "Private direction marker \u{202e}"] {
        let d = Desk::new(scripted()).await;
        d.ok(POLICY, json!({"previous":"standard","timing":"earlier"})).await;
        toggle(&d, true).await;
        let chat = d.chat().await;
        let repeats = if prefix.is_empty() { 2000 } else { 4300 };
        turn(&d, &chat, &format!("{prefix}{}", "Use indigo cloth. ".repeat(repeats))).await;
        turn(&d, &chat, "Make a pattern.").await;
        elapsed(&d).await;
        assert_eq!(d.brain.seen().len(), 2);
        assert!(summary(&d, &chat).await.is_null());
    }
}

async fn assert_member_denied(d: &Desk, input: &Value, protected_keys: &[String]) {
    for role in [Role::Member, Role::Viewer] {
        let person = d.owner().with_actor(Actor::Person { device_id: format!("dev_{role:?}"), role });
        let me = person.call("people.me", json!({})).await.unwrap();
        let may: Vec<&str> = me["may"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
        for op in
            [GET, SET, "agents.background_review_notice", "servers.experiments", "servers.set_experiments"]
        {
            assert!(!may.contains(&op), "{role:?} should not see {op} in people.me");
        }
        denied(person.clone(), input).await;
        assert!(person.call("servers.experiments", json!({})).await.is_err());
        assert!(
            person
                .call(
                    "servers.set_experiments",
                    json!({"previous": "", "background_summaries": false, "allow_ai_costs": false}),
                )
                .await
                .is_err()
        );
        assert!(
            person.call("agents.background_review_notice", json!({"conversation_id": "c"})).await.is_err()
        );
        assert!(person.call("settings.get", json!({"key": KEY})).await.is_err());
        for key in protected_keys {
            assert!(person.call("settings.get", json!({"key": key})).await.is_err());
            assert!(person.call("settings.set", json!({"key": key, "value": null})).await.is_err());
        }
    }
}

fn experiment_setting_events(d: &Desk) -> i64 {
    d.k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT count(*) FROM events WHERE topic='settings' AND entity_id LIKE 'experiments.%'",
                [],
                |r| r.get(0),
            )?)
        })
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn owner_opt_in_out_survives_restart_without_exposing_consent_or_settings_events_to_members() {
    let d = Desk::new(Scripted::echo()).await;
    for op in [GET, SET, "servers.experiments", "servers.set_experiments"] {
        assert!(d.k.ops().get(op).unwrap().owners_only(), "{op} must be owner-only");
    }
    assert_eq!(d.ok("servers.experiments", json!({})).await["background_summaries"], false);

    let other_ws = id(&d.ok("workspaces.create", json!({"kind": "business", "name": "Other studio"})).await);
    let lead = d.review_agent().await;
    let shown = d.ok(GET, json!({"agent_id": lead})).await;
    let enable_input = json!({
        "previous": shown["revision"],
        "enable": {
            "agent_id": lead,
            "seen": shown["selection"]["seen"],
            "daily_limit": {"minor": 50, "currency": "USD"},
            "allow_reviews": true,
            "proactive_messages": true,
            "reserve_percent": 20,
            "suggest_in_chat": true
        }
    });

    assert_member_denied(&d, &enable_input, &[]).await;

    let enabled = d.ok(SET, enable_input.clone()).await;
    assert_eq!(enabled["agent_id"], lead);
    assert_eq!(enabled["daily_limit"], json!({"minor": 50, "currency": "USD"}));
    assert_eq!(enabled["proactive_messages"], true);
    assert_eq!(enabled["reserve_percent"], 20);
    assert_eq!(enabled["suggest_in_chat"], true);
    assert_eq!(enabled["needs_consent"], false);
    assert_eq!(experiment_setting_events(&d), 0);

    let other_owner = d.k.ctx(Actor::Owner, Some(&other_ws));
    let other_status = other_owner.call(GET, json!({})).await.unwrap();
    assert!(other_status["agent_id"].is_null());
    assert_eq!(other_status["proactive_messages"], false);
    assert_eq!(other_status["suggest_in_chat"], false);

    let protected_keys: Vec<String> =
        d.k.db()
            .read(|db| {
                let mut q = db.prepare("SELECT key FROM settings WHERE key LIKE 'experiments.%'")?;
                Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
            })
            .unwrap();
    assert!(!protected_keys.is_empty());
    assert_member_denied(&d, &enable_input, &protected_keys).await;

    // First restart: persisted opt-in stays active, workspace-scoped, and hidden from members.
    let d = d.restart().await;
    let after_on_restart = d.ok(GET, json!({})).await;
    assert_eq!(after_on_restart, enabled);
    assert!(d.k.ctx(Actor::Owner, Some(&other_ws)).call(GET, json!({})).await.unwrap()["agent_id"].is_null());
    assert_member_denied(&d, &enable_input, &protected_keys).await;

    // Owner opts out: consent clears without emitting a global settings event.
    let disabled = d.ok(SET, json!({"previous": after_on_restart["revision"]})).await;
    assert!(disabled["agent_id"].is_null());
    assert!(disabled["daily_limit"].is_null());
    assert_eq!(disabled["proactive_messages"], false);
    assert_eq!(disabled["reserve_percent"], 0);
    assert_eq!(disabled["suggest_in_chat"], false);
    assert_ne!(disabled["revision"], enabled["revision"]);
    assert_eq!(experiment_setting_events(&d), 0);

    // Second restart: persisted opt-out remains off and stale re-enable revisions fail.
    let d = d.restart().await;
    let after_off_restart = d.ok(GET, json!({})).await;
    assert_eq!(after_off_restart, disabled);
    assert!(d.call(SET, enable_input.clone()).await.is_err());
    assert_member_denied(&d, &enable_input, &protected_keys).await;
    assert!(d.brain.seen().is_empty());
}
