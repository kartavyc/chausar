use super::*;
use chausar_kernel::{Autonomy, Module, Reach, Setup, people::Theirs};

pub(super) struct Level(pub Autonomy);

impl Module for Level {
    fn name(&self) -> &'static str {
        "level"
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

const LEVELS: [Autonomy; 4] =
    [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous];

fn consent(address: Option<&str>, customer: &str, granted: bool) -> Value {
    json!({
        "address":address, "about":{"type":"customer","id":customer},
        "purpose":"service","channel":"call","granted":granted,
        "evidence":{"given_by":"person","source":"fictional form",
            "text":if granted {"Call once"} else {"Stop"}}
    })
}

#[tokio::test]
async fn a_customer_withdrawal_blocks_the_reviewed_number_and_the_final_post() {
    for level in LEVELS {
        let f = Fixture::at_level(level).await;
        let c = &f.owner;
        let grant = consent(Some(PEER), "one", true);
        c.call("consent.record", grant.clone()).await.unwrap();
        let q = f.quote().await;
        c.call("consent.record", consent(None, "one", false)).await.unwrap();
        assert_eq!(c.call("phone.speak", q).await.unwrap_err().code, Code::Denied);
        assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Denied);
        assert!(f.sim.lock().unwrap().posts.is_empty());

        c.k.clock().advance(MINUTE);
        c.call("consent.record", grant).await.unwrap();
        let mut m = f.message();
        m["incoming_sid"] = json!(IN);
        let q = c.call("phone.review", m).await.unwrap();
        // During approval, after the first check and before the final dispatch guard.
        let mut stop = consent(None, "one", false);
        stop["purpose"] = json!("*");
        stop["channel"] = Value::Null;
        f.sim.lock().unwrap().withdraw_on_price = Some((c.clone(), stop));
        assert_eq!(c.call("phone.speak", q).await.unwrap_err().code, Code::Denied);
        let failed = c.call("receipts.list", json!({"state":"failed"})).await.unwrap();
        assert_eq!(failed[0]["tool"], "phone.speak");
        assert!(f.sim.lock().unwrap().posts.is_empty());
    }
}

#[tokio::test]
async fn only_refusals_follow_direct_customer_links() {
    for level in LEVELS {
        let f = Fixture::at_level(level).await;
        let c = &f.owner;
        let record = |v| c.call("consent.record", v);
        record(consent(Some(PEER), "one", true)).await.unwrap();
        record(consent(Some(PEER), "two", true)).await.unwrap();
        f.record(true).await;
        let mut other_type = consent(None, "one", false);
        other_type["about"]["type"] = json!("invoice");
        record(other_type).await.unwrap();
        // A second number shared with another customer does not link that customer to PEER.
        record(consent(Some("+12025550103"), "one", true)).await.unwrap();
        record(consent(Some("+12025550103"), "other", true)).await.unwrap();
        record(consent(None, "other", false)).await.unwrap();
        let mut sms = consent(None, "one", false);
        sms["channel"] = json!("sms");
        record(sms).await.unwrap();
        let other =
            c.call("workspaces.create", json!({"name":"Fictional shop","kind":"business"})).await.unwrap();
        let other = c.k.ctx(Actor::Owner, other["id"].as_str());
        other.call("consent.record", consent(None, "one", false)).await.unwrap();
        let q = f.quote().await;
        record(consent(None, "one", false)).await.unwrap();
        c.k.clock().advance(MINUTE);
        record(consent(None, "one", true)).await.unwrap();
        record(consent(Some("+12025550103"), "one", true)).await.unwrap();
        assert_eq!(c.call("phone.speak", q).await.unwrap_err().code, Code::Denied);
        assert_eq!(c.call("phone.review", f.message()).await.unwrap_err().code, Code::Denied);
        assert!(f.sim.lock().unwrap().posts.is_empty());
        f.record(true).await;
        f.quote().await;
    }
}

#[tokio::test]
async fn only_the_owner_can_read_call_details_or_settlement_notes() {
    for level in LEVELS {
        let f = Fixture::at_level(level).await;
        let c = &f.owner;
        let k = &c.k;
        let ws = Some(c.workspace().unwrap());
        let readers = [
            k.ctx(Actor::Person { role: Role::Viewer, device_id: "viewer".into() }, ws),
            k.ctx(Actor::Person { role: Role::Member, device_id: "member".into() }, ws),
            testkit::agent(k, "fiction"),
            k.ctx(
                Actor::Workflow {
                    workflow_id: "flow".into(),
                    run_id: "run".into(),
                    step: None,
                    reach: Some(Reach { autonomy: level, agents: vec![], tools: None, author: None }),
                },
                ws,
            ),
        ];
        f.record(true).await;
        let q = f.quote().await;
        for reader in &readers {
            assert_eq!(reader.autonomy().unwrap(), level);
            assert_eq!(reader.call("phone.speak", q.clone()).await.unwrap_err().code, Code::Denied);
        }
        assert!(f.sim.lock().unwrap().posts.is_empty());
        let call = c.call("phone.speak", q).await.unwrap();
        f.sim.lock().unwrap().uncertain = true;
        let err = c.call("phone.end", call["parties"].clone()).await.unwrap_err();
        assert_eq!(err.code, Code::Uncertain);
        let id = err.data.unwrap()["receipt_id"].clone();
        let note = "fictional private observation";
        let settle = json!({"id":id,"happened":true,"note":note});
        let receipts = c.call("receipts.list", json!({})).await.unwrap();
        assert_eq!(receipts.as_array().unwrap().len(), 2);
        for reader in &readers {
            assert!(reader.call("receipts.settle", settle.clone()).await.is_err());
            let listed = reader.call("receipts.list", json!({})).await.unwrap();
            assert_eq!(listed.as_array().unwrap().len(), 2);
            for full in receipts.as_array().unwrap() {
                assert_eq!(full["request"]["to"], PEER);
                let input = json!({"id":full["id"]});
                assert_eq!(c.call("receipts.get", input.clone()).await.unwrap(), *full);
                let row = reader.call("receipts.get", input).await.unwrap();
                assert!(listed.as_array().unwrap().contains(&row));
                assert_eq!(row["state"], full["state"]);
                assert_eq!(row["tool"], full["tool"]);
                assert_eq!(row["request"], json!({}));
                assert_eq!(row["key"], "");
                assert!(row["response"].is_null() && row["error"].is_null());
                for secret in [LINE, PEER, OUT, "0.0130"] {
                    assert!(!row.to_string().contains(secret));
                }
            }
        }
        let settled = c.call("receipts.settle", settle).await.unwrap();
        assert_eq!(settled["request"]["sid"], OUT);
        assert_eq!(settled["state"], "confirmed");
        assert_eq!(f.recent().await["unresolved"], false);
        let file = k.home().root().join("phone-test.chausar");
        let packed = chausar_server::transfer::pack::export(k, c.workspace().unwrap(), None, &file).unwrap();
        assert!(!packed.rows.contains_key("receipts"));
        let bytes = std::fs::read(file).unwrap();
        let archive = String::from_utf8_lossy(&bytes);
        // The peer also appears in the consent ledger. The line, SID and note are private.
        for secret in [LINE, OUT, note] {
            assert!(!archive.contains(secret));
        }
        let event = k
            .db()
            .events_after(0, 500)
            .unwrap()
            .into_iter()
            .find(|e| e.entity_id == id && e.data["reason"] == note)
            .unwrap();
        let trigger = k.shared_event(&event).unwrap();
        assert!(trigger.data["reason"].is_null());
        assert_eq!(trigger.data["to"], "confirmed");
        for reader in &readers {
            for (op, input) in
                [("activity.list", json!({"entity_id":id})), ("activity.states", json!({"id":id}))]
            {
                assert!(c.call(op, input.clone()).await.unwrap().to_string().contains(note));
                let view = reader.call(op, input).await.unwrap().to_string();
                assert!(view.contains("confirmed") && !view.contains(note));
            }
            let shared = k.event_for(&reader.actor, &Theirs::Every, event.clone()).unwrap();
            assert!(shared.data["reason"].is_null());
        }
    }
}
