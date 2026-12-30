//! Safety review, finding 13 (dashboards): a yes to publishing is a yes to one page. The call names
//! the page by a mark of its content, says who can see it, and is refused if the page changed
//! after it was shown, including between the owner's yes and the publishing.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx, Kernel};
use serde_json::{Value, json};

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}
async fn sale(c: &Ctx, cust: &Value, minor: i64) {
    let inv = ok(
        c,
        "money.invoice_create",
        json!({"customer": cust["id"], "lines": [{"description": "Work", "unit_minor": minor}]}),
    )
    .await;
    ok(c, "money.invoice_issue", json!({"id": inv["id"]})).await;
}
fn shares(k: &Kernel) -> i64 {
    k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM dashboard_shares", [], |r| r.get(0))?)).unwrap()
}

#[tokio::test]
async fn what_was_shown_is_what_is_published() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let cust = ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha"}})).await;
    sale(&me, &cust, 500_000).await;
    let t = ok(&me, "dashboards.templates", json!({})).await;
    let d = ok(&me, "dashboards.from_template", json!({"template": t[0]["id"]})).await;
    let id = d["id"].clone();

    let e = me.call("dashboards.publish", json!({"id": id})).await.expect_err("no content");
    assert_eq!(e.code, Code::InvalidInput, "publishing needs the page it was shown");

    let first = ok(&me, "dashboards.publish_preview", json!({"id": id})).await;
    assert!(first["audience"].as_str().unwrap().contains("Anyone who has the link"));
    assert_eq!(
        first["content"],
        ok(&me, "dashboards.publish_preview", json!({"id": id})).await["content"],
        "the mark is stable"
    );

    sale(&me, &cust, 70_000).await;
    let e = me
        .call("dashboards.publish", json!({"id": id, "content": first["content"]}))
        .await
        .expect_err("changed");
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert_eq!(shares(&k), 0);

    let now = ok(&me, "dashboards.publish_preview", json!({"id": id})).await;
    assert_ne!(now["content"], first["content"]);
    let p = ok(&me, "dashboards.publish", json!({"id": id, "content": now["content"]})).await;
    assert!(p["audience"].as_str().unwrap().contains("Anyone who has the link"));
    assert_eq!(shares(&k), 1);
}

#[tokio::test]
async fn republishing_the_same_figures_after_revocation_issues_a_working_new_link() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let d = ok(&me, "dashboards.from_template", json!({"template": "customers"})).await;
    let id = &d["id"];
    let preview = ok(&me, "dashboards.publish_preview", json!({"id": id})).await;
    let input = json!({"id":id, "content":preview["content"]});
    let first = ok(&me, "dashboards.publish", input.clone()).await;
    ok(&me, "dashboards.unpublish", json!({"id":id})).await;
    let stale = me.call("dashboards.publish", input).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    let preview = ok(&me, "dashboards.publish_preview", json!({"id": id})).await;
    let input = json!({"id":id, "content":preview["content"]});
    let new = ok(&me, "dashboards.publish", input.clone()).await;
    assert_eq!(shares(&k), 2);
    let frozen: String = k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT html FROM dashboard_shares WHERE revoked_at IS NULL", [], |row| {
                row.get(0)
            })?)
        })
        .unwrap();
    assert!(frozen.contains("og:title") && frozen.contains("twitter:card"));
    let live =
        |p: &Value| {
            let hash = chausar_dashboards::hash(p["token"].as_str().unwrap());
            k.db()
                .read(|c| {
                    Ok(c.query_row(
            "SELECT EXISTS(SELECT 1 FROM dashboard_shares WHERE token_hash=? AND revoked_at IS NULL)",
            [hash], |r| r.get::<_,bool>(0))?)
                })
                .unwrap()
        };
    assert!(!live(&first));
    assert!(live(&new));
    let repeated = me.call("dashboards.publish", input).await.unwrap_err();
    assert_eq!(repeated.code, Code::Conflict);
    assert_eq!(shares(&k), 2);
    let frozen: String = k
        .db()
        .read(|db| {
            Ok(db.query_row("SELECT html FROM dashboard_shares WHERE revoked_at IS NULL", [], |row| {
                row.get(0)
            })?)
        })
        .unwrap();
    assert!(frozen.contains("og:title") && frozen.contains("twitter:card"));
}

#[tokio::test]
async fn a_yes_does_not_cover_a_changed_page() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let (me, bot) = (owner(&k), agent(&k, "agt_x"));
    let cust = ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha"}})).await;
    sale(&me, &cust, 500_000).await;
    let t = ok(&me, "dashboards.templates", json!({})).await;
    let id = ok(&me, "dashboards.from_template", json!({"template": t[0]["id"]})).await["id"].clone();

    let content = ok(&bot, "dashboards.publish_preview", json!({"id": id})).await["content"].clone();
    let e = bot.call("dashboards.publish", json!({"id": id, "content": content})).await.expect_err("asks");
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let a = e.data.unwrap()["approval_id"].clone();
    let asked = ok(&me, "approvals.get", json!({"id": a})).await;
    assert!(asked["summary"].as_str().unwrap().contains("anyone who has the link"), "{asked}");

    // The numbers change after the agent asked and before the owner says yes.
    sale(&me, &cust, 70_000).await;
    // The owner's yes names the page they read; it changed since, so the yes is refused at once.
    let e = me
        .call(
            "approvals.answer",
            json!({"id": a, "seen": chausar_kernel::testkit::seen(&a), "approve": true}),
        )
        .await
        .expect_err("changed since it was read");
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    // The page it was asked about is gone, so it is not asked again either.
    assert!(e.message.contains("changed since it was shown for sharing"), "{e:?}");
    assert_eq!(ok_state(&k, a.as_str().unwrap()), "pending", "nothing ran");
    assert_eq!(shares(&k), 0, "the changed page was not published");
}

fn ok_state(k: &Kernel, id: &str) -> String {
    k.db().read(|c| Ok(c.query_row("SELECT state FROM approvals WHERE id=?", [id], |r| r.get(0))?)).unwrap()
}

#[tokio::test]
async fn passcode_is_bound_to_the_page_and_duration_and_checked_on_every_read() {
    use chausar_kernel::DAY;
    use chausar_server::Routes;
    use std::net::SocketAddr;
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let bot = agent(&k, "agt_x");
    let d = ok(&me, "dashboards.from_template", json!({"template":"customers"})).await;
    let id = &d["id"];
    let start = json!({"id":id,"protection":"day"});
    let seen = ok(&me, "dashboards.publish_preview", start.clone()).await;
    assert_eq!(bot.call("dashboards.publish_preview", start).await.unwrap_err().code, Code::Denied);
    for invalid in [Value::Null, json!("week"), json!("month")] {
        let wrong = json!({"id":id, "content":seen["content"], "protection":invalid});
        assert_eq!(me.call("dashboards.publish", wrong).await.unwrap_err().code, Code::Conflict);
    }
    let input = json!({"id":id,"content":seen["content"],"protection":"day"});
    let issued = ok(&me, "dashboards.publish", input.clone()).await;
    assert_eq!(issued["expires_at"], k.now() + DAY);
    let key = issued["passcode"].as_str().unwrap();
    let page = issued["path"].as_str().unwrap();
    assert!(!page.contains(key));
    assert_eq!(ok(&me, "dashboards.get", json!({"id":id})).await["protected_until"], issued["expires_at"]);
    let saved: String = k
        .db()
        .read(|db| Ok(db.query_row("SELECT code_hash FROM dashboard_shares", [], |r| r.get(0))?))
        .unwrap();
    assert_ne!(saved, key);
    let public = ok(&me, "dashboards.publish_preview", json!({"id":id})).await;
    let attempt = json!({"id":id,"content":public["content"]});
    assert_eq!(me.call("dashboards.publish", attempt).await.unwrap_err().code, Code::Conflict);
    assert_eq!(shares(&k), 1);

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let root = format!("http://{}", listener.local_addr().unwrap());
    let app = Dashboards.routes(&k).into_make_service_with_connect_info::<SocketAddr>();
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = reqwest::Client::new();
    let url = format!("{root}{page}");
    let check = |url: &str, code: &str| {
        client
            .post(url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .body(format!("passcode={code}"))
            .send()
    };
    let response = client.get(&url).send().await.unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["referrer-policy"], "no-referrer");
    let locked = response.text().await.unwrap();
    assert!(locked.contains("Private dashboard"));
    assert!(!locked.contains("og:title") && !locked.contains("twitter:title"));
    assert!(!locked.contains("By city") && !locked.contains(key));
    assert_eq!(check(&url, "wrong").await.unwrap().status(), 403);
    let opened = check(&url, &key.to_lowercase()).await.unwrap();
    assert_eq!(opened.status(), 200);
    assert!(opened.text().await.unwrap().contains("By city"));
    assert_eq!(client.get(&url).send().await.unwrap().text().await.unwrap(), locked);
    k.clock().advance(DAY);
    assert_eq!(check(&url, key).await.unwrap().status(), 404);
    assert_eq!(client.get(&url).send().await.unwrap().status(), 404);
    assert_eq!(ok(&me, "dashboards.get", json!({"id":id})).await["published"], false);
    assert_eq!(me.call("dashboards.publish", input).await.unwrap_err().code, Code::Conflict);
    let fresh = ok(&me, "dashboards.publish_preview", json!({"id":id,"protection":"week"})).await;
    let another =
        ok(&me, "dashboards.publish", json!({"id":id,"content":fresh["content"],"protection":"week"})).await;
    let new_url = format!("{root}{}", another["path"].as_str().unwrap());
    assert_eq!(check(&new_url, key).await.unwrap().status(), 403);
    let new_key = another["passcode"].as_str().unwrap();
    assert_eq!(check(&new_url, new_key).await.unwrap().status(), 200);
    ok(&me, "dashboards.unpublish", json!({"id":id})).await;
    assert_eq!(check(&new_url, new_key).await.unwrap().status(), 404);
    server.abort();
}

#[tokio::test]
async fn agent_can_ask_again_after_the_owner_revokes_and_previews_afresh() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let bot = agent(&k, "agt_x");
    let d = ok(&me, "dashboards.from_template", json!({"template":"customers"})).await;
    let id = &d["id"];
    let start = ok(&me, "dashboards.publish_preview", json!({"id":id})).await;
    ok(&me, "dashboards.publish", json!({"id":id,"content":start["content"]})).await;
    ok(&me, "dashboards.unpublish", json!({"id":id})).await;
    let preview = ok(&bot, "dashboards.publish_preview", json!({"id":id})).await;
    let input = json!({"id":id,"content":preview["content"]});
    let (_, f) = bot.facts("dashboards.publish", &input).await.unwrap();
    assert!(f.unread.is_none(), "{f:?}");
    let err = bot.call("dashboards.publish", input).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired);
    let a = err.data.unwrap()["approval_id"].clone();
    k.clock().advance(2 * chausar_kernel::MINUTE);
    ok(&me, "approvals.answer", json!({"id":a,"seen":testkit::seen(&a),"approve":true})).await;
    testkit::eventually("the newly approved report is published", || shares(&k) == 2).await;
}
