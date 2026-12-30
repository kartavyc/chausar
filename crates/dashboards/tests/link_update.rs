//! A reader sees only the last copy deliberately released to this particular link.
#[path = "link_update/follow.rs"]
mod follow;
use chausar_business::Business;
use chausar_dashboards::{Dashboards, hash};
use chausar_kernel::{
    Autonomy, Code, Ctx, DAY, Kernel, Migration, Module, Op, Setup,
    testkit::{self, agent, owner},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

const REVIEW: &str = "dashboards.update_link_preview";
const UPDATE: &str = "dashboards.update_link";

async fn ok(c: &Ctx, op: &str, v: Value) -> Value {
    c.call(op, v).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn publish(c: &Ctx, id: &Value, protection: Option<&str>) -> Value {
    let mut input = json!({"id":id, "protection":protection});
    input["content"] = ok(c, "dashboards.publish_preview", input.clone()).await["content"].clone();
    ok(c, "dashboards.publish", input).await
}

async fn review(c: &Ctx, id: &Value) -> Value {
    let seen = ok(c, REVIEW, json!({"id":id})).await;
    json!({"id":id, "content":seen["content"]})
}

fn stored(k: &Kernel, link: &Value) -> (String, String, Option<String>) {
    let key = hash(link["token"].as_str().unwrap());
    k.db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT html,reader_pages,code_hash FROM dashboard_shares
                 WHERE token_hash=? AND revoked_at IS NULL",
                [key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap()
}

#[tokio::test]
async fn protected_update_keeps_the_grant_and_only_releases_the_reviewed_report_and_page_targets() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    ok(&c, "objects.create", json!({"type":"customer","fields":{"name":"Private contact","city":"Pune"}}))
        .await;
    let d = ok(
        &c,
        "dashboards.save",
        json!({"title":"First copy","pages":[{"id":"old","title":"Old page",
        "widgets":[{"kind":"text","title":"Headline","options":{"text":"Monday"}}]}]}),
    )
    .await;
    let id = &d["id"];
    let link = publish(&c, id, Some("day")).await;
    let old = stored(&k, &link);
    let stale = review(&c, id).await;
    k.clock().advance(DAY / 2);
    let next = ok(&c,"dashboards.save",json!({"id":id,"version":1,"title":"Second copy","pages":[
        {"id":"new","title":"New page","widgets":[
            {"kind":"text","title":"Headline","options":{"text":"Tuesday"}},
            {"kind":"records","title":"Private list","options":{"columns":["city"]},"query":{"records":{"type":"customer","limit":25}}}
        ]},
        {"id":"more","title":"More","widgets":[{"kind":"text","title":"Extra","options":{"text":"Next appointment"}}]}
    ]})).await;
    assert_eq!(c.call(UPDATE, stale).await.unwrap_err().code, Code::Conflict);
    let seen = ok(&c, REVIEW, json!({"id":id})).await;
    assert_eq!(seen["version"], next["version"]);
    assert_eq!(seen["expires_at"], link["expires_at"]);
    let html = seen["html"].as_str().unwrap();
    assert!(html.contains("Tuesday") && html.contains("Next appointment"));
    for private in [
        "Private list",
        "Private contact",
        "Pune",
        link["token"].as_str().unwrap(),
        link["passcode"].as_str().unwrap(),
        old.2.as_deref().unwrap(),
    ] {
        assert!(!seen.to_string().contains(private));
    }
    let input = json!({"id":id,"content":seen["content"]});
    let other = ok(&c, "workspaces.create", json!({"name":"Other desk","kind":"business"})).await;
    let elsewhere = k.ctx(chausar_kernel::Actor::Owner, other["id"].as_str());
    assert!(elsewhere.call(REVIEW, json!({"id":id})).await.is_err());
    assert!(elsewhere.call(UPDATE, input.clone()).await.is_err());
    assert_eq!(stored(&k, &link), old);
    assert!(c.call("dashboards.publish", input.clone()).await.is_err());
    let create = ok(&c, "dashboards.publish_preview", json!({"id":id})).await;
    assert!(c.call(UPDATE, json!({"id":id,"content":create["content"]})).await.is_err());
    assert_eq!(ok(&c, UPDATE, input.clone()).await, 2);
    let (html, pages, code) = stored(&k, &link);
    assert!(html.contains("Tuesday") && !html.contains("Private list") && !html.contains("Pune"));
    assert!(pages.contains(&hash("new")) && !pages.contains(&hash("old")));
    assert_eq!(code, old.2);
    let receipt: String = k
        .db()
        .read(|db| {
            Ok(db.query_row(
                "SELECT key||summary||request||response FROM receipts WHERE tool=? AND state='confirmed'",
                [UPDATE],
                |r| r.get(0),
            )?)
        })
        .unwrap();
    for private in [
        link["token"].as_str().unwrap(),
        link["passcode"].as_str().unwrap(),
        code.as_deref().unwrap(),
        "Tuesday",
        "Private contact",
    ] {
        assert!(!receipt.contains(private));
    }
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["protected_until"], link["expires_at"]);
    assert_eq!(c.call(UPDATE, input).await.unwrap_err().code, Code::Conflict);
    let expired = review(&c, id).await;
    k.clock().advance(DAY / 2);
    assert!(c.call(UPDATE, expired).await.is_err());
    assert!(c.call(REVIEW, json!({"id":id})).await.is_err());
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["published"], false);
}

#[tokio::test]
async fn data_changes_and_new_grants_need_fresh_review_even_on_the_same_version() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    let d = ok(
        &c,
        "dashboards.save",
        json!({"title":"Totals","pages":[{"title":"Customers",
        "widgets":[{"kind":"stat","title":"People","query":{"type":"customer"}}]}]}),
    )
    .await;
    let id = &d["id"];
    let link = publish(&c, id, None).await;
    let first = stored(&k, &link);
    let stale = review(&c, id).await;
    ok(&c, "objects.create", json!({"type":"customer","fields":{"name":"Sample"}})).await;
    assert_eq!(c.call(UPDATE, stale).await.unwrap_err().code, Code::Conflict);
    assert_eq!(stored(&k, &link), first);
    ok(&c, UPDATE, review(&c, id).await).await;
    assert_ne!(stored(&k, &link), first);
    let same = review(&c, id).await;
    ok(&c, UPDATE, same.clone()).await;
    assert_eq!(c.call(UPDATE, same).await.unwrap_err().code, Code::Conflict);
    let stale = review(&c, id).await;
    ok(&c, "dashboards.unpublish", json!({"id":id})).await;
    assert!(c.call(UPDATE, stale.clone()).await.is_err());
    publish(&c, id, None).await;
    assert_eq!(c.call(UPDATE, stale).await.unwrap_err().code, Code::Conflict);
    ok(&c, "objects.create", json!({"type":"customer","fields":{"name":"Another"}})).await;
    publish(&c, id, None).await;
    let ambiguous = c.call(REVIEW, json!({"id":id})).await.unwrap_err();
    assert_eq!(ambiguous.data.unwrap()["reason"], "multiple_links");
}

#[derive(Default)]
struct Gate {
    skip_validation: AtomicBool,
    fail: AtomicBool,
    pause: AtomicBool,
    entered: Notify,
    resume: Notify,
}
struct Figures(Autonomy, Arc<Gate>);
#[async_trait::async_trait]
impl Module for Figures {
    fn name(&self) -> &'static str {
        "link_figures"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        let gate = self.1.clone();
        s.ops.add(Op::read("money.summary", "Test figures"), move |_: Ctx, _: Value| {
            let gate = gate.clone();
            async move {
                if !gate.skip_validation.swap(false, Ordering::SeqCst)
                    && gate.pause.swap(false, Ordering::SeqCst)
                {
                    gate.entered.notify_one();
                    gate.resume.notified().await;
                }
                if gate.fail.load(Ordering::SeqCst) {
                    return Err(chausar_kernel::Error::invalid("Test source unavailable."));
                }
                Ok(json!({"total":7}))
            }
        });
    }
}

#[tokio::test]
async fn only_the_host_owner_can_update_and_revoking_during_render_wins() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let gate = Arc::new(Gate::default());
        let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(Figures(level, gate.clone()))]).await;
        let c = owner(&k);
        let d = ok(
            &c,
            "dashboards.save",
            json!({"title":"Figures","pages":[{"title":"Today",
            "widgets":[{"kind":"stat","title":"Total","query":{"op":"money.summary"}}]}]}),
        )
        .await;
        let id = &d["id"];
        publish(&c, id, None).await;
        let input = review(&c, id).await;
        for other in [
            agent(&k, "assistant"),
            owner(&k).with_remote_origin(true),
            owner(&k).with_device(Some("paired"), true),
        ] {
            assert!(other.call(REVIEW, json!({"id":id})).await.is_err());
            assert!(other.call(UPDATE, input.clone()).await.is_err());
        }
        let work = async {
            // A second review can finish while the first call is still reading its sources.
            gate.pause.store(true, Ordering::SeqCst);
            let (late, ()) = tokio::join!(c.call(UPDATE, input.clone()), async {
                gate.entered.notified().await;
                ok(&c, UPDATE, input.clone()).await;
                gate.resume.notify_one();
            });
            assert_eq!(late.unwrap_err().code, Code::Conflict);
            let fresh = review(&c, id).await;
            gate.pause.store(true, Ordering::SeqCst);
            let (result, ()) = tokio::join!(c.call(UPDATE, fresh), async {
                gate.entered.notified().await;
                ok(&c, "dashboards.unpublish", json!({"id":id})).await;
                gate.resume.notify_one();
            });
            assert!(result.is_err());
        };
        tokio::time::timeout(std::time::Duration::from_secs(10), work).await.unwrap();
        assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["published"], false);
    }
}
