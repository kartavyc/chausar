use super::*;
use chausar_browser::{
    hub::{Hub, LiveTab},
    page::eval,
};
use chausar_kernel::{Actor, MINUTE, Role};
use std::sync::Arc;

const STATUS: &str = "browser.location";
const ANSWER: &str = "browser.location_answer";

#[tokio::test]
async fn only_owners_can_see_or_answer_location_requests() {
    let k = testkit::kernel(vec![Box::new(BrowserModule)]).await;
    let ws = testkit::first_workspace(&k);
    let input = json!({"tab":"local","origin":"http://127.0.0.1:8000","choice":"deny","request":"sample"});
    for role in [Role::Member, Role::Viewer] {
        let c = k
            .ctx(Actor::Person { device_id: "sample".into(), role }, Some(&ws))
            .with_device(Some("sample"), true)
            .with_remote_origin(true);
        assert_eq!(c.call(STATUS, json!({"tab":"local"})).await.unwrap_err().code, Code::Denied);
        assert_eq!(c.call(ANSWER, input.clone()).await.unwrap_err().code, Code::Denied);
    }
    let no_device = testkit::owner(&k).with_remote_origin(true);
    assert_eq!(no_device.call(ANSWER, input).await.unwrap_err().code, Code::Denied);
}

async fn status(c: &Ctx, t: &LiveTab) -> Value {
    c.call(STATUS, json!({"tab":t.id})).await.unwrap()
}

async fn request(c: &Ctx, t: &LiveTab, origin: &str) -> Value {
    // Check the installed bridge before calling it. No test asks Chrome for its own position.
    assert_eq!(eval(t, "typeof window.__chausarLocationAnswer").await.unwrap(), "function");
    eval(t, "window.fix=null; navigator.geolocation.getCurrentPosition(p=>window.fix=p.coords,e=>window.fix=e.code);true").await.unwrap();
    for _ in 0..100 {
        let v = status(c, t).await;
        if v["request"].is_string() {
            assert_eq!(v["origin"], origin);
            return json!({"tab":t.id,"agent_id":"sample","origin":origin,"request":v["request"],"choice":"once",
              "position":{"latitude":-1.23456789,"longitude":2.34567891,"accuracy":7}});
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no request for the live top page");
}

async fn sample(k: &Kernel, base: &str) -> Arc<LiveTab> {
    fixture::known(k, base);
    let id = open(&testkit::agent(k, "sample"), &format!("{base}/article")).await;
    Hub::of(k).unwrap().live(&id).unwrap()
}

#[tokio::test]
async fn exact_device_site_and_callback_only_with_no_location_log() {
    let Some(k) = kernel().await else { return };
    let (base, other, _) = fixture::serve().await;
    let a = sample(&k, &base).await;
    let b = sample(&k, &base).await;
    let host = testkit::owner(&k);
    let device = host.clone().with_device(Some("phone"), true).with_remote_origin(true);
    let unprotected = host.clone().with_device(Some("phone"), false).with_remote_origin(true);
    let else_ws =
        host.call("workspaces.create", json!({"name":"Another workplace","kind":"business"})).await.unwrap();
    let else_device = k
        .ctx(Actor::Owner, Some(else_ws["id"].as_str().unwrap()))
        .with_device(Some("phone"), true)
        .with_remote_origin(true);
    assert!(
        host.call(
            "browser.site_permission",
            json!({"origin":base,"permission":"geolocation","setting":"granted"})
        )
        .await
        .is_err()
    );
    let once = request(&device, &a, &base).await;
    assert!(device.call(ANSWER, once.clone()).await.unwrap()["grant"].is_null());
    let mut answer = request(&device, &a, &base).await;
    assert!(device.call(ANSWER, once).await.is_err());
    assert!(status(&device, &b).await["request"].is_null());
    assert!(unprotected.call(ANSWER, answer.clone()).await.is_err());
    assert!(else_device.call(STATUS, json!({"tab":a.id})).await.is_err());
    assert!(else_device.call(ANSWER, answer.clone()).await.is_err());
    for (key, value) in [
        ("position", Value::Null),
        ("tab", json!(b.id)),
        ("agent_id", json!("someone_else")),
        ("origin", json!(other)),
        ("origin", json!(format!("{base}/article"))),
        ("origin", json!(base.replace("http:", "https:"))),
        ("origin", json!("http://127.0.0.1:1")),
        ("position", json!({"latitude":91,"longitude":0,"accuracy":5})),
        ("position", json!({"latitude":1,"longitude":0,"accuracy":-5})),
    ] {
        let mut invalid = answer.clone();
        invalid[key] = value;
        assert!(device.call(ANSWER, invalid).await.is_err());
    }
    assert!(eval(&a, "window.fix").await.unwrap().is_null());
    answer["choice"] = json!("remember");
    let result = device.call(ANSWER, answer.clone()).await.unwrap();
    assert!(!result.to_string().contains("23456789"));
    assert!(device.call(ANSWER, answer).await.is_err());
    assert_eq!(
        eval(&a, "[fix.latitude,fix.longitude,fix.accuracy]").await.unwrap(),
        json!([-1.23456789, 2.34567891, 7])
    );
    let grant = result["grant"].as_str().unwrap();
    assert!(status(&host, &a).await["grant"].is_null());
    assert!(status(&device, &b).await["grant"].is_null());
    let mut reuse = request(&device, &a, &base).await;
    reuse["choice"] = json!("reuse");
    reuse["grant"] = json!(grant);
    assert!(host.call(ANSWER, reuse.clone()).await.is_err());
    let other_phone = host.clone().with_device(Some("another"), true).with_remote_origin(true);
    assert!(other_phone.call(ANSWER, reuse.clone()).await.is_err());
    reuse["position"]["latitude"] = json!(10);
    device.call(ANSWER, reuse.clone()).await.unwrap();
    assert_eq!(eval(&a, "fix.latitude").await.unwrap(), 10);
    let next = request(&device, &a, &base).await;
    reuse["request"] = next["request"].clone();
    device
        .call(ANSWER, json!({"tab":a.id,"agent_id":"sample","origin":base,"grant":grant,"choice":"revoke"}))
        .await
        .unwrap();
    assert!(device.call(ANSWER, reuse).await.is_err());
    let mut no = next;
    no["position"] = Value::Null;
    no["choice"] = json!("deny");
    device.call(ANSWER, no).await.unwrap();
    assert_eq!(eval(&a, "fix").await.unwrap(), 1);
    // Check all durable records including the WAL. No callback data in activity or permissions.
    for entry in std::fs::read_dir(k.home().root()).unwrap().flatten() {
        if entry.file_type().unwrap().is_file() {
            let bytes = std::fs::read(entry.path()).unwrap();
            for marker in [b"1.23456789", b"2.34567891"] {
                assert!(!bytes.windows(marker.len()).any(|w| w == marker));
            }
        }
    }
    stop(&k).await;
}

#[tokio::test]
async fn reload_navigation_expiry_and_cancellation_discard_location_answers() {
    let Some(k) = kernel().await else { return };
    let (base, other, _) = fixture::serve().await;
    let a = sample(&k, &base).await;
    let c = testkit::owner(&k);
    let mut first = request(&c, &a, &base).await;
    first["choice"] = json!("remember");
    let grant = c.call(ANSWER, first).await.unwrap()["grant"].clone();
    k.clock().advance(5 * MINUTE);
    let mut expired = request(&c, &a, &base).await;
    expired["choice"] = json!("reuse");
    expired["grant"] = grant;
    assert!(c.call(ANSWER, expired.clone()).await.is_err());
    k.clock().advance(MINUTE);
    expired["choice"] = json!("once");
    assert!(c.call(ANSWER, expired).await.is_err());
    c.call("browser.reload", json!({"tab":a.id})).await.unwrap();
    let stale = request(&c, &a, &base).await;
    c.call("browser.reload", json!({"tab":a.id})).await.unwrap();
    let mut fresh = request(&c, &a, &base).await;
    assert!(c.call(ANSWER, stale).await.is_err());
    fresh["choice"] = json!("remember");
    c.call(ANSWER, fresh).await.unwrap();
    let before = request(&c, &a, &base).await;
    eval(&a, "history.pushState({},'', location.href);true").await.unwrap();
    assert!(c.call(ANSWER, before).await.is_err());
    assert!(status(&c, &a).await["grant"].is_null());
    let same_doc = request(&c, &a, &base).await;
    c.call(ANSWER, same_doc).await.unwrap();
    c.call("browser.navigate", json!({"tab":a.id,"url":base})).await.unwrap();
    let previous = request(&c, &a, &base).await;
    c.call("browser.navigate", json!({"tab":a.id,"url":other})).await.unwrap();
    assert!(c.call(ANSWER, previous).await.is_err());
    assert!(status(&c, &a).await["request"].is_null());
    eval(&a, "const n=navigator.geolocation.watchPosition(()=>{});navigator.geolocation.clearWatch(n);true")
        .await
        .unwrap();
    assert!(status(&c, &a).await["request"].is_null());
    stop(&k).await;
}
