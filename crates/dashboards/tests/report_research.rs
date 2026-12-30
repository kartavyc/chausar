//! Evidence checks are request inputs, not links in the saved report.
use chausar_business::Business;
use chausar_dashboards::Dashboards;
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Migration, Module, Op, Setup,
    testkit::{self, START, agent, owner},
};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const PREVIEW: &str = "dashboards.report_preview";
const SAVE: &str = "dashboards.report_save";
const LABEL: &str =
    r"- Page 2 · Source · Saved evidence · Paper \[stock\] · Captured on 2026-01-05 10:00 · Asia/Kolkata";

async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn board(c: &Ctx) -> Value {
    ok(c, "dashboards.save", json!({"title":"Press","pages":[{"title":"Work","widgets":[]}]})).await
}

async fn rejected(c: &Ctx, op: &str, input: Value) {
    let e = c.call(op, input).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert_eq!(e.data, Some(json!({"source":"research"})));
}

#[tokio::test]
async fn exact_local_sources_only_and_frozen_reports_need_no_access_afterwards() {
    let k = testkit::kernel(vec![Box::new(Business), Box::new(Dashboards)]).await;
    let c = owner(&k);
    let id = board(&c).await["id"].clone();
    let other = ok(&c, "workspaces.create", json!({"name":"Other shop","kind":"business"})).await;
    let quote =
        json!({"type":"evidence","fields":{"title":"Paper [stock]","kind":"document","captured_at":START}});
    let local = ok(&c, "objects.create", quote.clone()).await;
    let abroad = ok(&k.ctx(Actor::Owner, other["id"].as_str()), "objects.create", quote).await;
    let customer =
        ok(&c, "objects.create", json!({"type":"customer","fields":{"name":"Paper [stock]"}})).await;
    let pick = json!({"id":local["id"],"version":local["version"]});
    let preview = json!({"format":"markdown","body":LABEL,"research":[pick]});
    ok(&c, PREVIEW, preview.clone()).await;
    let second =
        ok(&c, "objects.create", json!({"type":"evidence","fields":{"title":"Ink","kind":"receipt"}})).await;
    let mut pair = preview.clone();
    pair["research"] = json!([pick, {"id":second["id"], "version":second["version"]}]);
    rejected(&c, PREVIEW, pair.clone()).await;
    pair["body"] =
        json!(format!("{LABEL}\n- Saved evidence · Ink · Updated on 2026-01-05 10:00 · Asia/Kolkata"));
    ok(&c, PREVIEW, pair.clone()).await;
    pair["research"].as_array_mut().unwrap().reverse();
    rejected(&c, PREVIEW, pair).await;
    let mut save = preview.clone();
    save["id"] = id.clone();
    save["version"] = json!(1);
    save["title"] = json!("Costs");
    for wrong in [abroad["id"].clone(), customer["id"].clone(), json!("missing")] {
        let mut input = save.clone();
        input["research"][0]["id"] = wrong;
        rejected(&c, SAVE, input).await;
    }
    for wrong in [
        LABEL.replace("Paper", "Ink"),
        LABEL.replace("10:00", "10:01"),
        LABEL.replace("Captured", "Updated"),
        LABEL.replace("Asia/Kolkata", "UTC"),
    ] {
        let mut input = preview.clone();
        input["body"] = json!(wrong);
        rejected(&c, PREVIEW, input).await;
    }
    for wrong in [json!([]), json!([pick, pick]), json!([pick, pick, pick, pick, pick, pick])] {
        let mut input = preview.clone();
        input["research"] = wrong;
        assert!(c.call(PREVIEW, input).await.is_err());
    }
    let mut html = preview.clone();
    html["format"] = json!("html");
    assert!(c.call(PREVIEW, html).await.is_err());
    // Even an edit to a different field invalidates the reviewed version.
    let next = ok(&c, "objects.update", json!({"id":local["id"],"fields":{"kind":"other"}})).await;
    rejected(&c, PREVIEW, preview).await;
    rejected(&c, SAVE, save.clone()).await;
    assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 1);
    save["research"][0]["version"] = next["version"].clone();
    let saved = ok(&c, SAVE, save.clone()).await;
    assert_eq!(saved["version"], 2);
    save["page"] = saved["pages"][1]["id"].clone();
    save["version"] = json!(2);
    save["title"] = json!("New costs");
    ok(&c, "objects.archive", json!({"id":local["id"]})).await;
    rejected(&c, SAVE, save.clone()).await;
    for op in ["dashboards.get", "dashboards.export", "dashboards.publish_preview"] {
        let text = ok(&c, op, json!({"id":id})).await.to_string();
        assert!(text.contains("Page 2"));
        assert!(!text.contains(local["id"].as_str().unwrap()));
    }
    save.as_object_mut().unwrap().remove("research");
    assert_eq!(ok(&c, SAVE, save).await["version"], 3);
}

// Simulate a real commit between a successful local read and the writer lock.
// The second read must see the change, even when the label stays identical.
struct Racing(Arc<AtomicUsize>, Autonomy);
#[async_trait::async_trait]
impl Module for Racing {
    fn name(&self) -> &'static str {
        "shop"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.1;
        s.autonomy(move |_, _, _| Ok(level));
        let calls = self.0.clone();
        s.ops.add(Op::read("objects.get", "Test evidence"), move |c: Ctx, i: Value| {
            let calls = calls.clone();
            async move {
                assert!(matches!(c.actor, Actor::Owner));
                assert_eq!(i, json!({"id":"proof"}));
                let before = calls.fetch_add(1, Ordering::SeqCst);
                let ws = c.workspace()?;
                if before == 0 {
                    c.write(|tx| {
                        tx.execute("UPDATE workspaces SET name='Changed' WHERE id=?", [ws])?;
                        Ok(())
                    })?;
                }
                Ok(json!({"workspace_id":ws,"id":"proof","type":"evidence","title":"Paper","fields":{},
                    "updated_at":START,"version":before+1,"archived":false}))
            }
        });
    }
}

#[tokio::test]
async fn an_owner_save_cannot_race_a_changed_source_or_be_replayed_by_an_agent() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let calls = Arc::new(AtomicUsize::new(0));
        let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(Racing(calls.clone(), level))]).await;
        let c = owner(&k);
        let a = agent(&k, "shop");
        let id = board(&c).await["id"].clone();
        let mut input = json!({"format":"markdown","body":"- सहेजा गया सबूत · Paper · 2026-01-05 10:00 को बदला गया · Asia/Kolkata","research":[{"id":"proof","version":1}]});
        assert!(a.call(PREVIEW, input.clone()).await.is_err());
        input["id"] = id.clone();
        input["version"] = json!(1);
        input["title"] = json!("Paper");
        assert!(a.call(SAVE, input.clone()).await.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        rejected(&c, SAVE, input).await;
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 1);
    }
}
