//! What the owner reads before a dashboard is shared, kept on a schedule or watched: every name and
//! number on the page, who can read it, and what then runs by itself (docs/design/what-a-yes-covers.md).
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::testkit::{self, agent, owner};
use chausar_kernel::{Code, Ctx};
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
async fn shown(c: &Ctx, op: &str, input: &Value) -> Vec<(String, String, Option<String>)> {
    let (_, f) = c.facts(op, input).await.unwrap();
    assert!(f.unread.is_none(), "{op}: {:?}", f.unread);
    f.shown.into_iter().map(|s| (s.label, s.text, s.before)).collect()
}
fn line(all: &[(String, String, Option<String>)], label: &str) -> String {
    all.iter().find(|s| s.0 == label).map(|s| s.1.clone()).unwrap_or_else(|| panic!("no {label} in {all:?}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn sharing_shows_every_name_and_number_and_a_changed_page_is_asked_again() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let cust =
        ok(&me, "objects.create", json!({"type": "customer", "fields": {"name": "Asha Traders"}})).await;
    sale(&me, &cust, 500_000).await;
    let t = ok(&me, "dashboards.templates", json!({})).await;
    let d = ok(&me, "dashboards.from_template", json!({"template": t[0]["id"]})).await;
    let id = d["id"].clone();
    let preview = ok(&me, "dashboards.publish_preview", json!({"id": id})).await;
    let input = json!({"id": id, "content": preview["content"]});
    let a = agent(&k, "agt_1");
    let q = shown(&a, "dashboards.publish", &input).await;
    assert_eq!(line(&q, "The dashboard"), d["title"].as_str().unwrap());
    assert_eq!(line(&q, "Who can read it"), chausar_dashboards::AUDIENCE);
    let page = line(&q, "On the page");
    // Every word of the published page is in the question, in order.
    let html = preview["html"].as_str().unwrap();
    assert!(page.contains(d["title"].as_str().unwrap()), "{page}");
    assert!(html.contains("reader-state"));
    assert!(!page.contains("#reader-state") && !page.contains("getElementById"));
    // All but the time it is made, which the yes does not tie.
    for w in chausar_dashboards::yes::words(html).lines().filter(|l| !l.contains(" as of ")) {
        assert!(page.contains(w), "{w} is on the page but not in the question:\n{page}");
    }
    assert!(!page.contains('<') && !page.contains("&amp;"), "{page}");
    // The agent asks; a sale changes the page before the yes: nothing is published.
    let e = a.call("dashboards.publish", input.clone()).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let approval = e.data.unwrap()["approval_id"].as_str().unwrap().to_string();
    let q = ok(&me, "approvals.get", json!({"id": approval})).await;
    sale(&me, &cust, 70_000).await;
    let r = me
        .call("approvals.answer", json!({"id": approval, "approve": true, "seen": q["facts"]["bound"]}))
        .await;
    assert!(r.is_err(), "the yes was to the page as it was");
    let n: i64 =
        k.db().read(|c| Ok(c.query_row("SELECT count(*) FROM dashboard_shares", [], |r| r.get(0))?)).unwrap();
    assert_eq!(n, 0);
    // An old preview is not asked about at all.
    let (_, f) = a.facts("dashboards.publish", &input).await.unwrap();
    assert!(f.unread.is_some_and(|e| e.code == Code::Conflict));
}

#[tokio::test(flavor = "multi_thread")]
async fn keeping_numbers_and_watching_one_say_what_runs_and_what_it_raises() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let me = owner(&k);
    let t = ok(&me, "dashboards.templates", json!({})).await;
    let d = ok(&me, "dashboards.from_template", json!({"template": t[0]["id"]})).await;
    let other = ok(&me, "dashboards.from_template", json!({"template": t[0]["id"]})).await;
    let id = d["id"].clone();
    let w = d["pages"][0]["widgets"][0].clone();
    let alert = json!({"widget_id": w["id"], "title": "Takings low", "op": "lt", "value": 100000});
    let a = agent(&k, "agt_1");
    let q = shown(&a, "dashboards.alert_save", &json!({"id": id, "alert": alert})).await;
    assert_eq!(line(&q, "Alert"), "Takings low");
    assert_eq!(
        line(&q, "Raises a notice"),
        format!("When \"{}\" is less than 100000", w["title"].as_str().unwrap())
    );
    assert!(line(&q, "Looked at").starts_with("Only when somebody keeps its numbers"));
    let saved = ok(&me, "dashboards.alert_save", json!({"id": id, "alert": alert})).await;
    // A change says from what to what.
    let mut changed = alert.clone();
    changed["id"] = saved["id"].clone();
    changed["value"] = json!(5);
    let q = shown(&a, "dashboards.alert_save", &json!({"id": id, "alert": changed})).await;
    let r = q.iter().find(|s| s.0 == "Raises a notice").unwrap();
    assert!(
        r.2.as_deref().is_some_and(|b| b.ends_with("less than 100000")) && r.1.ends_with("less than 5"),
        "{r:?}"
    );
    // The same alert named from another dashboard is refused, asked or not.
    let theirs = json!({"id": other["id"], "alert": {"id": saved["id"], "widget_id": other["pages"][0]["widgets"][0]["id"], "title": "x", "op": "gt", "value": 1}});
    let (_, f) = a.facts("dashboards.alert_save", &theirs).await.unwrap();
    assert!(f.unread.is_some());
    assert!(me.call("dashboards.alert_save", theirs).await.is_err());
    // Keeping its numbers every day: from what to what, each figure, and the notice it may raise.
    let q = shown(&a, "dashboards.schedule", &json!({"id": id, "every": "daily"})).await;
    assert_eq!(line(&q, "Keeps its numbers now"), "Only when somebody asks");
    assert_eq!(line(&q, "From your yes"), "Every day");
    assert_eq!(line(&q, "Alert"), "Takings low");
    assert!(line(&q, "Each time").contains(w["title"].as_str().unwrap()));
    assert_eq!(
        line(&q, "Raises a notice"),
        format!("When \"{}\" is less than 100000", w["title"].as_str().unwrap())
    );
    let (_, f) = a.facts("dashboards.schedule", &json!({"id": id, "every": "hourly"})).await.unwrap();
    assert!(f.unread.is_some(), "only daily or weekly is asked about");
}
