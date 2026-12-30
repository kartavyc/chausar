//! Agent tables reserve their structure, never a row or a permission.
use chausar_business::Business;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Module, Role, Setup, testkit};
use serde_json::{Value, json};

const SAVE: &str = "objects.type_save";
fn table(name: &str) -> Value {
    json!({"name": name, "title": "Booking", "plural":"Bookings", "title_field":"name",
        "fields":[{"key":"name","title":"Name","kind":"text"}], "agent_owned":true})
}
async fn denied(c: &Ctx, mut proposal: Value) {
    proposal["schema_agent_id"] = json!("agt_other");
    assert_eq!(c.call(SAVE, proposal.clone()).await.unwrap_err().code, Code::InvalidInput);
    proposal.as_object_mut().unwrap().remove("schema_agent_id");
    proposal["origin"] = json!("agent:agt_other");
    proposal["agent_owned"] = json!(false);
    let e = c.call(SAVE, proposal).await.unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
}

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let l = self.0;
        s.autonomy(move |_, _, _| Ok(l));
    }
}

#[tokio::test]
async fn other_writers_can_add_and_edit_records_but_cannot_change_the_table() {
    for l in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let k = testkit::kernel(vec![Box::new(Business), Box::new(Level(l))]).await;
        let ws = testkit::first_workspace(&k);
        let maker = testkit::agent(&k, "agt_maker");
        let other = testkit::agent(&k, "agt_other");
        let me = testkit::owner(&k);
        let member = k.ctx(Actor::Person { device_id: "dev_x".into(), role: Role::Member }, Some(&ws));
        let mut create = table("booking");
        create["origin"] = json!("agent:agt_other");
        let saved = match maker.call(SAVE, create.clone()).await {
            Ok(t) => t,
            Err(e) if e.code == Code::ApprovalRequired => {
                let id = e.data.unwrap()["approval_id"].clone();
                let q = me.call("approvals.get", json!({"id":id})).await.unwrap();
                assert!(q["facts"]["shown"].to_string().contains("Only the creating agent"));
                me.call("approvals.answer", json!({"id":id, "approve":true, "seen":q["facts"]["bound"]}))
                    .await
                    .unwrap();
                let mut t = None;
                for _ in 0..100 {
                    if let Ok(v) = me.call("objects.type_get", json!({"name":"booking"})).await {
                        t = Some(v);
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                t.expect("approved creation ran as its agent")
            }
            Err(e) => panic!("{e:?}"),
        };
        assert_eq!(saved["schema_agent_id"], "agt_maker");
        assert_eq!(saved["origin"], "agent:agt_maker");
        let target = json!({"workspace_id":ws, "table":"booking", "creator_id":"agt_maker",
            "creator_name":"Maker", "version":1, "restore":false});
        for who in [&maker, &other, &member] {
            for (name, input) in [
                ("objects.preview_table_archive", target.clone()),
                ("objects.set_table_archive", json!({"target":target,"revision":"old"})),
            ] {
                assert!(who.call(name, input).await.is_err());
            }
        }
        let mut change = table("booking");
        change["agent_owned"] = json!(false);
        change["plural"] = json!("Reservations");
        change["version"] = json!(1);
        denied(&other, change.clone()).await;
        denied(&member, change.clone()).await;
        denied(&k.ctx(Actor::system("other"), Some(&ws)), change.clone()).await;
        if l != Autonomy::Autonomous {
            continue;
        }
        let row =
            other.call("objects.create", json!({"type":"booking","fields":{"name":"Visit"}})).await.unwrap();
        let changed = other
            .call(
                "objects.update",
                json!({"id":row["id"], "version":row["version"], "fields":{"name":"Trip"}}),
            )
            .await
            .unwrap();
        assert_eq!(changed["title"], "Trip");
        let latest = maker.call(SAVE, change.clone()).await.unwrap();
        assert_eq!(latest["schema_agent_id"], "agt_maker");
        assert_eq!(me.call(SAVE, change.clone()).await.unwrap_err().code, Code::Conflict);
        change["version"] = Value::Null;
        assert_eq!(maker.call(SAVE, change.clone()).await.unwrap_err().code, Code::Conflict);
        change["version"] = latest["version"].clone();
        change["managed_by"] = json!("market");
        assert_eq!(maker.call(SAVE, change.clone()).await.unwrap_err().code, Code::InvalidInput);
        change["managed_by"] = Value::Null;
        change["fields"][0]["written_by"] = json!("agent:agt_maker");
        assert_eq!(maker.call(SAVE, change.clone()).await.unwrap_err().code, Code::ApprovalRequired);
        assert_eq!(me.call(SAVE, change).await.unwrap()["schema_agent_id"], "agt_maker");
    }
}

#[tokio::test]
async fn only_an_agent_making_a_new_table_can_choose_this() {
    let k = testkit::kernel(vec![Box::new(Business)]).await;
    let me = testkit::owner(&k);
    let a = testkit::agent(&k, "agt_x");
    assert_eq!(me.call(SAVE, table("booking")).await.unwrap_err().code, Code::Denied);
    // Customer changes require owner review before ordinary schema checks.
    assert_eq!(a.call(SAVE, table("customer")).await.unwrap_err().code, Code::Denied);
    assert_eq!(a.call(SAVE, table("project")).await.unwrap_err().code, Code::Conflict);
    let mut shared = table("booking");
    shared.as_object_mut().unwrap().remove("agent_owned");
    shared["origin"] = json!("agent:agt_x");
    let t = a.call(SAVE, shared.clone()).await.unwrap();
    assert!(t.get("schema_agent_id").is_none());
    assert_eq!(a.call(SAVE, table("booking")).await.unwrap_err().code, Code::Conflict);
    assert_eq!(testkit::agent(&k, "agt_y").call(SAVE, shared).await.unwrap()["version"], 2);
}
