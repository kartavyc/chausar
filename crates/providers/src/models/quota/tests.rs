use super::*;
use crate::backend::{Found, Health};
use crate::manage::{Look, ProviderKind, Providers, store};
use crate::models::now;
use crate::{Choice, ProviderHub};
use chausar_kernel::{Clock, Code, testkit};
use serde_json::json;

fn headers(left: u32) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert("x-ratelimit-limit-requests", "100".parse().unwrap());
    h.insert("x-ratelimit-remaining-requests", left.into());
    h.insert("x-ratelimit-reset-requests", "2m".parse().unwrap());
    h.insert("x-ratelimit-limit-tokens", "1000".parse().unwrap());
    h.insert("x-ratelimit-remaining-tokens", "900".parse().unwrap());
    h.insert("x-ratelimit-reset-tokens", "1m2.5s".parse().unwrap());
    h
}

fn client(id: &str, workspace: &str, kind: Kind) -> Api {
    let mut api = Api::new(id, id, kind, "", Arc::new(|| panic!("no key lookup"))).unwrap();
    api.workspace = Some(workspace.into());
    api
}

#[test]
fn incomplete_ambiguous_expired_and_wrong_scope_readings_cannot_move_work() {
    let api = client("a", "studio", Kind::OpenAi);
    let mut h = headers(100);
    assert_eq!(duration_ms("1m2.5s"), Some(62_500));
    assert_eq!(limits(Kind::OpenAi, &h, 100), Some((9000, 100 + MINUTE)));
    h.insert("x-ratelimit-reset-tokens", "250ms".parse().unwrap());
    api.observe_quota("sample", &h, 100);
    assert_eq!(api.quota.remaining("studio", "sample", 349), Some(9000));
    assert_eq!(api.quota.remaining("studio", "sample", 350), None);
    assert_eq!(api.quota.remaining("studio", "sample", 99), None);
    assert_eq!(api.quota.remaining("home", "sample", 110), None);
    assert_eq!(api.quota.remaining("studio", "different", 110), None);
    h.append("x-ratelimit-remaining-tokens", "200".parse().unwrap());
    api.observe_quota("sample", &h, 115);
    assert_eq!(api.quota.remaining("studio", "sample", 116), None);
    assert!(limits(Kind::OpenAi, &headers(101), 100).is_none());
    for reset in ["0s", "NaN", "1m1m", "-1s", "20ms?"] {
        let mut h = headers(1);
        h.insert("x-ratelimit-reset-tokens", reset.parse().unwrap());
        assert!(limits(Kind::OpenAi, &h, 100).is_none());
    }
    let mut missing = headers(0);
    missing.remove("x-ratelimit-limit-requests");
    assert!(limits(Kind::OpenAi, &missing, 100).is_none());
    assert!(limits(Kind::Compatible, &headers(0), 100).is_none());
}

fn anthropic(reset: &str) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (window, left) in [("requests", 98_u32), ("input-tokens", 92), ("output-tokens", 91)] {
        for (key, value) in
            [("limit", 100_u32.into()), ("remaining", left.into()), ("reset", reset.parse().unwrap())]
        {
            let name = format!("anthropic-ratelimit-{window}-{key}");
            h.insert(name.parse::<reqwest::header::HeaderName>().unwrap(), value);
        }
    }
    h
}

#[test]
fn anthropic_counts_both_token_windows_and_requires_a_future_reset() {
    let mut windows = anthropic("1970-01-01T00:00:10Z");
    assert_eq!(limits(Kind::Anthropic, &windows, 1), Some((9100, 10_000)));
    assert_eq!(limits(Kind::Anthropic, &windows, 10_000), None);
    windows.remove("anthropic-ratelimit-output-tokens-reset");
    assert_eq!(limits(Kind::Anthropic, &windows, 1), None);
}

#[tokio::test]
async fn only_current_permitted_shared_backups_compete_after_the_owner_opts_in() {
    // No provider watcher or credentials. Inject observations on the actual
    // clients, then use the same operations and transactional resolver as a run.
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Providers::known(&[]))],
    );
    let hub = k.ext::<ProviderHub>().unwrap();
    let owner = testkit::owner(&k);
    let ws = owner.workspace().unwrap();
    let first = client("first", ws, Kind::OpenAi);
    let second = client("second", ws, Kind::OpenAi);
    let extra = client("unlisted", ws, Kind::OpenAi);
    for (api, left) in [(&first, 10), (&second, 80), (&extra, 90)] {
        let id = api.id();
        api.observe_quota("sample", &headers(left), now());
        hub.add_backend(id, id, id, Arc::new(api.clone()));
        k.db()
            .write(|tx| {
                let reach = serde_json::from_value(
                    json!({"service":"openai","scoped":true,"custom":true,"client_id":id}),
                )?;
                store::ensure(tx, id, id, ProviderKind::Api, &reach)?;
                store::allow(tx, id, ws, true)?;
                store::connect(tx, id)?;
                let mut health = Health::new(Found::Proven);
                health.models.push(serde_json::from_value(
                    json!({"id":"sample","name":"Sample","is_default":true,"capabilities":{}}),
                )?);
                store::apply(tx, id, &health, Look::Check)?;
                store::outcome(tx, id, None, None)
            })
            .unwrap();
    }
    k.db()
        .write(|tx| {
            store::set_default(tx, &Choice { provider_id: Some("first".into()), ..Default::default() })
        })
        .unwrap();
    let candidates = || k.db().read(|db| hub.primary_pool(db, ws)).unwrap();
    let roster = candidates();
    assert_eq!(roster.iter().map(|m| m.remaining).collect::<Vec<_>>(), [Some(1000), Some(8000), Some(9000)]);
    let approved = roster[1].revision.clone();
    let select = |own: &[Choice], shared, tried: &[String]| {
        k.db().read(|db| hub.fallback_in(db, ws, own, shared, tried)).unwrap().map(|r| r.provider_id)
    };
    let op = "providers.set_fallback";
    let providers = json!([{"id":"first","model":"sample"},{"id":"second","model":"sample"}]);
    let saved = owner.call(op, json!({"providers":providers})).await.unwrap();
    let own: Vec<Choice> = serde_json::from_value(saved["fallback"].clone()).unwrap();
    assert_eq!(saved["quota_order"], false);
    assert_eq!(select(&[], true, &[]).as_deref(), Some("first"));
    let enable = json!({"providers":providers, "previous":own, "quota_order":true, "quota_revision":saved["quota_revision"]});
    for blocked in [
        owner.clone().with_remote_origin(true),
        owner.clone().with_paired(true),
        testkit::agent(&k, "fixture"),
    ] {
        assert_eq!(blocked.call(op, enable.clone()).await.unwrap_err().code, Code::Denied);
    }
    let bypass = json!({"key":"account:shared-backup-quota","value":true});
    assert!(owner.call("settings.set", bypass).await.is_err());
    let mut changed = enable.clone();
    changed["providers"][1]["id"] = json!("unlisted");
    assert_eq!(owner.call(op, changed).await.unwrap_err().code, Code::Conflict);
    let enabled = owner.call(op, enable.clone()).await.unwrap();
    assert_eq!(enabled["fallback"], saved["fallback"]);
    assert_eq!(enabled["quota_order"], true);
    assert_eq!(owner.call(op, enable).await.unwrap_err().code, Code::Conflict);
    assert_eq!(select(&[], true, &[]).as_deref(), Some("second"));
    assert_eq!(select(&own, true, &[]).as_deref(), Some("first"));
    assert_eq!(select(&own, false, &[]).as_deref(), Some("first"));
    assert_eq!(select(&[], false, &[]), None);
    assert_eq!(select(&[], true, &["second".into()]).as_deref(), Some("first"));
    assert_eq!(select(&[], true, &["first".into(), "second".into()]), None);
    k.db()
        .read(|db| {
            assert_eq!(hub.resolve_in(db, ws, &own[0])?.provider_id, "first");
            assert_eq!(hub.quota_backup(db, ws, &[], "main", "first")?.unwrap().provider_id, "first");
            Ok(())
        })
        .unwrap();
    second.observe_quota("sample", &headers(10), now());
    assert_eq!(select(&[], true, &[]).as_deref(), Some("first"));
    second.observe_quota("sample", &headers(80), now() - MINUTE);
    assert_eq!(candidates()[1].remaining, None);
    assert_eq!(candidates()[1].revision, approved);
    assert_eq!(select(&[], true, &[]).as_deref(), Some("first"));
    second.observe_quota("sample", &headers(80), now());
    let other = client("second", ws, Kind::Anthropic);
    other.observe_quota("sample", &anthropic("2099-01-01T00:00:00Z"), now());
    hub.add_backend("second", "second", "second", Arc::new(other));
    assert!(!candidates().iter().any(|m| m.name == "second"));
    assert_eq!(select(&[], true, &[]).as_deref(), Some("first"));
    hub.add_backend("second", "second", "second", Arc::new(second));
    k.db().write(|tx| store::allow(tx, "second", ws, false)).unwrap();
    assert_eq!(select(&[], true, &[]).as_deref(), Some("first"));
    assert_eq!(select(&[], true, &["first".into()]), None);
    assert!(!candidates().iter().any(|m| m.name == "second"));
    let removed =
        owner.call(op, json!({"providers":[{"id":"first","model":"sample"}],"previous":own})).await.unwrap();
    assert_eq!(removed["fallback"].as_array().unwrap().len(), 1);
    assert!(!k.db().read(store::quota_order).unwrap());
}
