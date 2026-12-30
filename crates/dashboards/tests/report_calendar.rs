//! The only source of events is the caller's local calendar.events operation.
use chausar_dashboards::Dashboards;
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Migration, Module, Op, Setup,
    testkit::{self, START, agent, owner},
};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

const LIST: &str = "dashboards.report_calendar";
const PREVIEW: &str = "dashboards.report_preview";
const SAVE: &str = "dashboards.report_save";

#[derive(Default)]
struct Calendar {
    rows: Mutex<Vec<Value>>,
    race: AtomicBool,
    calls: Mutex<Vec<Value>>,
}

struct Local(Arc<Calendar>, Autonomy);
#[async_trait::async_trait]
impl Module for Local {
    fn name(&self) -> &'static str {
        "shop"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.1;
        s.autonomy(move |_, _, _| Ok(level));
        let calendar = self.0.clone();
        s.ops.add(Op::read("calendar.events", "Test calendar"), move |c: Ctx, i: Value| {
            let calendar = calendar.clone();
            async move {
                assert!(matches!(c.actor, Actor::Owner));
                calendar.calls.lock().unwrap().push(i);
                let rows = calendar.rows.lock().unwrap().clone();
                if calendar.race.swap(false, Ordering::SeqCst) {
                    // Another writer commits after the source read but before the report transaction.
                    c.write(|tx| {
                        tx.execute("UPDATE workspaces SET timezone='UTC' WHERE id=?", [c.workspace()?])?;
                        Ok(())
                    })?;
                }
                Ok(rows)
            }
        });
    }
}

fn event(id: &str, at: i64) -> Value {
    json!({"id":id,"title":"Restock\n\u{202e}ink","description":"Hidden price","attendees":["guest@example.test"],
        "location":"https://private.test","external_id":"provider-secret","object_id":"private-key",
        "start_at":at,"end_at":at+3600000,"all_day":false,"state":"scheduled"})
}
fn dates() -> Value {
    json!({"from":"2026-01-05","to":"2026-01-05"})
}
async fn ok(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

#[tokio::test]
async fn workspace_days_filter_overlaps_and_bound_the_private_picker() {
    let calendar = Arc::new(Calendar::default());
    let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(Local(calendar.clone(), Autonomy::Prepare))])
        .await;
    let c = owner(&k);
    for input in [
        json!({"from":"2026-1-05","to":"2026-01-05"}),
        json!({"from":"2026-02-29","to":"2026-03-01"}),
        json!({"from":"2026-01-06","to":"2026-01-05"}),
        json!({"from":"2026-01-01","to":"2026-01-08"}),
        json!({"from":"2026-01-05","to":"2026-01-05","workspace_id":"elsewhere"}),
    ] {
        assert!(c.call(LIST, input).await.is_err());
    }
    assert!(calendar.calls.lock().unwrap().is_empty());
    let midnight = START - 10 * 3600000;
    let mut cancelled = event("cancelled", START);
    cancelled["state"] = json!("cancelled");
    let mut all_day = event("holiday", START);
    all_day["all_day"] = json!(true);
    *calendar.rows.lock().unwrap() = vec![
        event("ends", midnight - 3600000),
        event("late", midnight - 1800000),
        event("first", midnight),
        event("first", midnight),
        event("next", midnight + 3600000),
        event("tomorrow", midnight + 86400000),
        cancelled,
        all_day,
    ];
    let result = ok(&c, LIST, dates()).await;
    assert_eq!(calendar.calls.lock().unwrap()[0], json!({"from":midnight,"to":midnight+86400000}));
    let rows = result["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["slot"], "2026-01-04 23:30 – 2026-01-05 00:30 · Asia/Kolkata (UTC+05:30)");
    assert_eq!(rows[0]["title"], "Restock  ink");
    assert_eq!(rows[0]["overlaps"], true);
    assert_eq!(rows[2]["overlaps"], false);
    for private in ["price", "guest", "private", "secret", "late", "first", "tomorrow"] {
        assert!(!result.to_string().contains(private));
    }
    *calendar.rows.lock().unwrap() = (0..105).map(|i| event(&i.to_string(), START + i)).collect();
    let page = ok(&c, LIST, dates()).await;
    assert_eq!(page["more"], true);
    assert_eq!(page["rows"].as_array().unwrap().len(), 100);
    c.write(|tx| {
        tx.execute("UPDATE workspaces SET timezone='America/New_York' WHERE id=?", [c.workspace()?])?;
        Ok(())
    })
    .unwrap();
    for (day, hours) in [("2026-03-08", 23), ("2026-11-01", 25)] {
        ok(&c, LIST, json!({"from":day,"to":day})).await;
        let calls = calendar.calls.lock().unwrap();
        let last = calls.last().unwrap();
        assert_eq!(last["to"].as_i64().unwrap() - last["from"].as_i64().unwrap(), hours * 3600000);
    }
}

#[tokio::test]
async fn only_an_owner_can_review_and_freeze_the_chosen_times() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let calendar = Arc::new(Calendar::default());
        let k = testkit::kernel(vec![Box::new(Dashboards), Box::new(Local(calendar.clone(), level))]).await;
        let c = owner(&k);
        let a = agent(&k, "shop");
        let id = ok(&c, "dashboards.save", json!({"title":"Press","pages":[{"title":"Work","widgets":[]}]}))
            .await["id"]
            .clone();
        *calendar.rows.lock().unwrap() = vec![event("private-event", START)];
        let row = &ok(&c, LIST, dates()).await["rows"][0];
        let body = format!("- कैलेंडर · {} · Bring samples", row["slot"].as_str().unwrap());
        let mut input = json!({"format":"markdown","body":body,"calendar":{"dates":dates(),"revisions":[row["revision"]]}});
        for revisions in [vec![], vec![row["revision"].clone(); 2], vec![row["revision"].clone(); 6]] {
            let mut wrong = input.clone();
            wrong["calendar"]["revisions"] = json!(revisions);
            assert!(c.call(PREVIEW, wrong).await.is_err());
        }
        assert!(a.call(LIST, dates()).await.is_err());
        assert!(a.call(PREVIEW, input.clone()).await.is_err());
        assert_eq!(calendar.calls.lock().unwrap().len(), 1);
        let mut wrong = input.clone();
        wrong["body"] = json!("- Calendar · 09:30");
        assert!(c.call(PREVIEW, wrong).await.is_err());
        ok(&c, PREVIEW, input.clone()).await;
        input["id"] = id.clone();
        input["version"] = json!(1);
        input["title"] = json!("Samples");
        assert!(a.call(SAVE, input.clone()).await.is_err());
        let mut changed = event("private-event", START);
        changed["description"] = json!("new details");
        for rows in [
            vec![changed],
            vec![],
            vec![event("different", START)],
            vec![event("private-event", START + 60000)],
        ] {
            *calendar.rows.lock().unwrap() = rows;
            assert_eq!(c.call(SAVE, input.clone()).await.unwrap_err().code, Code::Conflict);
        }
        *calendar.rows.lock().unwrap() = vec![event("private-event", START)];
        calendar.race.store(true, Ordering::SeqCst);
        assert_eq!(c.call(SAVE, input.clone()).await.unwrap_err().code, Code::Conflict);
        assert_eq!(ok(&c, "dashboards.get", json!({"id":id})).await["version"], 1);
        let updated = &ok(&c, LIST, dates()).await["rows"][0];
        input["calendar"]["revisions"] = json!([updated["revision"]]);
        input["body"] = json!(format!("- Calendar · {} · Bring samples", updated["slot"].as_str().unwrap()));
        let saved = ok(&c, SAVE, input).await;
        assert_eq!(saved["version"], 2);
        calendar.rows.lock().unwrap().clear();
        let count = calendar.calls.lock().unwrap().len();
        for doc in [
            saved,
            ok(&c, "dashboards.export", json!({"id":id})).await,
            ok(&c, "dashboards.publish_preview", json!({"id":id})).await,
        ] {
            let text = doc.to_string();
            assert!(text.contains("Bring samples"));
            for private in [
                "Restock",
                "private-event",
                "guest@example",
                "Hidden price",
                updated["revision"].as_str().unwrap(),
                updated["key"].as_str().unwrap(),
            ] {
                assert!(!text.contains(private));
            }
        }
        assert_eq!(calendar.calls.lock().unwrap().len(), count);
    }
}
