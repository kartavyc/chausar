use super::*;
use chausar_kernel::mcp_events::progress_key;

#[path = "reactivation.rs"]
mod reactivation;

fn page(cursor: &str, more: bool, ids: &[usize]) -> Value {
    let events: Vec<_> = ids
        .iter()
        .map(|id| {
            json!({
                "eventId":format!("private-{id}"), "name":"parcel.created",
                "timestamp":"2026-01-05T04:30:00Z","data":{"parcel":id}
            })
        })
        .collect();
    json!({"resultType":"complete","cursor":cursor,"hasMore":more,"events":events})
}

struct Watch {
    k: Kernel,
    clock: Clock,
    id: String,
    service: Arc<Service>,
    task: tokio::task::JoinHandle<()>,
}

impl Watch {
    async fn new() -> Self {
        let (url, service, task) = serve().await;
        let clock = Clock::manual(testkit::START);
        let k = testkit::open(testkit::temp_home(), clock.clone(), modules());
        k.start().await.unwrap();
        let owner = testkit::owner(&k);
        let server =
            call(&owner, "mcp.add", json!({"name":"Dispatch","transport":{"kind":"http","url":url}})).await;
        let types = call(&owner, "mcp.event_types", json!({"id":server["id"]})).await;
        let event = &types[0];
        let routine = call(&owner, "routines.save", json!({
            "title":"New parcels", "schedule":{"every":"1m"}, "do":{"op":"fixture.check"}, "paused":true,
            "check":{"mcp_event":{"server_id":server["id"],"name":event["name"],
                "connection":event["connection"],"definition":event["definition"],"arguments":{"depot":"north"}
            }}
        })).await;
        let id = routine["id"].as_str().unwrap().to_owned();
        call(&owner, "routines.resume", json!({"id":id,"hash":routine["hash"],"read":true})).await;
        Self { k, clock, id, service, task }
    }

    fn queue(&self, pages: impl IntoIterator<Item = Value>) {
        self.service.replies.lock().unwrap().extend(pages);
    }

    async fn tick(&self, logs: i64, outcome: &str) -> Value {
        self.clock.advance(MINUTE);
        self.settled(logs, outcome).await
    }

    async fn settled(&self, logs: i64, outcome: &str) -> Value {
        testkit::eventually("scheduled check settled", || {
            self.k
                .db()
                .read(|db| {
                    Ok(db.query_row(
                        "SELECT count(*)=?2 AND sum(outcome='started')=0
                         FROM routine_log WHERE routine_id=?1",
                        (&self.id, logs),
                        |r| r.get(0),
                    )?)
                })
                .unwrap()
        })
        .await;
        let owner = testkit::owner(&self.k);
        let history = call(&owner, "routines.history", json!({"id":self.id})).await;
        assert_eq!(history[0]["outcome"], outcome, "{history}");
        for private in ["opaque-", "private-", "raw-server-error"] {
            assert!(!history.to_string().contains(private));
        }
        history[0].clone()
    }

    fn progress(&self) -> Value {
        self.k
            .vault()
            .get(&progress_key(&self.id))
            .unwrap()
            .map(|s| serde_json::from_str(s.expose()).unwrap())
            .unwrap_or_default()
    }

    fn check(&self) -> Value {
        let input: String = self
            .k
            .db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT input FROM workflow_runs WHERE routine_id=? ORDER BY rowid DESC LIMIT 1",
                    [&self.id],
                    |r| r.get(0),
                )?)
            })
            .unwrap();
        assert!(!input.contains("opaque-") && !input.contains("private-"));
        serde_json::from_str::<Value>(&input).unwrap()["check"].clone()
    }

    fn actions(&self) -> usize {
        self.k.ext::<Calls>().unwrap().0.load(std::sync::atomic::Ordering::SeqCst)
    }

    async fn paused(&self) {
        let r = call(&testkit::owner(&self.k), "routines.get", json!({"id":self.id})).await;
        assert_eq!(r["state"], "paused");
        assert!(r["next_at"].is_null());
    }

    async fn close(self) {
        self.k.shutdown().await;
        self.task.abort();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn short_pages_share_one_budget_and_resume_after_restart_without_replaying_work() {
    let mut w = Watch::new().await;
    let mut first = page("opaque-a", true, &[1, 2]);
    first["nextPollMs"] = json!(900_000);
    w.queue([first, page("opaque-b", true, &[2, 3, 4, 5, 6, 7, 8, 9]), page("opaque-c", false, &[9, 10])]);
    w.tick(1, "done").await;
    assert_eq!(*w.service.limits.lock().unwrap(), [10, 8]);
    assert_eq!(w.check()["events"].as_array().unwrap().len(), 9);
    assert_eq!(w.progress()["cursor"], "opaque-b");
    assert_eq!(w.actions(), 1);
    let home = w.k.home().clone();
    w.k.shutdown().await;
    drop(w.k);
    w.k = testkit::open(home, w.clock.clone(), modules());
    w.k.start().await.unwrap();
    w.tick(2, "done").await;
    assert_eq!(w.check()["events"], json!([{"timestamp":"2026-01-05T04:30:00+00:00","data":{"parcel":10}}]));
    assert_eq!(*w.service.polls.lock().unwrap(), [Value::Null, json!("opaque-a"), json!("opaque-b")]);
    w.queue([page("opaque-d", true, &[3]), page("opaque-e", false, &[1, 10])]);
    w.tick(3, "quiet").await;
    assert_eq!(counts(&w.k, &w.id), (3, 2));
    assert_eq!(w.actions(), 1);
    assert_eq!(w.progress()["cursor"], "opaque-e");
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn truncated_history_warns_even_without_new_work_and_survives_run_completion() {
    let w = Watch::new().await;
    let mut initial = page("opaque-a", false, &[]);
    initial["truncated"] = json!(true);
    let mut short = page("opaque-b", true, &[1]);
    short["truncated"] = json!(true);
    let mut replay = page("opaque-d", false, &[1, 2]);
    replay["truncated"] = json!(true);
    w.queue([initial, short, page("opaque-c", false, &[2]), replay]);
    for (i, outcome) in [(1, "quiet"), (2, "done"), (3, "quiet")] {
        let log = w.tick(i, outcome).await;
        assert!(log["recovery"].as_str().unwrap().contains("missing"));
    }
    assert_eq!(counts(&w.k, &w.id), (3, 1));
    assert_eq!(w.check()["gap"], true);
    assert_eq!(w.check()["events"].as_array().unwrap().len(), 2);
    assert_eq!(w.progress()["cursor"], "opaque-d");
    let warnings: i64 = w.k.db().read(|db| Ok(db.query_row(
        "SELECT count(*) FROM events WHERE entity_id=? AND topic='routines' AND kind='trouble' AND data->>'$.because' LIKE '%missed%'",
        [&w.id], |r| r.get(0))?)).unwrap();
    assert_eq!(warnings, 3);
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn malformed_later_page_rolls_back_the_whole_read_then_retries_from_the_same_position() {
    let w = Watch::new().await;
    let mut bad = page("opaque-c", false, &[2]);
    bad["events"][0]["name"] = json!("parcel.changed");
    w.queue([
        page("opaque-a", false, &[]),
        page("opaque-b", true, &[1]),
        bad,
        page("opaque-b", true, &[1]),
        page("opaque-c", false, &[2]),
    ]);
    w.tick(1, "quiet").await;
    let saved = w.progress();
    w.tick(2, "failed").await;
    assert_eq!(w.progress(), saved);
    assert_eq!(counts(&w.k, &w.id), (2, 0));
    w.tick(3, "done").await;
    assert_eq!(w.check()["events"].as_array().unwrap().len(), 2);
    assert_eq!(
        *w.service.polls.lock().unwrap(),
        [Value::Null, json!("opaque-a"), json!("opaque-b"), json!("opaque-a"), json!("opaque-b")]
    );
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stalled_missing_cyclic_or_rejected_cursors_pause_without_reset_or_partial_work() {
    let mut missing = page("ignored", true, &[8]);
    missing.as_object_mut().unwrap().remove("cursor");
    for bad in [
        page("opaque-b", true, &[8]),
        page("opaque-a", false, &[8]),
        page("  ", false, &[8]),
        missing,
        json!({"error":{"code":-32602,"message":"raw-server-error"}}),
        json!({"error":{"code":-32026,"message":"raw-server-error"}}),
    ] {
        let w = Watch::new().await;
        w.queue([page("opaque-a", true, &[]), page("opaque-b", false, &[1]), bad]);
        w.tick(1, "done").await;
        let saved = w.progress();
        let log = w.tick(2, "failed").await;
        assert!(log["recovery"].as_str().unwrap().contains("missed"));
        w.paused().await;
        assert_eq!(w.progress(), saved);
        assert_eq!(counts(&w.k, &w.id), (2, 1));
        assert_eq!(w.service.polls.lock().unwrap().len(), 3);
        w.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_pages_are_bounded_and_a_cycle_back_across_ticks_is_rejected() {
    let w = Watch::new().await;
    w.queue((0..4).map(|n| page(&format!("opaque-{n}"), true, &[])));
    w.queue([page("opaque-0", true, &[1])]);
    w.tick(1, "quiet").await;
    assert_eq!(w.service.polls.lock().unwrap().len(), 4);
    assert_eq!(w.progress()["cursor"], "opaque-3");
    w.tick(2, "failed").await;
    w.paused().await;
    assert_eq!(w.progress()["cursor"], "opaque-3");
    assert_eq!(counts(&w.k, &w.id), (2, 0));
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn definition_change_or_policy_loss_during_read_discards_the_page_before_continuing() {
    for change in ["changed", "deny"] {
        let w = Watch::new().await;
        w.queue([page("opaque-a", false, &[]), page("opaque-b", true, &[2]), page("opaque-c", false, &[3])]);
        w.tick(1, "quiet").await;
        let saved = w.progress();
        *w.service.mode.lock().unwrap() = "hold";
        w.clock.advance(MINUTE);
        testkit::eventually("continuation pending", || w.service.polls.lock().unwrap().len() == 2).await;
        *w.service.mode.lock().unwrap() = change;
        if change == "deny" {
            call(
                &testkit::owner(&w.k),
                "permissions.save",
                json!({"policy":{
                    "title":"Stop parcel reads","rule":"deny","scope":{"tools":["mcp.events_poll"]}
                }}),
            )
            .await;
        }
        w.service.release.notify_one();
        testkit::eventually("no action admitted", || counts(&w.k, &w.id).0 == 2).await;
        w.paused().await;
        assert_eq!(counts(&w.k, &w.id), (2, 0));
        assert_eq!(w.service.polls.lock().unwrap().len(), 2);
        assert_eq!(w.progress(), saved);
        w.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_long_outage_is_visible_even_when_the_server_does_not_report_truncation() {
    let w = Watch::new().await;
    w.queue([page("opaque-a", false, &[]), page("opaque-b", false, &[])]);
    w.tick(1, "quiet").await;
    w.clock.advance(2 * chausar_kernel::DAY);
    let log = w.tick(2, "quiet").await;
    assert!(log["recovery"].as_str().unwrap().contains("missing"));
    assert_eq!(counts(&w.k, &w.id), (2, 0));
    assert_eq!(w.progress()["cursor"], "opaque-b");
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn replay_of_an_early_event_within_the_lookback_window_cannot_start_another_action() {
    let w = Watch::new().await;
    for i in 0..26 {
        let ids = (10 * i..10 * i + 10).collect::<Vec<_>>();
        w.queue([page(&format!("opaque-{i}"), false, &ids)]);
        w.tick(i as i64 + 1, "done").await;
    }
    w.queue([page("opaque-end", false, &[0, 1, 2, 3])]);
    w.tick(27, "quiet").await;
    assert_eq!(w.actions(), 26);
    assert_eq!(counts(&w.k, &w.id), (27, 26));
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn server_withdraws_grant_on_second_page_without_consuming_the_first() {
    let w = Watch::new().await;
    w.queue([page("opaque-a", true, &[1]), json!({"error":{"code":-32024, "message":"raw-server-error"}})]);
    let log = w.tick(1, "failed").await;
    assert!(log["note"].as_str().unwrap().contains("refused event access"));
    w.paused().await;
    assert!(w.progress().is_null());
    assert_eq!(w.actions(), 0);
    assert_eq!(*w.service.polls.lock().unwrap(), [Value::Null, json!("opaque-a")]);
    w.close().await;
}
