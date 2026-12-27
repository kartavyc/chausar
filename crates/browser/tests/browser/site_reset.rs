use super::*;
use chausar_browser::hub::{Hub, LiveTab};
use chausar_browser::page::{eval, settle};
use std::sync::Arc;
use std::time::Duration;

const REVIEW: &str = "browser.site_reset_review";
const RESET: &str = "browser.site_reset";

async fn tab(c: &Ctx, profile: &str, url: &str) -> Arc<LiveTab> {
    let row = c.call("browser.open", json!({"url":url,"profile":profile})).await.unwrap();
    Hub::of(&c.k).unwrap().live(row["id"].as_str().unwrap()).unwrap()
}

fn target(t: &LiveTab, origin: &str) -> Value {
    json!({"tab":t.id,"profile_id":t.profile_id,"profile_name":"Samples","origin":origin})
}

async fn review(c: &Ctx, t: &LiveTab, origin: &str) -> Value {
    let review = c.call(REVIEW, target(t, origin)).await.unwrap();
    assert_eq!(review["target"], target(t, origin));
    assert!(!review.to_string().contains("fixture-value"));
    json!({"review":review,"confirmed":true})
}

#[tokio::test]
async fn clears_and_reloads_only_the_reviewed_origin_in_one_browser() {
    let Some(k) = kernel().await else { return };
    let c = testkit::owner(&k);
    let (origin, other_host, _) = fixture::serve().await;
    let (other_port, _, _) = fixture::serve().await;
    let first = c.call("browser.profile_create", json!({"name":"Samples"})).await.unwrap();
    let second = c.call("browser.profile_create", json!({"name":"Samples"})).await.unwrap();
    let id = first["id"].as_str().unwrap();
    let a = tab(&c, id, &format!("{origin}/form")).await;
    let b = tab(&c, id, &format!("{origin}/article")).await;
    let other = tab(&c, id, &other_host).await;
    let port = tab(&c, id, &other_port).await;
    let separate = tab(&c, second["id"].as_str().unwrap(), &origin).await;
    for t in [&a, &b, &other, &port, &separate] {
        eval(
            t,
            r#"window.original=true; localStorage.saved="local"; sessionStorage.saved="session";
          document.cookie="sample=fixture-value; Path=/"; true"#,
        )
        .await
        .unwrap();
    }
    c.call("browser.select_tab", json!({"tab":a.id})).await.unwrap();
    eval(
        &a,
        r#"document.cookie="path=fixture-value; Path=/unvisited";
        document.cookie="partition=fixture-value; Secure; Partitioned; Path=/";
        caches.open("sample").then(()=>true)"#,
    )
    .await
    .unwrap();
    let request = review(&c, &a, &origin).await;
    let report = c.call(RESET, request.clone()).await.unwrap();
    assert_eq!(report, json!({"reloaded":2,"incomplete_refresh":false}));
    assert!(c.call(RESET, request).await.is_err());
    for t in [&a, &b] {
        // Chrome can suspend a background document before its Cache Storage promise resolves.
        c.call("browser.select_tab", json!({"tab":t.id})).await.unwrap();
        settle(t, Duration::from_secs(5)).await;
        let state = eval(
            t,
            r#"Promise.all([!!window.original,localStorage.length,sessionStorage.length,
            document.cookie.includes("sample="),document.cookie.includes("partition="),caches.keys()])"#,
        )
        .await
        .unwrap();
        assert_eq!(state, json!([false, 0, 0, false, true, []]));
    }
    let jar = a.cdp.call(None, "Storage.getCookies", json!({})).await.unwrap();
    assert!(!jar["cookies"].as_array().unwrap().iter().any(|cookie| cookie["name"] == "path"));
    for t in [&other, &port, &separate] {
        assert_eq!(
            eval(t, "[window.original,localStorage.saved,sessionStorage.saved]").await.unwrap(),
            json!([true, "local", "session"])
        );
        // Ports share cookies, never local storage. A different host or profile retains both.
        assert_eq!(eval(t, "document.cookie.includes('sample=')").await.unwrap(), t.id != port.id);
    }
    stop(&k).await;
}

#[tokio::test]
async fn cancel_redirect_changed_tab_profile_or_sign_in_invalidates_review() {
    let Some(k) = kernel().await else { return };
    let c = testkit::owner(&k);
    let (origin, other, _) = fixture::serve().await;
    let profile = c.call("browser.profile_create", json!({"name":"Samples"})).await.unwrap();
    let id = profile["id"].as_str().unwrap();
    let a = tab(&c, id, &origin).await;
    let b = tab(&c, id, &origin).await;
    let other_profile = c.call("browser.profile_create", json!({"name":"Samples"})).await.unwrap();
    let separate = tab(&c, other_profile["id"].as_str().unwrap(), &origin).await;
    eval(&a, "localStorage.saved='kept';document.cookie='sample=fixture-value'").await.unwrap();
    let mut cancel = review(&c, &a, &origin).await;
    cancel["confirmed"] = json!(false);
    assert!(c.call(RESET, cancel.clone()).await.is_err());
    cancel["confirmed"] = json!(true);
    assert!(c.call(RESET, cancel).await.is_err());
    for (key, value) in [("tab", &b.id), ("profile_id", &separate.profile_id), ("origin", &other)] {
        let mut changed = review(&c, &a, &origin).await;
        changed["review"]["target"][key] = json!(value);
        assert!(c.call(RESET, changed).await.is_err());
    }
    for wrong in [format!("{origin}/path"), origin.replace("http:", "https:"), "file:///".into()] {
        assert!(c.call(REVIEW, target(&a, &wrong)).await.is_err());
    }
    let unwatched = review(&c, &a, &origin).await;
    c.call("browser.watch", json!({"tab":a.id,"on":false})).await.unwrap();
    assert!(c.call(RESET, unwatched).await.is_err());
    let renamed = review(&c, &a, &origin).await;
    c.call("browser.profile_update", json!({"id":id,"name":"Renamed"})).await.unwrap();
    assert!(c.call(RESET, renamed).await.is_err());
    c.call("browser.profile_update", json!({"id":id,"name":"Samples"})).await.unwrap();
    let changed = review(&c, &a, &origin).await;
    eval(&a, "document.cookie='sample=changed'").await.unwrap();
    assert!(c.call(RESET, changed).await.is_err());
    c.call("browser.select_tab", json!({"tab":a.id})).await.unwrap();
    let reloaded = review(&c, &a, &origin).await;
    c.call("browser.reload", json!({"tab":a.id})).await.unwrap();
    assert!(c.call(RESET, reloaded).await.is_err());
    let redirected = review(&c, &a, &origin).await;
    c.call("browser.navigate", json!({"tab":a.id,"url":other})).await.unwrap();
    assert!(c.call(RESET, redirected).await.is_err());
    let closed = review(&c, &b, &origin).await;
    c.call("browser.close", json!({"tab":b.id})).await.unwrap();
    assert!(c.call(RESET, closed).await.is_err());
    c.call("browser.navigate", json!({"tab":a.id,"url":origin})).await.unwrap();
    assert_eq!(
        eval(&a, "[localStorage.saved,document.cookie]").await.unwrap(),
        json!(["kept", "sample=changed"])
    );
    stop(&k).await;
}
