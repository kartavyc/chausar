//! Finding, connecting, choosing and counting providers, through the same operations the screens use.

mod support;

use async_trait::async_trait;
use chausar_kernel::testkit::{START, agent, eventually, first_workspace, kernel, open, owner, temp_home};
use chausar_kernel::{
    Actor, Clock, Code, Error, JobCtx, JobHandler, Kernel, Module, NewJob, Outcome, Result, Setup,
};
use chausar_kernel::{HOUR, machine::describe};
use chausar_providers::backend::*;
use chausar_providers::manage::{ProviderKind, ProviderMachine, Providers};
use chausar_providers::models::Kind;
use chausar_providers::runtime::Usage;
use chausar_providers::testkit::{Account, Scripted, answer, fail};
use chausar_providers::{Choice, ProviderHub, RunUsage};
use serde_json::{Value, json};
use std::sync::Arc;
use support::api::{KEY, Say, Server, says, speak};
use support::desk::{one, op, settled};

fn found(f: Found) -> Health {
    let mut h = Health::new(f);
    h.account = matches!(f, Found::Proven).then(|| "jo@example.com".into());
    match f {
        Found::Unproven => h.because("Not tried yet.", Fix::new(FixKind::Test, "Test it")),
        Found::NeedsSignIn => h.because("Not signed in.", Fix::new(FixKind::SignIn, "Sign in")),
        _ => h,
    }
}
/// Providers named a, b, c, ... with these accounts.
async fn with(all: &[&Arc<Account>]) -> Kernel {
    let k = kernel(vec![Box::new(module(all)), Box::new(Waits)]).await;
    for a in all {
        eventually("the first look", || a.glances() > 0).await;
    }
    settled(&k).await;
    k
}
fn module(all: &[&Arc<Account>]) -> Providers {
    const NAMES: [(&str, &str); 3] = [("a", "Acme"), ("b", "Bright"), ("c", "Coda")];
    let kind = ProviderKind::Program;
    Providers::only(
        all.iter()
            .zip(NAMES)
            .map(|(a, (id, name))| (id, name, kind, (*a).clone() as Arc<dyn Backend>))
            .collect(),
    )
}
fn hub(k: &Kernel) -> Arc<ProviderHub> {
    k.ext::<ProviderHub>().unwrap()
}
fn any() -> Choice {
    Choice::default()
}
fn with_id(id: &str) -> Choice {
    Choice { provider_id: Some(id.into()), ..any() }
}
fn refused(r: Result<chausar_providers::Resolved>) -> Error {
    match r {
        Ok(r) => panic!("{} should not be used", r.provider_id),
        Err(e) => e,
    }
}
/// A job that waits for a provider, as a parked run does.
struct Waits;
#[async_trait]
impl Module for Waits {
    fn name(&self) -> &'static str {
        "waits"
    }
    fn register(&self, s: &mut Setup) {
        s.job("waits", Waits);
    }
}
#[async_trait]
impl JobHandler for Waits {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let key = job.job.payload["key"].as_str().unwrap().to_string();
        let waited: bool = job.read(|c| {
            let sql = "SELECT COUNT(*)>0 FROM transitions WHERE entity_id=? AND event='wake'";
            Ok(c.query_row(sql, [&job.job.id], |r| r.get(0))?)
        })?;
        if waited { Outcome::done() } else { Ok(Outcome::Wait { key, until: None }) }
    }
}
fn job_state(k: &Kernel, id: &str) -> String {
    k.db().read(|c| Ok(c.query_row("SELECT state FROM jobs WHERE id=?", [id], |r| r.get(0))?)).unwrap()
}
async fn wait_for(k: &Kernel, key: &str) -> String {
    let id = k
        .db()
        .write(|tx| tx.enqueue(NewJob::new(&first_workspace_in(tx), "waits", json!({ "key": key }))))
        .unwrap();
    eventually("the job to wait", || job_state(k, &id) == "waiting").await;
    id
}
fn first_workspace_in(tx: &chausar_kernel::Tx) -> String {
    tx.query_row("SELECT id FROM workspaces LIMIT 1", [], |r| r.get(0)).unwrap()
}

#[test]
fn the_machine_is_sound() {
    assert_eq!(describe::<ProviderMachine>().audit(), Vec::<String>::new());
}

#[tokio::test]
async fn ready_is_only_said_with_proof() {
    let a = Account::new(Scripted::new([fail(Code::Unavailable, "Out of order.")]), found(Found::Unproven));
    let k = with(&[&a]).await;
    assert_eq!(one(&k, "a").await["state"], "off");
    assert_eq!((a.checks(), a.glances()), (0, 1), "nothing was started");

    // Connecting tries it once, because nothing else can show that it works.
    let p = op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!((&p["state"], &p["reason"]), (&json!("unhealthy"), &json!("Out of order.")));
    assert_eq!((&p["fix"]["kind"], &p["answered_at"]), (&json!("test"), &Value::Null));
    assert_eq!(p["connected"], true);
    assert!(p["fix"]["label"].is_string());

    let t = op(&k, "providers.test", json!({ "id": "a" })).await.unwrap();
    assert_eq!(t["ok"], false, "the script has nothing to say");
    assert!(t["message"].as_str().unwrap().len() > 10);
    assert_ne!(t["provider"]["state"], "ready");
    k.shutdown().await;
}

#[tokio::test]
async fn a_test_message_proves_it_and_is_counted() {
    let brain = Scripted::new([answer("ready")]);
    brain.uses(Usage { input_tokens: 12, output_tokens: 1, ..Usage::default() });
    let a = Account::new(brain.clone(), found(Found::Unproven));
    let k = with(&[&a]).await;
    let nowhere = k.ctx(Actor::Owner, None); // no workspace chosen yet, as at the first start
    let p = nowhere.call("providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!((&p["state"], &p["reason"], &p["fix"]), (&json!("ready"), &Value::Null, &Value::Null));
    assert_eq!(p["answered_at"], START);
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!(brain.seen().len(), 1, "it has answered, so it is not asked again");
    let seen = brain.last().unwrap();
    assert!(seen.tools.is_empty() && !seen.network && seen.system.is_empty());
    assert_eq!(std::fs::read_dir(k.home().dir("tmp").unwrap()).unwrap().count(), 0);
    let rows = op(&k, "usage.summary", json!({ "from": START - HOUR, "to": START + HOUR, "by": "provider" }));
    let rows = rows.await.unwrap();
    assert_eq!(
        (&rows[0]["key"], &rows[0]["label"], &rows[0]["tokens_in"]),
        (&json!("a"), &json!("Acme"), &json!(12))
    );
    k.shutdown().await;
}

#[tokio::test]
async fn nothing_goes_to_a_provider_the_owner_did_not_connect() {
    let (a, b) = (
        Account::new(Scripted::echo(), found(Found::Proven)),
        Account::new(Scripted::echo(), found(Found::Proven)),
    );
    let k = with(&[&a, &b]).await;
    op(&k, "providers.detect", json!({})).await.unwrap();
    assert_eq!(one(&k, "a").await["state"], "off", "being signed in is not being in use");
    let e = refused(hub(&k).resolve(&k, &first_workspace(&k), &any()));
    assert_eq!(e.code, Code::Missing);
    assert!(e.recovery.unwrap().contains("Connect it in Settings"), "it says what would work");
    let e = refused(hub(&k).resolve(&k, &first_workspace(&k), &with_id("a")));
    assert_eq!((e.code, e.data.unwrap()["provider"].as_str()), (Code::Missing, Some("a")));

    // One connected provider needs no choosing. A second one does not change that choice silently.
    op(&k, "providers.connect", json!({ "id": "b" })).await.unwrap();
    assert_eq!(hub(&k).resolve(&k, &first_workspace(&k), &any()).unwrap().provider_id, "b");
    assert_eq!(one(&k, "b").await["default"], true);
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!(refused(hub(&k).resolve(&k, &first_workspace(&k), &any())).code, Code::Missing);

    op(&k, "providers.set_default", json!({ "id": "a", "effort": "high" })).await.unwrap();
    let r = hub(&k).resolve(&k, &first_workspace(&k), &any()).unwrap();
    assert_eq!((r.provider_id.as_str(), r.effort.is_some()), ("a", true));
    let r = hub(&k).resolve(&k, &first_workspace(&k), &with_id("b")).unwrap();
    assert_eq!((r.provider_id.as_str(), r.effort), ("b", None), "the default's settings are its own");
    k.shutdown().await;
}

#[tokio::test]
async fn waiting_work_goes_on_when_the_owner_signed_in() {
    let brain = Scripted::echo();
    let a = Account::new(brain.clone(), found(Found::Proven));
    let k = with(&[&a]).await;
    let nobody = wait_for(&k, "provider:default").await;
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    eventually("work that waited for any provider", || job_state(&k, &nobody) == "done").await;

    let signed_out =
        Error::new(Code::AuthRequired, "Acme needs you to sign in.").data(json!({ "provider": "a" }));
    hub(&k).report(&k, "a", Some(&signed_out)).unwrap();
    let p = one(&k, "a").await;
    assert_eq!((&p["state"], &p["fix"]["kind"]), (&json!("needs_sign_in"), &json!("sign_in")));
    assert_eq!(refused(hub(&k).resolve(&k, &first_workspace(&k), &any())).code, Code::AuthRequired);
    let job = wait_for(&k, "provider:a").await;

    let next = op(&k, "providers.sign_in", json!({ "id": "a" })).await.unwrap();
    assert_eq!(next["step"], "open_url");
    assert_eq!(job_state(&k, &job), "waiting");
    a.tells(); // the browser came back
    eventually("the parked run", || job_state(&k, &job) == "done").await;
    assert_eq!(one(&k, "a").await["state"], "ready");
    assert_eq!(brain.seen().len(), 1, "the same account has answered before");

    // Someone else signs in: what the other account could do says nothing about this one.
    hub(&k).report(&k, "a", Some(&signed_out)).unwrap();
    let job = wait_for(&k, "provider:a").await;
    op(&k, "providers.sign_in", json!({ "id": "a" })).await.unwrap();
    let mut other = found(Found::Proven);
    other.account = Some("sam@example.com".into());
    a.becomes(other);
    a.tells();
    eventually("the parked run", || job_state(&k, &job) == "done").await;
    assert_eq!(brain.seen().len(), 2, "so it was asked once");
    a.tells();
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    assert_eq!((brain.seen().len(), &one(&k, "a").await["state"]), (2, &json!("ready")));
    k.shutdown().await;
}

#[tokio::test]
async fn fallback_is_off_until_the_owner_fills_it() {
    use chausar_providers::{
        runtime::{Effort, Runtime},
        testkit::MODEL,
    };

    let mut health = found(Found::Proven);
    health.models = Scripted::echo().models().await.unwrap();
    let all: Vec<_> = (0..3).map(|_| Account::new(Scripted::echo(), health.clone())).collect();
    let k = with(&[&all[0], &all[1], &all[2]]).await;
    for id in ["a", "b"] {
        op(&k, "providers.connect", json!({ "id": id })).await.unwrap();
    }
    op(&k, "providers.set_default", json!({ "id": "a" })).await.unwrap();
    let down = Error::unavailable("Acme is down.");
    let next = |tried: &[&str], e: &Error| {
        let tried: Vec<_> = tried.iter().map(|t| t.to_string()).collect();
        hub(&k).fallback(&k, &first_workspace(&k), &tried, e).unwrap().map(|r| r.provider_id)
    };
    assert_eq!(next(&["a"], &down), None);

    op(&k, "providers.detect", json!({})).await.unwrap();
    let e = op(&k, "providers.set_fallback", json!({ "providers": [{ "id": "c" }] })).await.unwrap_err();
    assert_eq!(e.code, Code::Missing, "ready, but the owner never connected it");
    op(&k, "providers.connect", json!({ "id": "c" })).await.unwrap();
    let e = op(&k, "providers.set_fallback", json!({ "providers": [{ "id": "c" }, { "id": "c" }] })).await;
    assert_eq!(e.unwrap_err().code, Code::InvalidInput);
    let c = op(&k, "providers.set_fallback", json!({ "providers": [{ "id": "c" }, { "id": "b" }] }))
        .await
        .unwrap();
    assert_eq!((&c["default"]["provider_id"], c["fallback"].as_array().unwrap().len()), (&json!("a"), 2));
    let stale = op(&k, "providers.set_fallback", json!({"providers":[], "previous":[]})).await;
    assert_eq!(stale.unwrap_err().code, Code::Conflict);
    assert_eq!(next(&["a"], &Error::new(Code::BudgetExceeded, "Limit reached.")), None);
    assert_eq!(next(&["a"], &down).as_deref(), Some("c"));
    assert_eq!(next(&["a", "c"], &down).as_deref(), Some("b"));
    assert_eq!(next(&["a"], &Error::invalid("Too long.")), None, "another provider would say the same");

    // The owner can make a listed backup the usual AI, while an agent keeps a different primary.
    // A backup saved with no model or effort must resolve like the same account picked normally.
    op(&k, "providers.set_default", json!({"id":"c", "model":MODEL, "effort":"high"})).await.unwrap();
    let ws = first_workspace(&k);
    let backup = hub(&k).fallback(&k, &ws, &["a".into()], &down).unwrap().unwrap();
    assert_eq!(backup.provider_id, "c");
    assert_eq!(backup.model.as_deref(), Some(MODEL));
    assert_eq!(backup.effort, Some(Effort::High));
    let mut reduced = health.clone();
    reduced.models[0].efforts = vec![Effort::Low];
    all[2].becomes(reduced);
    op(&k, "providers.detect", json!({"id":"c"})).await.unwrap();
    assert_eq!(one(&k, "c").await["state"], "ready");
    assert_eq!(next(&["a"], &down).as_deref(), Some("b"), "inherited thinking level disappeared");
    all[2].becomes(health.clone());
    op(&k, "providers.detect", json!({"id":"c"})).await.unwrap();
    assert_eq!(next(&["a"], &down).as_deref(), Some("c"));

    hub(&k).report(&k, "c", Some(&Error::unavailable("Coda is down."))).unwrap();
    assert_eq!(next(&["a"], &down).as_deref(), Some("b"));

    op(&k, "providers.disconnect", json!({ "id": "b" })).await.unwrap();
    assert_eq!(next(&["a"], &down), None);
    op(&k, "providers.set_fallback", json!({ "providers": [] })).await.unwrap();
    k.shutdown().await;
}

#[tokio::test]
async fn switched_off_stays_off() {
    let a = Account::new(Scripted::echo(), found(Found::Proven));
    let k = with(&[&a]).await;
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    let p = op(&k, "providers.disconnect", json!({ "id": "a" })).await.unwrap();
    assert_eq!((&p["state"], &p["connected"], &p["account"]), (&json!("off"), &json!(false), &Value::Null));
    assert_eq!(p["answered_at"], Value::Null);
    let checks = a.checks();
    op(&k, "providers.detect", json!({})).await.unwrap();
    hub(&k).report(&k, "a", None).unwrap(); // a turn that was still on its way
    assert_eq!((a.checks(), &one(&k, "a").await["state"]), (checks, &json!("off")));
    assert_eq!(refused(hub(&k).resolve(&k, &first_workspace(&k), &any())).code, Code::Missing);
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!(one(&k, "a").await["state"], "ready");
    k.shutdown().await;
}

#[tokio::test]
async fn agents_see_what_they_may_use_and_change_nothing() {
    let a = Account::new(Scripted::echo(), found(Found::Proven));
    let k = with(&[&a]).await;
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!(one(&k, "a").await["account"], "jo@example.com");
    let seen = agent(&k, "agent_1").call("providers.list", json!({})).await.unwrap();
    assert_eq!((&seen[0]["state"], &seen[0]["account"]), (&json!("ready"), &Value::Null));
    for (name, input) in [
        ("providers.connect", json!({ "id": "a" })),
        ("providers.set_default", json!({ "id": "a" })),
        ("providers.set_fallback", json!({ "providers": [{ "id": "a" }] })),
        ("providers.add", json!({ "name": "Mine", "base_url": "https://example.com/v1" })),
        ("providers.test", json!({ "id": "a" })),
    ] {
        let e = agent(&k, "agent_1").call(name, input).await.unwrap_err();
        assert!(matches!(e.code, Code::Denied | Code::NotFound), "{name}: {e:?}");
    }
    k.shutdown().await;
}

fn list_of_models(s: &Server, status: u16) {
    let models = json!({ "data": [{ "id": "house-model", "object": "model" }] });
    s.clone().page(
        "/models",
        status,
        if status == 200 { models } else { json!({ "error": { "message": "no" } }) },
    );
}
fn database(k: &Kernel) -> String {
    let mut all = String::new();
    for f in std::fs::read_dir(k.home().root()).unwrap().flatten().filter(|f| f.path().is_file()) {
        all += &String::from_utf8_lossy(&std::fs::read(f.path()).unwrap());
    }
    all
}

#[tokio::test]
async fn a_server_of_the_owners_own() {
    let ready = || Say::Stream(speak(Kind::OpenRouter, &says("ready")));
    let s = Server::start(vec![]).await.always(ready());
    let elsewhere = Server::start(vec![]).await.always(ready());
    list_of_models(&s, 401);
    let home = temp_home();
    let k = open(home.clone(), Clock::manual(START), vec![Box::new(module(&[]))]);
    k.start().await.unwrap();
    let mine = || json!({ "name": "House", "base_url": s.url, "key": KEY });
    let e = op(&k, "providers.add", mine()).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired);
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]), "half added helps nobody");

    list_of_models(&s, 200);
    let p = op(&k, "providers.add", mine()).await.unwrap();
    let id = p["id"].as_str().unwrap().to_string();
    assert_eq!(
        (&p["state"], &p["custom"], &p["models"][0]["id"]),
        (&json!("unhealthy"), &json!(true), &json!("house-model"))
    );
    assert_eq!(s.count(), 0);
    assert_eq!(op(&k, "providers.test", json!({"id":id,"model":"house-model"})).await.unwrap()["ok"], true);
    assert!(!p.to_string().contains(KEY) && !database(&k).contains(KEY), "the key is nowhere to be read");

    assert!(database(&k).contains("House"), "and this would have found it");

    // A wrong new key changes nothing.
    list_of_models(&s, 401);
    let e = op(&k, "providers.connect", json!({ "id": id, "key": "another-key" })).await.unwrap_err();
    assert!(e.message.contains("did not accept this key"));
    list_of_models(&s, 200);
    assert_eq!(one(&k, &id).await["state"], "ready");
    for bad in ["two words", "line\nbreak"] {
        assert!(op(&k, "providers.connect", json!({ "id": id, "key": bad })).await.is_err());
    }

    // After a restart the key is still there, and used.
    k.shutdown().await;
    let k = open(home, Clock::manual(START + HOUR), vec![Box::new(module(&[]))]);
    k.start().await.unwrap();
    let before = s.asked.lock().unwrap().len();
    op(&k, "providers.detect", json!({ "id": id })).await.unwrap();
    let asked = s.asked.lock().unwrap().clone();
    assert!(asked.len() > before && asked.iter().all(|a| a.headers["authorization"].starts_with("Bearer ")));
    assert_eq!(asked.last().unwrap().headers["authorization"], format!("Bearer {KEY}"));

    // The key does not follow to another address.
    list_of_models(&elsewhere, 200);
    op(&k, "providers.connect", json!({ "id": id, "base_url": elsewhere.url })).await.unwrap();
    op(&k, "providers.detect", json!({ "id": id })).await.unwrap();
    assert!(elsewhere.asked.lock().unwrap().iter().all(|a| !a.headers.contains_key("authorization")));
    assert_eq!((s.count(), elsewhere.count()), (1, 0), "the replacement has only been checked");

    op(&k, "providers.remove", json!({ "id": id })).await.unwrap();
    let left: i64 =
        k.db().read(|c| Ok(c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get(0))?)).unwrap();
    assert_eq!((left, op(&k, "providers.list", json!({})).await.unwrap()), (0, json!([])));
    k.shutdown().await;
}

#[tokio::test]
async fn a_standard_service_with_a_key() {
    let s = Server::start(vec![]).await.always(Say::Stream(speak(Kind::OpenAi, &says("ready"))));
    s.clone().page(
        "/models",
        200,
        json!({ "data": [{ "id": "gpt-6.2-sol", "object": "model", "created": 3 }] }),
    );
    let k = kernel(vec![Box::new(Providers::known(&["openai"]))]).await;
    settled(&k).await;
    let p = one(&k, "openai").await;
    assert_eq!((&p["state"], &p["fix"]["kind"]), (&json!("needs_sign_in"), &json!("enter_key")));
    assert_eq!(op(&k, "providers.sign_in", json!({ "id": "openai" })).await.unwrap()["step"], "key");
    let e = op(&k, "providers.connect", json!({ "id": "openai" })).await.unwrap_err();
    assert!(e.recovery.unwrap().contains("platform.openai.com"));
    assert_eq!(one(&k, "openai").await["connected"], false);
    assert!(op(&k, "providers.remove", json!({ "id": "openai" })).await.is_err(), "it comes with Chausar");

    let p =
        op(&k, "providers.connect", json!({ "id": "openai", "key": KEY, "base_url": s.url })).await.unwrap();
    assert_eq!((&p["state"], &p["default"]), (&json!("ready"), &json!(true)));
    let e = op(&k, "providers.set_default", json!({ "id": "openai", "model": "made-up" })).await.unwrap_err();
    assert!(e.message.contains("made-up"));
    op(&k, "providers.set_default", json!({ "id": "openai", "model": "gpt-6.2-sol" })).await.unwrap();
    let t = op(&k, "providers.test", json!({ "id": "openai" })).await.unwrap();
    assert_eq!(t["ok"], true, "{t}");
    assert_eq!(
        hub(&k).resolve(&k, &first_workspace(&k), &any()).unwrap().model.as_deref(),
        Some("gpt-6.2-sol")
    );
    k.shutdown().await;
}

#[tokio::test]
async fn usage_is_added_up_by_code() {
    let a = Account::new(Scripted::echo(), found(Found::Proven));
    let k = with(&[&a]).await;
    let home = first_workspace(&k);
    let shop =
        op(&k, "workspaces.create", json!({ "name": "Shop", "kind": "business" })).await.unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();
    let zone = |id: &str, z: &str| {
        k.db().write(|tx| Ok(tx.execute("UPDATE workspaces SET timezone=? WHERE id=?", [z, id])?)).unwrap();
    };
    zone(&home, "America/New_York");
    zone(&shop, "America/New_York");
    let add =
        |run: &str, turn: u32, ws: &str, agent: &str, model: &str, tokens: (u64, u64), cost: Option<u64>| {
            let usage = Usage {
                input_tokens: tokens.0,
                cached_tokens: tokens.0 / 2,
                output_tokens: tokens.1,
                cost_micros: cost,
                ..Usage::default()
            };
            let u = RunUsage {
                workspace_id: ws.into(),
                run_id: run.into(),
                turn: turn as _,
                agent_id: Some(agent.into()),
                provider_id: "a".into(),
                model: Some(model.into()),
                usage,
            };
            hub(&k).record(&k, u).unwrap();
        };
    add("r1", 1, &home, "ana", "big", (999, 999), Some(999));
    add("r1", 1, &home, "ana", "big", (1000, 100), Some(5000)); // the same turn, told again
    add("r1", 2, &home, "ana", "big", (2000, 200), None); // covered by a plan
    k.clock().advance(HOUR); // 00:30 in New York, the next day
    add("r2", 1, &home, "bo", "small", (10, 1), Some(7));
    add("r3", 1, &shop, "cy", "small", (0, 0), None); // the program does not count

    let sum = |by: &str, c: chausar_kernel::Ctx| {
        let input = json!({ "from": START - HOUR, "to": START + 24 * HOUR, "by": by });
        async move { c.call("usage.summary", input).await.unwrap() }
    };
    let r = sum("agent", owner(&k)).await;
    assert_eq!(r.as_array().unwrap().len(), 3);
    assert_eq!(
        r[0],
        json!({ "key": "ana", "label": null, "tokens_in": 3000, "tokens_cached": 1500, "tokens_out": 300, "cost_micros": 5000,
            "turns_without_cost": 1, "turns_without_tokens": 0, "turns": 2, "runs": 1 })
    );
    let cy = r.as_array().unwrap().iter().find(|r| r["key"] == "cy").unwrap();
    assert_eq!(
        (&cy["cost_micros"], &cy["turns_without_tokens"]),
        (&Value::Null, &json!(1)),
        "unknown is not zero"
    );
    for by in ["day", "workspace", "provider", "model", "agent"] {
        let result = owner(&k)
            .call(
                "usage.summary",
                json!({
                  "from": START-HOUR,"to":START+24*HOUR,"by":by,
                  "workspace_id":home,"agent_id":"ana","model":"big","provider_id":"a"
                }),
            )
            .await
            .unwrap();
        assert_eq!(result.as_array().unwrap().len(), 1);
        assert_eq!(result[0]["cost_micros"], 5000);
        assert_eq!(result[0]["turns_without_cost"], 1);
        assert_eq!(result[0]["runs"], 1);
        assert_eq!(result[0]["turns"], 2);
        for (field, value) in [
            ("agent_id", "cy"),
            ("provider_id", "other"),
            ("model", "small"),
            ("workspace_id", shop.as_str()),
        ] {
            let mut f = json!({"from": START-HOUR,"to": START+24*HOUR, "by":by,"workspace_id":home,"model":"big","agent_id":"ana","provider_id":"a"});
            f[field] = json!(value);
            assert_eq!(owner(&k).call("usage.summary", f).await.unwrap(), json!([]));
        }
    }
    let r = sum("day", owner(&k)).await;
    let days: Vec<_> = r
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["key"].as_str().unwrap(), r["runs"].as_i64().unwrap()))
        .collect();
    assert_eq!(days, [("2026-01-04", 1), ("2026-01-05", 2)]);
    let r = sum("workspace", owner(&k)).await;
    assert!(r.as_array().unwrap().iter().any(|r| r["label"] == "Shop"));
    let r = sum("workspace", agent(&k, "ana")).await;
    assert_eq!(r.as_array().unwrap().len(), 1, "an agent sees its own workspace");
    let r = sum("model", k.ctx(Actor::Owner, Some(&shop))).await;
    assert_eq!(r.as_array().unwrap().len(), 2);
    k.shutdown().await;
}

#[tokio::test]
async fn a_program_that_is_signed_out_says_so() {
    let gone = [fail(Code::AuthRequired, "401"), fail(Code::AuthRequired, "401")];
    let a = Account::new(Scripted::new(gone), found(Found::Unproven));
    let k = with(&[&a]).await;
    let p = op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    assert_eq!((&p["state"], &p["fix"]["kind"]), (&json!("needs_sign_in"), &json!("sign_in")));
    assert_eq!(p["reason"], "Acme is signed out, or its sign-in has expired.");
    k.shutdown().await;
}

#[tokio::test]
async fn one_that_cannot_be_controlled_works_for_a_business_only_when_the_owner_says_so() {
    let a = Account::beyond(Scripted::echo(), found(Found::Proven), Some("Acme has tools of its own."), None);
    let b = Account::new(Scripted::echo(), found(Found::Proven));
    let k = with(&[&a, &b]).await;
    for id in ["a", "b"] {
        op(&k, "providers.connect", json!({ "id": id })).await.unwrap();
    }
    let new = async |name: &str| {
        let w = op(&k, "workspaces.create", json!({ "name": name, "kind": "business" })).await.unwrap();
        w["id"].as_str().unwrap().to_string()
    };
    let (mill, shop) = (new("Mill").await, new("Shop").await);
    let resolve = |w: &str, id: &str| hub(&k).resolve(&k, w, &with_id(id));
    let home = k.db().read(|c| {
        Ok(c.query_row("SELECT id FROM workspaces WHERE kind='personal'", [], |r| r.get::<_, String>(0)).ok())
    });
    if let Some(home) = home.unwrap() {
        assert!(resolve(&home, "a").is_ok(), "in their own space it is the owner's business alone");
    }
    let e = refused(resolve(&mill, "a"));
    assert!(e.message.contains("may not work for Mill yet"), "{e:?}");
    assert_eq!((e.code, &e.data.unwrap()["need"]), (Code::Missing, &json!("allowance")));
    assert!(resolve(&mill, "b").is_ok());
    refused(resolve("ws_unknown", "a"));

    // Nor does it step in by itself.
    op(&k, "providers.set_fallback", json!({ "providers": [{ "id": "a" }] })).await.unwrap();
    let down = Error::unavailable("Bright is down.");
    let steps_in = |w: &str| hub(&k).fallback(&k, w, &["b".into()], &down).unwrap().is_some();
    assert!(!steps_in(&mill));

    // Work that waits for it goes on once it is allowed, in that business and no other.
    let waiting = wait_for(&k, "provider:a").await;
    let there = k.ctx(Actor::Owner, Some(&mill));
    assert_eq!(there.call("providers.list", json!({})).await.unwrap()[0]["works_here"], false);
    let p = there.call("providers.allow_work", json!({ "id": "a", "allowed": true })).await.unwrap();
    assert_eq!((&p["works_here"], &p["note"]), (&json!(true), &json!("Acme has tools of its own.")));
    eventually("the work to go on", || job_state(&k, &waiting) == "done").await;
    assert!(resolve(&mill, "a").is_ok() && steps_in(&mill));
    refused(resolve(&shop, "a"));
    let e = agent(&k, "agent_1").call("providers.allow_work", json!({ "id": "a", "allowed": true })).await;
    assert!(matches!(e.unwrap_err().code, Code::Denied | Code::NotFound));

    there.call("providers.allow_work", json!({ "id": "a", "allowed": false })).await.unwrap();
    refused(resolve(&mill, "a"));
    there.call("providers.allow_work", json!({ "id": "a", "allowed": true })).await.unwrap();
    op(&k, "providers.disconnect", json!({ "id": "a" })).await.unwrap();
    op(&k, "providers.connect", json!({ "id": "a" })).await.unwrap();
    refused(resolve(&mill, "a")); // connecting it again is not saying that again
    k.shutdown().await;
}

#[tokio::test]
async fn nothing_is_started_before_the_owner_agreed_to_what_it_does() {
    const WHAT: &str = "Connecting sends Acme one message.";
    const UPDATED: &str = "Connecting sends Acme one message that stays in its history.";
    let brain = Scripted::echo();
    let a = Account::beyond(brain.clone(), found(Found::Unproven), Some("It has its own tools."), Some(WHAT));
    let k = with(&[&a]).await;
    op(&k, "providers.detect", json!({})).await.unwrap();
    assert_eq!(one(&k, "a").await["before_connect"], WHAT);
    for (name, input) in [
        ("providers.connect", json!({ "id": "a" })),
        ("providers.connect", json!({ "id": "a", "agreed": true })),
        ("providers.connect", json!({ "id": "a", "agreed": false, "reviewed_access": WHAT })),
        ("providers.set_default", json!({ "id": "a" })),
        ("providers.sign_in", json!({ "id": "a" })),
    ] {
        assert_review_required(op(&k, name, input).await.unwrap_err(), WHAT);
    }
    // Sign-in has its own review. A connect-style flag isn't a valid field.
    let wrong = op(&k, "providers.sign_in", json!({ "id": "a", "agreed": true })).await.unwrap_err();
    assert_eq!(wrong.code, Code::InvalidInput);
    a.change_warning(UPDATED);
    for (name, input) in [
        ("providers.connect", json!({ "id": "a", "agreed": true, "reviewed_access": WHAT })),
        ("providers.sign_in", json!({ "id": "a", "reviewed_access": WHAT })),
        ("providers.sign_in", json!({ "id": "a", "reviewed_access": format!("{UPDATED} ") })),
    ] {
        assert_review_required(op(&k, name, input).await.unwrap_err(), UPDATED);
    }
    assert_eq!(op(&k, "providers.test", json!({ "id": "a" })).await.unwrap()["ok"], false);
    assert_eq!((a.sign_ins(), a.checks(), brain.seen().len()), (0, 0, 0));
    assert_eq!(one(&k, "a").await["connected"], false);

    let sign_in = json!({ "id": "a", "reviewed_access": UPDATED });
    assert_eq!(op(&k, "providers.sign_in", sign_in.clone()).await.unwrap()["step"], "open_url");
    assert_eq!(one(&k, "a").await["connected"], false);
    a.tells(); // the sign-in is finished
    eventually("the sign-in check", || a.checks() > 0).await;
    assert_eq!(one(&k, "a").await["connected"], false);
    assert!(brain.seen().is_empty(), "sign-in alone cannot enable the connection");

    let connect = json!({ "id": "a", "agreed": true, "reviewed_access": UPDATED });
    let p = op(&k, "providers.connect", connect).await.unwrap();
    assert_eq!(p["state"], "ready", "{p}");
    assert_eq!(p["before_connect"], UPDATED);
    assert_eq!(one(&k, "a").await["before_connect"], UPDATED);
    assert_eq!(brain.seen().len(), 1);

    let checks = a.checks();
    for (name, input) in [
        ("providers.connect", json!({ "id": "a", "agreed": true })),
        ("providers.connect", json!({ "id": "a", "agreed": true, "reviewed_access": WHAT })),
        ("providers.sign_in", json!({ "id": "a" })),
        ("providers.sign_in", json!({ "id": "a", "reviewed_access": WHAT })),
    ] {
        assert_review_required(op(&k, name, input).await.unwrap_err(), UPDATED);
    }
    assert_eq!((a.sign_ins(), a.checks()), (1, checks));
    assert_eq!(op(&k, "providers.sign_in", sign_in).await.unwrap()["step"], "open_url");
    assert_eq!(a.sign_ins(), 2);
    op(&k, "providers.sign_in_cancel", json!({ "id": "a" })).await.unwrap();
    op(&k, "providers.test", json!({ "id": "a" })).await.unwrap(); // pressing Test is asking for a message
    assert_eq!(brain.seen().len(), 2);
    op(&k, "providers.disconnect", json!({ "id": "a" })).await.unwrap();
    assert!(op(&k, "providers.connect", json!({ "id": "a" })).await.is_err(), "each time anew");
    k.shutdown().await;
}

fn assert_review_required(e: Error, warning: &str) {
    assert_eq!((e.code, e.message.as_str()), (Code::NotAllowedNow, warning));
    let data = e.data.unwrap();
    assert_eq!(data["need"], "agreement");
    assert_eq!(data["before_connect"], warning);
}

#[tokio::test]
async fn a_personal_program_requires_review_of_its_current_warning_before_it_is_added() {
    let k = kernel(vec![Box::new(Providers::known(&[]))]).await;
    // This basename always produces a disclosure. The absolute fixture path cannot find the real program.
    let command = k.home().root().join("opencode");
    let add = |name| json!({ "name": name, "command": command, "agreed": true });
    let e = op(&k, "providers.add", add("First name")).await.unwrap_err();
    let old = e.message.clone();
    assert_review_required(e, &old);

    let mut input = add("New name");
    input["reviewed_access"] = json!(old);
    let e = op(&k, "providers.add", input.clone()).await.unwrap_err();
    let current = e.message.clone();
    assert_ne!(old, current);
    assert_review_required(e, &current);

    input["reviewed_access"] = json!(current);
    input["agreed"] = json!(false);
    assert_review_required(op(&k, "providers.add", input.clone()).await.unwrap_err(), &current);
    assert_eq!(op(&k, "providers.list", json!({})).await.unwrap(), json!([]));

    input["agreed"] = json!(true);
    let p = op(&k, "providers.add", input).await.unwrap();
    assert_eq!(p["name"], "New name");
    assert_eq!(p["before_connect"], current);
    assert_eq!(p["connected"], true);
    assert_eq!(p["state"], "not_installed");
    k.shutdown().await;
}

#[tokio::test]
async fn a_program_of_the_owners_own_reaches_only_the_addresses_they_gave() {
    let k = kernel(vec![Box::new(Providers::known(&[]))]).await;
    let command = k.home().root().join("missing-acp");
    let add = |hosts: Value| json!({ "name": "Mine", "command": command, "agreed": true, "hosts": hosts });
    for bad in ["localhost", "127.0.0.1", "*", "*.com:1", "a b.com", "http://x.com/y", "*.", "10.0.0.1"] {
        let e = op(&k, "providers.add", add(json!([bad]))).await.unwrap_err();
        assert!(e.message.contains("not an address Chausar can allow"), "{bad}: {e:?}");
    }
    let mut with_key = add(json!([]));
    with_key["args"] = json!(["--key", "sk-planted-000000000000000000"]);
    let e = op(&k, "providers.add", with_key).await.unwrap_err();
    assert!(e.message.contains("looks like a key"), "{e:?}");
    let hosts = json!(["https://API.Example.com/", "*.example.com", "api.example.com"]);
    let mut input = add(hosts);
    let p = match op(&k, "providers.add", input.clone()).await {
        Err(e) if e.data.as_ref().is_some_and(|d| d["need"] == "agreement") => {
            input["reviewed_access"] = e.data.unwrap()["before_connect"].clone();
            op(&k, "providers.add", input).await.unwrap()
        }
        other => other.unwrap(),
    };
    assert_eq!((&p["hosts"], &p["custom"]), (&json!(["*.example.com", "api.example.com"]), &json!(true)));
    assert_eq!(p["state"], "not_installed");
    let p =
        op(&k, "providers.set_hosts", json!({ "id": p["id"], "hosts": ["b.example.com"] })).await.unwrap();
    assert_eq!(p["hosts"], json!(["b.example.com"]));
    op(&k, "providers.remove", json!({ "id": p["id"] })).await.unwrap();
    k.shutdown().await;
}

/// Programs Chausar can hold come first; among them the one signed in, then installed, then waiting
/// for a sign-in. One whose own text says Chausar cannot limit it comes after, whatever its state.
#[tokio::test]
async fn those_chausar_can_hold_come_first() {
    let loose = Account::beyond(
        Scripted::echo(),
        found(Found::Unproven),
        Some("It has its own service."),
        Some("Connecting sends it one message."),
    );
    let signed_out = Account::new(Scripted::echo(), found(Found::NeedsSignIn));
    let installed = Account::new(Scripted::echo(), found(Found::Unproven));
    let k = with(&[&loose, &signed_out, &installed]).await;
    op(&k, "providers.detect", json!({})).await.unwrap();
    settled(&k).await;
    let order = |v: Value| {
        v.as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(order(op(&k, "providers.list", json!({})).await.unwrap()), ["c", "b", "a"]);
    // Signed in and answering, it leads; the loose one stays last even when it works.
    installed.becomes(found(Found::Proven));
    loose.becomes(found(Found::Proven));
    op(&k, "providers.connect", json!({ "id": "c" })).await.unwrap();
    let warning = one(&k, "a").await["before_connect"].clone();
    op(&k, "providers.connect", json!({ "id": "a", "agreed": true, "reviewed_access": warning }))
        .await
        .unwrap();
    assert_eq!(order(op(&k, "providers.list", json!({})).await.unwrap()), ["c", "b", "a"]);
    signed_out.becomes(found(Found::Proven));
    op(&k, "providers.connect", json!({ "id": "b" })).await.unwrap();
    let all = op(&k, "providers.list", json!({})).await.unwrap();
    assert_eq!(order(all), ["b", "c", "a"], "both ready: as they were added");
    k.shutdown().await;
}

#[tokio::test]
async fn workflow_model_usage_keeps_the_account_binding_and_filters_every_breakdown() {
    let a = Account::new(Scripted::echo(), found(Found::Proven));
    let k = with(&[&a]).await;
    let ws = first_workspace(&k);
    let usage = |id: &str, cost| RunUsage {
        workspace_id: ws.clone(),
        run_id: id.into(),
        turn: 1,
        agent_id: Some("ana".into()),
        provider_id: "a".into(),
        model: Some("big".into()),
        usage: Usage { input_tokens: 17, output_tokens: 4, cost_micros: Some(cost), ..Usage::default() },
    };
    let h = hub(&k);
    h.record(&k, usage("chat", 70)).unwrap();
    h.record_turn(&k, usage("step", 2), true).unwrap();
    h.record_turn(&k, usage("step", 5), true).unwrap();
    assert!(k.db().read(|db| h.unasked(db, "step", "ana", "b")).unwrap());
    for (agent, cost) in [("@workflow-model", 5), ("ana", 70)] {
        for by in ["day", "agent", "workspace", "provider", "model"] {
            let result = owner(&k)
                .call(
                    "usage.summary",
                    json!({"workspace_id":ws,"from":START-HOUR,"to":START+HOUR,"by":by,"agent_id":agent}),
                )
                .await
                .unwrap();
            assert_eq!(result.as_array().unwrap().len(), 1);
            assert_eq!(result[0]["cost_micros"], cost);
            assert_eq!(result[0]["turns"], 1);
            assert_eq!(result[0]["tokens_in"], 17);
            if by == "agent" {
                assert_eq!(result[0]["key"], agent);
            }
        }
    }
}

#[tokio::test]
async fn continuity_follows_the_exact_saved_client_and_rejects_stale_reviews() {
    let mut login = found(Found::Proven);
    login.sign_in_expiry = Some(SignInExpiry { signed_in_at: START - HOUR, expires_at: START + HOUR });
    let a = Account::new(Scripted::echo(), login.clone());
    let b = Account::new(Scripted::echo(), found(Found::Proven));
    let k = with(&[&a, &b]).await;
    for id in ["a", "b"] {
        op(&k, "providers.connect", json!({"id":id})).await.unwrap();
    }
    let original = one(&k, "a").await["continuity"].clone();
    assert_eq!(original["expires_at"], START + HOUR);
    assert_eq!(original["expires_soon"], true);
    assert_eq!(original["in_use"], false);
    assert_eq!(original["waiting"], false);
    let other = one(&k, "b").await["continuity"].clone();
    assert!(other["expires_at"].is_null());
    assert_ne!(original["revision"], other["revision"]);
    let hidden = agent(&k, "helper").call("providers.list", json!({})).await.unwrap();
    assert!(hidden.as_array().unwrap().iter().all(|p| p.get("continuity").is_none()));
    let current = hub(&k).resolve(&k, &first_workspace(&k), &with_id("a")).unwrap();
    let held = current.clone();
    drop(current);
    assert_eq!(one(&k, "a").await["continuity"]["in_use"], true);
    assert_eq!(one(&k, "b").await["continuity"], other);
    let input = json!({"id":"a","reviewed_connection":original["revision"]});
    let refused = op(&k, "providers.sign_in", input.clone()).await.unwrap_err();
    assert_eq!(refused.code, Code::Conflict);
    assert_eq!(a.sign_ins(), 0);
    drop(held);
    assert_eq!(one(&k, "a").await["continuity"], original);
    let job = wait_for(&k, "provider:a").await;
    let waiting = one(&k, "a").await["continuity"].clone();
    assert_eq!(waiting["waiting"], true);
    assert_eq!(one(&k, "b").await["continuity"], other);
    for name in ["providers.disconnect", "providers.connect", "providers.sign_in"] {
        assert_eq!(op(&k, name, input.clone()).await.unwrap_err().code, Code::Conflict);
        let wrong = json!({"id":"a","reviewed_connection":other["revision"]});
        assert_eq!(op(&k, name, wrong).await.unwrap_err().code, Code::Conflict);
    }
    assert_eq!(job_state(&k, &job), "waiting");
    assert_eq!(one(&k, "a").await["connected"], true);
    assert_eq!(a.sign_ins(), 0);
    let next = json!({"id":"a","reviewed_connection":waiting["revision"]});
    op(&k, "providers.sign_in", next.clone()).await.unwrap();
    assert_eq!((a.sign_ins(), b.sign_ins()), (1, 0));
    // The same account, now renewed. The old reminder must not start another login.
    login.sign_in_expiry.as_mut().unwrap().expires_at = START + 10 * 24 * HOUR;
    k.clock().advance(1);
    a.becomes(login);
    a.tells();
    eventually("the renewed login", || {
        k.db()
            .read(|db| {
                Ok(db.query_row("SELECT checked_at=? FROM providers WHERE id='a'", [k.now()], |r| r.get(0))?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(one(&k, "a").await["continuity"]["expires_soon"], false);
    assert_eq!(one(&k, "a").await["continuity"]["expires_at"], START + 10 * 24 * HOUR);
    assert_eq!(op(&k, "providers.sign_in", next).await.unwrap_err().code, Code::Conflict);
    assert_eq!(a.sign_ins(), 1);
    k.shutdown().await;
}

#[tokio::test]
async fn changing_one_program_login_retires_only_its_grants_backups_and_old_reviews() {
    let account = || Account::beyond(Scripted::echo(), found(Found::Proven), Some("Own tools."), None);
    let (a, b) = (account(), account());
    let k = with(&[&a, &b]).await;
    let workspace = op(&k, "workspaces.create", json!({"name":"Studio","kind":"business"})).await.unwrap();
    let id = workspace["id"].as_str().unwrap();
    let business = k.ctx(Actor::Owner, Some(id));
    for provider in ["a", "b"] {
        op(&k, "providers.connect", json!({"id":provider})).await.unwrap();
        business.call("providers.allow_work", json!({"id":provider,"allowed":true})).await.unwrap();
    }
    business.call("providers.set_fallback", json!({"providers":[{"id":"a"},{"id":"b"}]})).await.unwrap();
    let previous = one(&k, "a").await["continuity"].clone();
    assert_eq!(previous["backup"], true);
    let stale = json!({"id":"a","reviewed_connection":previous["revision"]});
    assert_eq!(business.call("providers.disconnect", stale.clone()).await.unwrap_err().code, Code::Conflict);
    let mut replacement = found(Found::Proven);
    replacement.account = Some("other@example.test".into());
    a.becomes(replacement);
    a.tells();
    eventually("changed subscription", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT account='other@example.test' FROM providers WHERE id='a'",
                    [],
                    |r| r.get(0),
                )?)
            })
            .unwrap()
    })
    .await;
    assert_eq!(op(&k, "providers.sign_in", stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(a.sign_ins(), 0);
    assert_eq!(one(&k, "a").await["continuity"]["backup"], false);
    assert_eq!(one(&k, "b").await["continuity"]["backup"], true);
    op(&k, "providers.test", json!({"id":"a"})).await.unwrap();
    assert_eq!(refused(hub(&k).resolve(&k, id, &with_id("a"))).code, Code::Missing);
    assert!(hub(&k).resolve(&k, id, &with_id("b")).is_ok());
    k.shutdown().await;
}
