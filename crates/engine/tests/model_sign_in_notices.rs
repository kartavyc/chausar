//! Scheduled model warnings with a manual clock, fake accounts and a temporary engine home.
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, HOUR, Kernel, Module, Role, testkit};
use chausar_providers::backend::{Found, Health, Limit, SignInExpiry};
use chausar_providers::manage::{ProviderKind, Providers};
use chausar_providers::runtime::ModelInfo;
use chausar_providers::testkit::{Account, Scripted, answer};
use serde_json::{Value, json};
use std::sync::Arc;
use testkit::START;

const STUDIO: &str = "studio";
const OTHER: &str = "everyday";

fn health(label: &str, expires: Option<i64>) -> Health {
    let mut h = Health::new(Found::Proven);
    h.account = Some(label.into());
    h.models.push(ModelInfo {
        id: "notes".into(),
        name: "Notes".into(),
        description: None,
        hosted: None,
        context_window: None,
        max_output: None,
        efforts: vec![],
        is_default: true,
        capabilities: Default::default(),
    });
    h.limits = vec![Limit {
        name: "Daily".into(),
        used_percent: 15.0,
        credits_available: None,
        window_minutes: Some(1440),
        resets_at: Some(START + HOUR),
    }];
    h.sign_in_expiry = expires.map(|expires_at| SignInExpiry { signed_in_at: START - DAY, expires_at });
    h
}

fn modules(a: &Arc<Account>, b: &Arc<Account>) -> Vec<Box<dyn Module>> {
    let mut modules = chausar_engine::modules();
    let p = modules.iter_mut().find(|p| p.name() == "providers").unwrap();
    *p = Box::new(Providers::only(vec![
        (STUDIO, "Studio AI", ProviderKind::Program, a.clone()),
        (OTHER, "Everyday AI", ProviderKind::Program, b.clone()),
    ]));
    modules
}

async fn call(c: &Ctx, name: &str, input: Value) -> Value {
    c.call(name, input).await.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

async fn workspace(k: &Kernel, name: &str) -> Ctx {
    let w = call(&testkit::owner(k), "workspaces.create", json!({"name":name,"kind":"business"})).await;
    let c = k.ctx(Actor::Owner, w["id"].as_str());
    call(
        &c,
        "briefings.settings_save",
        json!({
            "morning":false, "evening":false, "morning_at":"08:00", "evening_at":"18:00",
            "quiet_from":"00:00", "quiet_to":"00:00"
        }),
    )
    .await;
    c
}

async fn notices(c: &Ctx, language: &str) -> Vec<Value> {
    let all = call(c, "notices.list", json!({"language":language})).await;
    all["list"].as_array().unwrap().iter().filter(|n| n["kind"] == "ai_sign_in").cloned().collect()
}

async fn claim(c: &Ctx, id: &Value) -> Value {
    call(c, "notices.claim", json!({"id":id})).await
}

async fn later_health(c: &Ctx, account: &Account, observed: Health) {
    let k = &c.k;
    k.clock().advance(1);
    account.becomes(observed);
    account.tells();
    testkit::eventually("committed account status", || {
        c.read(|db| {
            Ok(db
                .query_row("SELECT checked_at=? FROM providers WHERE id='studio'", [k.now()], |r| r.get(0))?)
        })
        .unwrap()
    })
    .await;
}

#[tokio::test]
async fn scheduled_models_warn_once_across_workspaces_refresh_and_restart() {
    let end = START + 8 * DAY;
    let label = "orchard@example.test";
    let studio = Scripted::replying(|_| vec![answer("Studio ready")]);
    let everyday = Scripted::replying(|_| vec![answer("Everyday ready")]);
    let a = Account::new(studio.clone(), health(label, Some(end)));
    let b = Account::new(everyday.clone(), health("library@example.test", None));
    let home = testkit::temp_home();
    let clock = Clock::manual(START);
    let k = testkit::open(home.clone(), clock.clone(), modules(&a, &b));
    k.start().await.unwrap();
    let c = workspace(&k, "Garden").await;
    let another = workspace(&k, "Library").await;
    for id in [STUDIO, OTHER] {
        assert_eq!(call(&c, "providers.connect", json!({"id":id})).await["state"], "ready");
    }
    call(&c, "providers.set_default", json!({"id":OTHER})).await;
    let routine = |title: &str, pick: Value| {
        json!({
            "title":title, "schedule":{"every":"14d"}, "do":{"prompt":"Check the nursery","choice":pick}
        })
    };
    let pick = json!({"provider_id":STUDIO,"model":"notes"});
    call(&c, "routines.save", routine("Usual check", Value::Null)).await;
    let selected = call(&c, "routines.save", routine("Plant check", pick.clone())).await;
    let mut asleep = routine("Paused check", pick.clone());
    asleep["paused"] = json!(true);
    call(&c, "routines.save", asleep).await;
    call(&another, "routines.save", routine("Library check", Value::Null)).await;
    let second_agent = call(&another, "agents.lead", json!({})).await;
    call(&another, "agents.update", json!({"id":second_agent["id"],"provider_id":STUDIO})).await;
    assert!(notices(&c, "en").await.is_empty());
    clock.advance(DAY - 1);
    assert!(notices(&c, "en").await.is_empty());
    clock.advance(1);

    let shown = notices(&c, "en").await;
    assert_eq!(shown.len(), 1);
    let line = &shown[0];
    assert_eq!(line["path"], "/settings/ai?provider=studio");
    assert_eq!(line["at"], START + DAY);
    assert!(line["body"].as_str().unwrap().contains("Studio AI"));
    assert!(!line.to_string().contains(label));
    let id = &line["things"][0];
    let hindi = notices(&c, "hi").await;
    assert_eq!(hindi[0]["title"], "AI का साइन-इन जल्द खत्म होगा");
    assert!(hindi[0]["body"].as_str().unwrap().contains("फिर से साइन इन"));
    assert_eq!(&hindi[0]["things"][0], id);
    assert_eq!(&notices(&another, "en").await[0]["things"][0], id);

    c.write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES('member','member','member','member',0,?)",
            [json!([c.workspace()?]).to_string()],
        )?;
        Ok(())
    })
    .unwrap();
    let member = k.ctx(Actor::Person { device_id: "member".into(), role: Role::Member }, c.workspace().ok());
    assert!(notices(&member, "en").await.is_empty());
    assert_eq!(member.call("notices.claim", json!({"id":id})).await.unwrap_err().code, Code::Denied);
    let setting = json!({"key":"providers.sign_in_expiry:studio"});
    assert!(c.call("settings.get", setting.clone()).await.is_err());
    assert!(c.call("settings.set", json!({"key":setting["key"],"value":{}})).await.is_err());

    let (one, two) = tokio::join!(claim(&c, id), claim(&another, id));
    assert_ne!(one["shown"], two["shown"]);
    assert!(one["shown"].is_boolean() && two["shown"].is_boolean());
    assert_eq!(claim(&c, id).await["shown"], false);
    assert_eq!(notices(&c, "en").await, shown);

    let ws = c.workspace().unwrap().to_owned();
    let check = a.checks();
    k.shutdown().await;
    let k = testkit::open(home, clock.clone(), modules(&a, &b));
    k.start().await.unwrap();
    let c = k.ctx(Actor::Owner, Some(&ws));
    testkit::eventually("provider checked after restart", || a.checks() > check).await;
    // Let any check already in flight commit before asserting its restored state.
    later_health(&c, &a, health(label, Some(end))).await;
    assert_eq!(notices(&c, "en").await, shown);
    assert_eq!(claim(&c, id).await["shown"], false);

    later_health(&c, &a, health(label, None)).await;
    assert!(notices(&c, "en").await.is_empty());
    assert!(claim(&c, id).await.is_null());
    later_health(&c, &a, health(label, Some(end))).await;
    assert_eq!(&notices(&c, "en").await[0]["things"][0], id);
    assert_eq!(claim(&c, id).await["shown"], false);
    later_health(&c, &a, health(label, Some(START + 15 * DAY))).await;
    assert!(notices(&c, "en").await.is_empty());
    later_health(&c, &a, health("new-owner@example.test", Some(end))).await;
    assert!(notices(&c, "en").await.is_empty(), "the new account still needs its first connection test");
    call(&c, "providers.connect", json!({"id":STUDIO})).await;
    let changed = notices(&c, "en").await;
    let next_id = &changed[0]["things"][0];
    assert_ne!(next_id, id);
    assert!(claim(&c, id).await.is_null());

    call(&c, "routines.pause", json!({"id":selected["id"]})).await;
    assert!(notices(&c, "en").await.is_empty());
    assert!(claim(&c, next_id).await.is_null());
    call(&c, "routines.resume", json!({"id":selected["id"],"hash":selected["hash"]})).await;
    assert_eq!(notices(&c, "en").await, changed);
    clock.advance(end - clock.now());
    assert!(notices(&c, "en").await.is_empty());
    assert!(claim(&c, next_id).await.is_null());
    assert_eq!((studio.seen().len(), everyday.seen().len()), (2, 1), "only connection tests ran");
    k.shutdown().await;
}
