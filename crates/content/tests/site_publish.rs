//! Only invented records and a loopback server. No DNS, redirects or real host.
#[path = "support/sites.rs"]
mod fixture;
mod support;

use chausar_content::ContentModule;
use chausar_content::site::{SiteRoutes, SitesModule, store};
use chausar_kernel::approval::{self, Answer, ApprovalState};
use chausar_kernel::testkit::{self, agent, eventually, first_workspace, owner};
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, hold};
use serde_json::{Value, json};
use support::call;

async fn setup() -> (Kernel, Ctx) {
    let k = testkit::kernel(vec![Box::new(ContentModule), Box::new(SitesModule)]).await;
    let c = owner(&k);
    (k, c)
}

async fn make(c: &Ctx, photos: Option<&fixture::Pics>) -> String {
    let saved =
        call(c, "sites.save", json!({"title":"Sahyadri Realty","body":fixture::body(photos,"plain")})).await;
    let site = saved["site"]["id"].as_str().unwrap();
    call(c, "sites.texts_propose", json!({"site_id":site,"texts":fixture::texts()})).await;
    call(c, "sites.texts_decide", json!({"site_id":site,"approve":true})).await;
    site.to_owned()
}
async fn review(c: &Ctx, site: &str) -> Value {
    let built = call(c, "sites.build", json!({"site_id":site,"links_only":true})).await;
    assert_eq!(built["version"]["blocking"], 0, "{}", built["findings"]);
    let review =
        call(c, "sites.publish_preview", json!({"site_id":site,"version_id":built["version"]["id"]})).await;
    assert_eq!(review["input"]["content"], built["version"]["content"]);
    assert!(review["pages"].as_u64().unwrap() > 1);
    review["input"].clone()
}
async fn publish(c: &Ctx, input: &Value) -> (Value, String) {
    let result = call(c, "sites.publish", input.clone()).await;
    assert_eq!(result["live"]["version_id"], input["version_id"]);
    let key = json!({"site_id":input["site_id"],"revision":result["revision"]});
    let link = call(c, "sites.publication_link", key.clone()).await;
    assert!(!result.to_string().contains("/api/sites/live/"));
    (key, link["path"].as_str().unwrap().into())
}
async fn serve(k: &Kernel) -> String {
    let app = chausar_server::Routes::routes(&SiteRoutes, k);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a = l.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(l, app).await.unwrap();
    });
    format!("http://{a}")
}
fn client() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).build().unwrap()
}
async fn gone(url: &str) {
    let r = client().get(url).send().await.unwrap();
    assert_eq!(r.status(), 404, "{url}");
    assert_eq!(r.text().await.unwrap(), "This website is not available.");
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_the_pinned_bytes_and_rotates_only_on_an_explicit_fresh_review() {
    let (k, c) = setup().await;
    let id = make(&c, None).await;
    let base = serve(&k).await;
    let first = review(&c, &id).await;
    let draft = call(&c, "sites.get", json!({"site_id":id})).await;
    assert_eq!(draft["site"]["body"]["form"]["mode"], "chausar");
    let (old, path) = publish(&c, &first).await;
    let url = format!("{base}{path}");
    let next = review(&c, &id).await;
    let r = client().get(&url).send().await.unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["referrer-policy"], "no-referrer");
    assert_eq!(r.headers()["x-robots-tag"], "noindex, nofollow");
    assert!(r.headers()["cache-control"].to_str().unwrap().contains("no-store"));
    let policy = r.headers()["content-security-policy"].to_str().unwrap();
    for directive in [
        "sandbox;",
        "script-src 'none'",
        "frame-ancestors 'none'",
        "form-action 'none'",
        "connect-src 'none'",
    ] {
        assert!(policy.contains(directive), "{directive}");
    }
    let ws = first_workspace(&k);
    let expected = c
        .read(|db| {
            let v = store::version(db, &ws, first["version_id"].as_str().unwrap())?;
            store::files(db, &ws, &v)
        })
        .unwrap();
    assert_eq!(r.bytes().await.unwrap().as_ref(), expected["index.html"]);
    let home = std::str::from_utf8(&expected["index.html"]).unwrap();
    assert!(!home.contains("Send an enquiry") && !home.contains("<form"));
    for path in ["style.css", "hi/index.html"] {
        let b = client().get(format!("{url}{path}")).send().await.unwrap().bytes().await.unwrap();
        assert_eq!(b.as_ref(), expected[path]);
    }
    for bad in [
        "robots.txt",
        "sitemap.xml",
        "unknown.html",
        "index.html%2F..%2Fstyle.css",
        "script.js",
        ".hidden.html",
    ] {
        gone(&format!("{url}{bad}")).await;
    }
    let (live, replacement) = publish(&c, &next).await;
    assert_ne!(replacement, path);
    gone(&url).await;
    assert!(c.call("sites.publish", first.clone()).await.is_err());
    assert!(c.call("sites.unpublish", old).await.is_err());
    let url = format!("{base}{replacement}");
    assert_eq!(client().get(&url).send().await.unwrap().status(), 200);
    call(&c, "sites.unpublish", live).await;
    gone(&url).await;
    assert!(c.call("sites.publish", next).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn rejects_forms_wrong_versions_cross_workspace_and_modified_files() {
    let (_k, c) = setup().await;
    let id = make(&c, None).await;
    let other = make(&c, None).await;
    let form = call(&c, "sites.build", json!({"site_id":id})).await;
    assert!(
        c.call("sites.publish_preview", json!({"site_id":id,"version_id":form["version"]["id"]}))
            .await
            .is_err()
    );
    let mut input = review(&c, &id).await;
    let elsewhere = c.k.ctx(Actor::Owner, Some("elsewhere"));
    assert!(elsewhere.call("sites.publish", input.clone()).await.is_err());
    input["site_id"] = json!(other);
    assert!(c.call("sites.publish", input.clone()).await.is_err());
    input["site_id"] = json!(id);
    let original = input["content"].take();
    input["content"] = json!("incorrect");
    assert!(c.call("sites.publish", input.clone()).await.is_err());
    input["content"] = original;
    c.write(|tx| {
        tx.execute("UPDATE sites_files SET bytes=x'1234'", [])?;
        Ok(())
    })
    .unwrap();
    assert!(c.call("sites.publish", input).await.is_err());
    let state = call(&c, "sites.publication", json!({"site_id":id})).await;
    assert!(state["live"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn standing_grants_do_not_publish_and_only_the_owner_gets_the_address() {
    let (k, c) = setup().await;
    let id = make(&c, None).await;
    let input = review(&c, &id).await;
    call(&c, "permissions.save", json!({"policy":{"title":"All","rule":"allow","scope":{"tools":["*"]}}}))
        .await;
    let a = agent(&k, "ag_site");
    let e = a.call("sites.publish", input.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let approval_id = e.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    let approval = k.db().read(|db| approval::get(db, &approval_id)).unwrap();
    let details = serde_json::to_string(&approval).unwrap();
    assert!(details.contains("Sahyadri Realty") && details.contains("index.html"));
    assert!(call(&c, "sites.publication", json!({"site_id":id})).await["live"].is_null());
    approval::answer(
        &c,
        Answer {
            id: approval_id.clone(),
            approve: true,
            note: None,
            remember: None,
            limits: None,
            input: None,
            seen: Some(testkit::seen(&approval_id)),
        },
    )
    .await
    .unwrap();
    eventually("published after approval", || {
        k.db().read(|db| approval::get(db, &approval_id)).unwrap().state == ApprovalState::Done
    })
    .await;
    let live = call(&c, "sites.publication", json!({"site_id":id})).await;
    let key = json!({"site_id":id,"revision":live["revision"]});
    let member = c.clone().with_actor(Actor::Person { device_id: "dev".into(), role: Role::Member });
    for visitor in [&member, &a] {
        assert!(visitor.call("sites.publication_link", key.clone()).await.is_err());
        assert!(visitor.call("sites.unpublish", key.clone()).await.is_err());
    }
    let link = call(&c, "sites.publication_link", key.clone()).await;
    let token = link["path"].as_str().unwrap().trim_end_matches('/').rsplit('/').next().unwrap();
    let done = k.db().read(|db| approval::get(db, &approval_id)).unwrap();
    assert!(!serde_json::to_string(&done).unwrap().contains(token));
    let base = serve(&k).await;
    call(&c, "sites.archive", json!({"site_id":id})).await;
    gone(&format!("{base}{}", link["path"].as_str().unwrap())).await;
    assert!(c.call("sites.publication_link", key).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_picture_or_moving_the_workspace_stops_public_access() {
    let (k, c) = setup().await;
    let pics = fixture::pictures(&c).await;
    let id = make(&c, Some(&pics)).await;
    let base = serve(&k).await;
    let input = review(&c, &id).await;
    let (_, path) = publish(&c, &input).await;
    let url = format!("{base}{path}");
    assert_eq!(client().get(&url).send().await.unwrap().status(), 200);
    call(&c, "content.asset_archive", json!({"id":pics.living})).await;
    gone(&url).await;
    let live = call(&c, "sites.publication", json!({"site_id":id})).await;
    assert_eq!(live["live"]["available"], false);
    let other = make(&c, None).await;
    let (_, path) = publish(&c, &review(&c, &other).await).await;
    let ws = first_workspace(&k);
    c.write(|tx| hold::put(tx, &ws, hold::Why::PutBack)).unwrap();
    gone(&format!("{base}{path}")).await;
    let list = k.db().read(|db| k.waking(db, &ws)).unwrap();
    k.wake("owner", &ws, &list.content, &hold::Keep { all: true, ids: vec![] }).unwrap();
    gone(&format!("{base}{path}")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_person_cannot_change_a_published_page_in_place() {
    let (k, c) = setup().await;
    let id = make(&c, None).await;
    let (_, path) = publish(&c, &review(&c, &id).await).await;
    k.forget(
        "owner",
        &chausar_kernel::Forget {
            workspace_id: first_workspace(&k),
            record_id: "per_demo".into(),
            names: vec!["Sahyadri Realty".into()],
            ..Default::default()
        },
    )
    .unwrap();
    gone(&format!("{}{path}", serve(&k).await)).await;
    let state = call(&c, "sites.publication", json!({"site_id":id})).await;
    assert!(state["live"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn even_a_consistent_import_cannot_publish_a_form_as_a_links_only_page() {
    let (k, c) = setup().await;
    let site = make(&c, None).await;
    let mut input = review(&c, &site).await;
    let ws = first_workspace(&k);
    let version = input["version_id"].as_str().unwrap();
    let content = c
        .write(|tx| {
            let mut files = store::version(tx, &ws, version)?.files;
            let page = files.iter_mut().find(|f| f.path == "index.html").unwrap();
            let data = b"<!doctype html><html><body><form></form></body></html>";
            page.sha = store::put_file(tx, &ws, data)?;
            page.size = data.len() as u64;
            let manifest = serde_json::to_string(&files).unwrap();
            let digest = chausar_content::site::web::hash(&manifest);
            tx.execute(
                "UPDATE sites_versions SET manifest=?,content=? WHERE id=?",
                [&manifest, &digest, version],
            )?;
            Ok(digest)
        })
        .unwrap();
    assert!(c.call("sites.publish_preview", json!({"site_id":site,"version_id":version})).await.is_err());
    input["content"] = json!(content);
    assert!(c.call("sites.publish", input).await.is_err());
}
