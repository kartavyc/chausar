//! A separate AI for automatic memory reviews: two managed accounts with scripted models, a manual
//! clock, and no network, sign-in or real chat.
use chausar_agents::Agents;
use chausar_kernel::testkit::{self, eventually};
use chausar_kernel::{Actor, Ctx, Kernel, MINUTE, Role};
use chausar_providers::backend::{Found, Health};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::{Capabilities, Runtime};
use chausar_providers::testkit::{Account, MODEL, Scripted, Step, answer, data};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

const GET: &str = "agents.background_reviews";
const SET: &str = "agents.set_background_reviews";
const LEARNED: &str = "Orders are packed every Monday morning.";

/// Answers chats, and takes `thinks` over a memory review.
fn brain(thinks: Duration) -> Arc<Scripted> {
    let brain = Scripted::replying(move |s| {
        if s.system.contains("You look back at finished work") {
            let memory = json!({"text":LEARNED,"kind":"fact","subject":null,"quote":null});
            return vec![Step::Pause(thinks), data(json!({"memories":[memory],"skill":null}))];
        }
        vec![answer("The packing list is ready for you.")]
    });
    brain.can(Capabilities { sessions: false, compact: false, ..brain.capabilities() });
    brain
}

struct Shop {
    k: Kernel,
    c: Ctx,
    own: Arc<Scripted>,
    other: Arc<Scripted>,
    agent: String,
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_else(|| panic!("no {key} in {v}")).to_string()
}
fn reviews(brain: &Scripted) -> usize {
    brain.seen().iter().filter(|s| s.system.contains("You look back at finished work")).count()
}
// Connecting a provider checks it with a fixed request. No chat or review should
// reach this account before the owner approves it and the quiet period elapses.
fn only_connection_check(brain: &Scripted) {
    let requests = brain.seen();
    assert_eq!(requests.len(), 1);
    let probe = &requests[0];
    assert_eq!(probe.text(), "This is a connection test. Reply with the single word: ready");
    assert!(probe.history.is_empty() && probe.tools.is_empty() && probe.session.is_none());
}

fn separate() -> Value {
    json!({"provider_id":"studio","model":MODEL,"effort":"low"})
}

/// A business where the agent works on "desk". "studio" is connected, but needs the owner's
/// permission to work here.
async fn shop(thinks: Duration) -> Shop {
    let (own, other) = (brain(Duration::ZERO), brain(thinks));
    let mut models = own.models().await.unwrap();
    for id in ["unpriced", "executes", "session", "tiny-b", "tiny-a", "mid"] {
        let mut m = models[0].clone();
        m.id = id.into();
        m.is_default = false;
        m.capabilities.executes = id == "executes";
        m.capabilities.sessions = id == "session";
        models.push(m);
    }
    let health = Health { models, ..Health::new(Found::Proven) };
    let studio = Account::beyond(other.clone(), health.clone(), Some("A test program"), None);
    let providers = Providers::only(vec![
        ("desk", "Desk account", ProviderKind::Api, Account::new(own.clone(), health)),
        ("studio", "Studio account", ProviderKind::Api, studio),
    ]);
    let k = testkit::kernel(vec![Box::new(providers), Box::new(Agents)]).await;
    let ws = testkit::owner(&k)
        .call("workspaces.create", json!({"name":"Garden","kind":"business"}))
        .await
        .unwrap();
    let c = k.ctx(Actor::Owner, ws["id"].as_str());
    for id in ["desk", "studio"] {
        let p = c.call("providers.connect", json!({"id":id})).await.unwrap();
        assert_eq!(p["state"], "ready");
    }
    c.call("providers.set_default", json!({"id":"desk","model":MODEL})).await.unwrap();
    let agent =
        c.call("agents.create", json!({"name":"Mira","provider_id":"desk","model":MODEL})).await.unwrap();
    Shop { agent: text(&agent, "id"), k, c, own, other }
}

impl Shop {
    async fn ok(&self, op: &str, input: Value) -> Value {
        self.c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn work_here(&self, allowed: bool) {
        self.ok("providers.allow_work", json!({"id":"studio","allowed":allowed})).await;
    }
    /// What the owner would send after looking at the current choice.
    async fn consent(&self, memory: Option<Value>) -> Value {
        let mut look = json!({"agent_id":self.agent});
        if let Some(choice) = &memory {
            look["memory_ai"] = choice.clone();
        }
        let shown = self.ok(GET, look).await;
        let mut enable = json!({
            "agent_id":self.agent, "seen":shown["selection"]["seen"], "allow_reviews":true,
            "daily_limit":{"minor":10,"currency":"USD"}, "proactive_messages":false
        });
        if let Some(choice) = memory {
            enable["memory_ai"] = json!({"choice":choice,"seen":shown["memory_ai"]["selection"]["seen"]});
        }
        json!({"previous":shown["revision"],"enable":enable})
    }
    async fn chat(&self) -> String {
        text(&self.ok("conversations.create", json!({"agent_ids":[self.agent]})).await, "id")
    }
    async fn say(&self, chat: &str) {
        let words = "Please prepare the packing list, because we always pack every order on Monday morning.";
        let sent = self.ok("messages.send", json!({"conversation_id":chat,"text":words})).await;
        let run = text(&sent, "run_id");
        eventually("the reply", || {
            let state = self.k.db().read(|db| {
                Ok(db.query_row("SELECT state FROM runs WHERE id=?", [&run], |r| r.get::<_, String>(0))?)
            });
            state.unwrap() == "done"
        })
        .await;
    }
    fn count(&self, sql: &str) -> i64 {
        self.k.db().read(|db| Ok(db.query_row(sql, [], |r| r.get(0))?)).unwrap()
    }
    fn waiting(&self) -> i64 {
        self.count(
            "SELECT count(*) FROM jobs WHERE kind='agents.learn' AND state IN ('queued','running','waiting')",
        )
    }
    /// The quiet period passes and the review job ends, whatever it decided.
    async fn quiet(&self) {
        assert_eq!(self.waiting(), 1);
        self.k.clock().advance(10 * MINUTE);
        eventually("the review job to end", || self.waiting() == 0).await;
    }
    fn learned(&self) -> i64 {
        self.count(&format!("SELECT count(*) FROM memories WHERE text='{LEARNED}'"))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_the_agreed_ai_reviews_and_it_gets_no_tools() {
    let s = shop(Duration::ZERO).await;
    s.work_here(true).await;
    let saved = s.ok(SET, s.consent(Some(separate())).await).await;
    assert_eq!(saved["memory_ai"]["choice"], separate());
    assert_eq!(saved["memory_ai"]["needs_consent"], false);
    assert_eq!(saved["memory_ai"]["selection"]["provider"], "Studio account");
    assert_eq!(saved["selection"]["provider"], "Desk account");
    let chat = s.chat().await;
    s.say(&chat).await;
    only_connection_check(&s.other);
    s.quiet().await;
    assert_eq!((reviews(&s.own), reviews(&s.other), s.learned()), (0, 1, 1));
    let seen = s.other.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some(MODEL));
    assert_eq!(seen.effort, Some(chausar_providers::runtime::Effort::Low));
    assert!(seen.tools.is_empty() && !seen.own_tools && !seen.network && !seen.had_mcp);
    assert!(seen.history.is_empty() && seen.session.is_none());
    // The one daily limit covers it.
    assert_eq!(s.ok(GET, json!({})).await["counted_micros"], 50);

    // Agreeing again without it goes back to the agent's own AI.
    let back = s.ok(SET, s.consent(None).await).await;
    assert!(back["memory_ai"]["choice"].is_null());
    s.say(&chat).await;
    s.quiet().await;
    assert_eq!((reviews(&s.own), reviews(&s.other)), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_off_until_the_owner_agrees_to_a_named_and_allowed_account_and_model() {
    let s = shop(Duration::ZERO).await;
    let look = |choice: Value| s.ok(GET, json!({"agent_id":s.agent,"memory_ai":choice}));
    // Connected, but not allowed to work for this business.
    assert!(look(separate()).await["memory_ai"]["selection"].is_null());
    s.work_here(true).await;
    for bad in [
        json!({}),
        json!({"provider_id":"studio"}),
        json!({"model":MODEL}),
        json!({"provider_id":"studio","model":"unlisted"}),
        json!({"provider_id":"studio","model":MODEL,"effort":"max"}),
        json!({"provider_id":"missing","model":MODEL}),
    ] {
        assert!(look(bad.clone()).await["memory_ai"]["selection"].is_null(), "{bad}");
    }
    // Looking agrees to nothing.
    assert!(s.ok(GET, json!({})).await["agent_id"].is_null());

    let input = s.consent(Some(separate())).await;
    for seen in [json!("wrong"), input["enable"]["seen"].clone()] {
        let mut wrong = input.clone();
        wrong["enable"]["memory_ai"]["seen"] = seen;
        assert!(s.c.call(SET, wrong).await.is_err());
    }
    let mut another = input.clone();
    another["enable"]["memory_ai"]["choice"]["provider_id"] = json!("desk");
    assert!(s.c.call(SET, another).await.is_err());
    for actor in [
        Actor::Person { device_id: "tablet".into(), role: Role::Member },
        Actor::Agent { agent_id: s.agent.clone(), run_id: "run_test".into() },
    ] {
        let c = s.c.clone().with_actor(actor);
        assert!(c.call(SET, input.clone()).await.is_err());
        assert!(c.call(GET, json!({"memory_ai":separate()})).await.is_err());
    }
    let elsewhere = testkit::owner(&s.k);
    assert!(elsewhere.call(SET, input.clone()).await.is_err());
    s.ok(SET, input).await;
    assert!(elsewhere.call(GET, json!({})).await.unwrap()["memory_ai"]["choice"].is_null());

    // One AI for every agent rules out a different one here.
    let rule = json!({"provider_id":"desk","model":MODEL});
    s.ok("agents.require_ai", json!({"previous":null,"choice":rule})).await;
    let shown = look(separate()).await;
    assert!(shown["memory_ai"]["selection"].is_null());
    assert_eq!(shown["memory_ai"]["needs_consent"], true);
    only_connection_check(&s.other);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_permission_stops_the_review_and_no_other_ai_takes_over() {
    for change in ["revoked", "allowed again", "disconnected", "one AI for all", "turned off"] {
        let s = shop(Duration::ZERO).await;
        s.work_here(true).await;
        s.ok(SET, s.consent(Some(separate())).await).await;
        s.say(&s.chat().await).await;
        match change {
            "revoked" => s.work_here(false).await,
            "allowed again" => {
                s.work_here(false).await;
                s.work_here(true).await;
            }
            "disconnected" => {
                s.ok("providers.disconnect", json!({"id":"studio"})).await;
            }
            "one AI for all" => {
                let rule = json!({"provider_id":"desk","model":MODEL});
                s.ok("agents.require_ai", json!({"previous":null,"choice":rule})).await;
            }
            _ => {
                let old = s.ok(GET, json!({})).await;
                s.ok(SET, json!({"previous":old["revision"]})).await;
            }
        }
        s.quiet().await;
        assert_eq!((reviews(&s.own), reviews(&s.other), s.learned()), (0, 0, 0), "{change}");
        let status = s.ok(GET, json!({})).await;
        assert_eq!(status["memory_ai"]["needs_consent"], change != "turned off", "{change}");
        assert_eq!(status["counted_micros"], 0, "{change}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_saved_when_permission_or_the_chat_goes_during_the_review() {
    for change in ["revoked", "allowed again", "chat deleted", "turned off"] {
        let s = shop(Duration::from_millis(800)).await;
        s.work_here(true).await;
        s.ok(SET, s.consent(Some(separate())).await).await;
        let chat = s.chat().await;
        s.say(&chat).await;
        assert_eq!(s.waiting(), 1);
        s.k.clock().advance(10 * MINUTE);
        eventually("the review to begin", || reviews(&s.other) == 1).await;
        match change {
            "revoked" => s.work_here(false).await,
            "allowed again" => {
                s.work_here(false).await;
                s.work_here(true).await;
            }
            "chat deleted" => {
                s.ok("conversations.remove", json!({"id":chat})).await;
            }
            _ => {
                let old = s.ok(GET, json!({})).await;
                s.ok(SET, json!({"previous":old["revision"]})).await;
            }
        }
        eventually("the review job to end", || s.waiting() == 0).await;
        assert_eq!((reviews(&s.own), reviews(&s.other), s.learned()), (0, 1, 0), "{change}");
    }
}

const PRICES: &[(&str, u64)] = &[
    ("not-listed", 1),
    ("executes", 2),
    ("session", 3),
    ("tiny-b", 2_000),
    ("tiny-a", 2_000),
    ("mid", 5_000),
];

impl Shop {
    async fn scope(&self, account: &str) -> Value {
        self.ok(GET, json!({"agent_id":self.agent,"memory_ai":{"provider_id":account},"lower_cost":true}))
            .await
    }
    async fn automatic(&self, account: &str) -> Value {
        let shown = self.scope(account).await;
        let mut save = self.consent(None).await;
        save["enable"]["memory_ai"] = json!({"choice":{"provider_id":account},"lower_cost":true,
            "seen":shown["memory_ai"]["selection"]["seen"]});
        save
    }
    async fn preview(&self, chat: &str) -> Value {
        self.ok("skills.review_status", json!({"id":chat})).await
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn cheapest_listed_tool_free_model_in_the_named_scope_reviews_after_idle_and_before_clear() {
    let s = shop(Duration::ZERO).await;
    s.other.review_prices(PRICES);
    assert!(s.scope("studio").await["memory_ai"]["selection"].is_null());
    s.work_here(true).await;
    let saved = s.ok(SET, s.automatic("studio").await).await;
    let selected = &saved["memory_ai"]["selection"];
    assert_eq!(selected["provider"], "Studio account");
    assert_eq!(selected["model"], "tiny-a");
    assert_eq!(
        selected["comparison"],
        json!({"provider_id":"studio","input_bytes":16000,
        "agent_micros":10000,"review_micros":2000})
    );
    assert_eq!(saved["memory_ai"]["lower_cost"], true);

    let chat = s.chat().await;
    s.say(&chat).await;
    let preview = s.preview(&chat).await;
    assert_eq!(preview["before_clear"]["selection"], *selected);
    only_connection_check(&s.other);
    s.quiet().await;
    assert_eq!((reviews(&s.own), reviews(&s.other), s.learned()), (0, 1, 1));
    let seen = s.other.last().unwrap();
    assert_eq!(seen.model.as_deref(), Some("tiny-a"));
    assert!(seen.tools.is_empty() && !seen.own_tools && !seen.network && !seen.had_mcp);
    assert!(seen.history.is_empty() && seen.session.is_none());

    let chat = s.chat().await;
    s.say(&chat).await;
    let preview = s.preview(&chat).await;
    assert_eq!(preview["provider_id"], "desk");
    let key = &preview["before_clear"]["key"];
    assert_ne!(key, &preview["key"]);
    for wrong in [json!({"id":chat,"key":key}), json!({"id":chat,"key":preview["key"],"lower_cost":true})] {
        assert!(s.c.call("skills.review_chat", wrong).await.is_err());
    }
    s.ok("skills.review_chat", json!({"id":chat,"key":key,"lower_cost":true})).await;
    eventually("explicit review", || s.waiting() == 0).await;
    assert!(s.preview(&chat).await["reviewed_at"].is_number());
    assert_eq!(s.other.last().unwrap().model.as_deref(), Some("tiny-a"));
    assert_eq!(s.ok(GET, json!({})).await["counted_micros"], 100);
    s.ok("conversations.clear", json!({"id":chat})).await;
    assert!(s.learned() > 0);

    let skip = s.chat().await;
    s.say(&skip).await;
    assert!(s.preview(&skip).await["before_clear"]["key"].is_string());
    s.ok("conversations.clear", json!({"id":skip})).await;
    s.quiet().await;
    assert_eq!((reviews(&s.own), reviews(&s.other)), (0, 2));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_default_no_unknown_price_no_equal_price_and_no_switch_to_a_cheaper_account() {
    let s = shop(Duration::ZERO).await;
    s.other.review_prices(PRICES);
    s.work_here(true).await;
    for prices in [vec![], vec![("mid", 10_000)], vec![("mid", 12_000), ("session", 1), ("executes", 2)]] {
        let mut own = vec![(MODEL, 10_000)];
        own.extend(prices);
        s.own.review_prices(&own);
        assert!(s.scope("desk").await["memory_ai"]["selection"].is_null());
    }
    for bad in [
        json!({}),
        json!({"provider_id":"studio","model":"tiny-a"}),
        json!({"provider_id":"studio","effort":"low"}),
    ] {
        let shown = s.ok(GET, json!({"agent_id":s.agent,"memory_ai":bad,"lower_cost":true})).await;
        assert!(shown["memory_ai"]["selection"].is_null());
    }
    s.own.review_prices(&[]);
    assert!(s.scope("studio").await["memory_ai"]["selection"].is_null());
    s.own.review_prices(&[(MODEL, 10_000), ("mid", 5_000)]);
    s.ok(SET, s.automatic("desk").await).await;
    s.say(&s.chat().await).await;
    s.quiet().await;
    assert_eq!(s.own.last().unwrap().model.as_deref(), Some("mid"));
    assert_eq!(s.learned(), 1);
    only_connection_check(&s.other);
}

#[tokio::test(flavor = "multi_thread")]
async fn stale_prices_permissions_and_budget_never_route_private_replies_elsewhere() {
    for change in ["new winner", "new price", "unknown", "regrant", "off", "reserve", "cap", "capability"] {
        let s = shop(Duration::ZERO).await;
        s.other.review_prices(PRICES);
        s.work_here(true).await;
        let mut input = s.automatic("studio").await;
        if change == "reserve" {
            input["enable"]["reserve_percent"] = json!(1);
        }
        if change == "cap" {
            s.own.review_prices(&[(MODEL, 30_000)]);
            s.other.review_prices(&[("mid", 15_000)]);
            input = s.automatic("studio").await;
            input["enable"]["daily_limit"]["minor"] = json!(1);
        }
        let saved = s.ok(SET, input.clone()).await;
        let chat = s.chat().await;
        s.say(&chat).await;
        let key = s.preview(&chat).await["before_clear"]["key"].clone();
        assert!(key.is_string(), "{change}");
        match change {
            "new winner" => s.other.review_prices(&[("mid", 1_000)]),
            "new price" => s.other.review_prices(&[("tiny-a", 3_000)]),
            "unknown" => s.other.review_prices(&[]),
            "regrant" => {
                s.work_here(false).await;
                s.work_here(true).await;
            }
            "off" => {
                s.ok(SET, json!({"previous":saved["revision"]})).await;
            }
            "capability" => {
                s.other.can(Capabilities { sessions: true, ..s.other.capabilities() });
            }
            _ => {}
        }
        if !matches!(change, "reserve" | "cap") {
            assert!(
                s.c.call("skills.review_chat", json!({"id":chat,"key":key,"lower_cost":true})).await.is_err()
            );
            if change != "off" {
                input["previous"] = saved["revision"].clone();
                assert!(s.c.call(SET, input).await.is_err());
                assert_eq!(s.ok(GET, json!({})).await["memory_ai"]["needs_consent"], true);
                assert!(s.preview(&chat).await["before_clear"]["key"].is_null());
            }
        }
        s.quiet().await;
        assert_eq!((reviews(&s.own), s.learned()), (0, 0), "{change}");
        only_connection_check(&s.other);
        assert_eq!(s.ok(GET, json!({})).await["counted_micros"], 0);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_skipped_batch_can_resume_with_fresh_consent_but_in_flight_revocation_discards_the_answer() {
    let s = shop(Duration::from_millis(800)).await;
    s.work_here(true).await;
    s.other.review_prices(PRICES);
    let mut input = s.automatic("studio").await;
    input["enable"]["reserve_percent"] = json!(10);
    s.ok(SET, input).await;
    let chat = s.chat().await;
    s.say(&chat).await;
    s.quiet().await;
    only_connection_check(&s.other);
    assert_eq!(s.preview(&chat).await["replies"], 1);

    s.ok(SET, s.automatic("studio").await).await;
    let key = s.preview(&chat).await["before_clear"]["key"].clone();
    s.ok("skills.review_chat", json!({"id":chat,"key":key,"lower_cost":true})).await;
    eventually("lower-cost review", || reviews(&s.other) == 1).await;
    s.work_here(false).await;
    eventually("revoked review ends", || s.waiting() == 0).await;
    assert_eq!(s.learned(), 0);
    assert_eq!(s.ok(GET, json!({})).await["counted_micros"], 50);
    let preview = s.preview(&chat).await;
    assert!(preview["reviewed_at"].is_null() && preview["before_clear"]["key"].is_null());
    // The chat's separate manual action keeps using the source account.
    s.ok("skills.review_chat", json!({"id":chat,"key":preview["key"]})).await;
    eventually("manual review ends", || s.waiting() == 0).await;
    assert_eq!((reviews(&s.own), reviews(&s.other), s.learned()), (1, 1, 1));
}
