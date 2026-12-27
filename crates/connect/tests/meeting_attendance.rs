//! Real calendar sync, attendance operations, jobs and receipts. Both providers
//! are scripted loopback routes. The sample invitation is never opened.
#![cfg(debug_assertions)]

mod common;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{get, post},
};
use chausar_kernel::{
    Actor, Autonomy, Code, Ctx, Kernel, MINUTE, NewJob, Reach, Role, Secret, rusqlite::params, testkit,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::Notify;

const BOT: &str = "91d60b3c-7198-45bf-8485-6a02b48669b1";
const LINK: &str = "https://zoom.us/j/123456789?pwd=synthetic-calendar-passcode";

#[derive(Default)]
struct Gate {
    entered: Notify,
    release: Notify,
}

#[derive(Default)]
struct Script {
    events: Mutex<BTreeMap<(String, String), Value>>,
    posts: Mutex<Vec<Value>>,
    calendar_writes: Mutex<usize>,
    pause: Mutex<Option<Arc<Gate>>>,
    uncertain: Mutex<bool>,
}

impl Script {
    fn add(&self, cal: &str, id: &str, in_minutes: i64) {
        let at = |offset: i64| {
            chrono::DateTime::from_timestamp_millis(testkit::START + offset * MINUTE).unwrap().to_rfc3339()
        };
        self.events.lock().unwrap().insert(
            (cal.into(), id.into()),
            json!({"id":id, "summary":format!("Synthetic {id}"), "status":"confirmed",
                "etag":"initial-version", "recurringEventId":"series", "organizer":{"self":true},
                "start":{"dateTime":at(in_minutes)}, "end":{"dateTime":at(in_minutes+25)},
                "attendees":[{"email":"guest@example.test"}],
                "conferenceData":{"entryPoints":[{"entryPointType":"video", "uri":LINK}]}
            }),
        );
    }

    fn edit(&self, cal: &str, id: &str, f: impl FnOnce(&mut Value)) {
        f(self.events.lock().unwrap().get_mut(&(cal.into(), id.into())).unwrap());
    }

    fn posts(&self) -> usize {
        self.posts.lock().unwrap().len()
    }
}

async fn list(Path(cal): Path<String>, State(s): State<Arc<Script>>) -> Json<Value> {
    let events = s
        .events
        .lock()
        .unwrap()
        .iter()
        .filter(|((c, _), _)| c == &cal)
        .map(|(_, e)| e.clone())
        .collect::<Vec<_>>();
    Json(json!({"items":events}))
}

async fn single(
    Path((cal, id)): Path<(String, String)>,
    State(s): State<Arc<Script>>,
) -> (StatusCode, Json<Value>) {
    let pause = s.pause.lock().unwrap().take();
    if let Some(pause) = pause {
        pause.entered.notify_one();
        pause.release.notified().await;
    }
    let event = s.events.lock().unwrap().get(&(cal, id)).cloned();
    match event {
        Some(e) => (StatusCode::OK, Json(e)),
        None => (StatusCode::NOT_FOUND, Json(Value::Null)),
    }
}

async fn requested(State(s): State<Arc<Script>>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    s.posts.lock().unwrap().push(body);
    if *s.uncertain.lock().unwrap() {
        return (StatusCode::BAD_GATEWAY, Json(Value::Null));
    }
    (StatusCode::CREATED, Json(json!({"id":BOT})))
}

async fn calendar_write(State(s): State<Arc<Script>>) -> StatusCode {
    *s.calendar_writes.lock().unwrap() += 1;
    StatusCode::METHOD_NOT_ALLOWED
}

async fn fixture() -> (Kernel, Ctx, Arc<Script>, String) {
    let s = Arc::new(Script::default());
    let base = common::serve(
        Router::new()
            .route(
                "/users/me/calendarList",
                get(|| async {
                    Json(json!({"items":[
                        {"id":"work", "summary":"Work", "accessRole":"owner"},
                        {"id":"other", "summary":"Other", "accessRole":"reader"}
                    ]}))
                }),
            )
            .route("/calendars/{cal}/events", get(list).post(calendar_write))
            .route(
                "/calendars/{cal}/events/{id}",
                get(single).delete(calendar_write).patch(calendar_write).put(calendar_write),
            )
            .route("/api/v1/bot/", post(requested).get(|| async { Json(json!({"results":[]})) }))
            .with_state(s.clone()),
    )
    .await;
    let k = common::kernel(None).await;
    let c = testkit::owner(&k);
    c.write(|tx| {
        tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at)
         VALUES('calendar-fixture',?1,'gcal','Fixture','api_key','ready',?2,'[]',?3,?4,?4)",
         params![c.workspace()?, json!({"id":"calendar-owner","name":"Fixture"}).to_string(),json!({"base_url":base}).to_string(),tx.now])?;
        k.vault().put(tx, "connection:calendar-fixture:token", &Secret::new("calendar-fixture-key"))?;
        Ok(())
    }).unwrap();
    let recall = common::connect(
        &c,
        "recall",
        json!({"token":"synthetic-recall-key","region":"local-test"}),
        json!({"base_url":base}),
    )
    .await;
    (k, c, s, recall)
}

#[derive(Clone)]
struct Entry {
    cal: String,
    id: String,
}

async fn sync(c: &Ctx) {
    c.call("calendar.sync", json!({})).await.unwrap();
}
fn entry(c: &Ctx, cal: &str, ext: &str) -> Entry {
    c.read(|db| {
        Ok(db.query_row(
            "SELECT e.calendar_id,e.id FROM cal_events e JOIN cal_calendars c ON e.calendar_id=c.id
         WHERE c.workspace_id=? AND c.external_id=? AND e.external_id=?",
            params![c.workspace()?, cal, ext],
            |r| Ok(Entry { cal: r.get(0)?, id: r.get(1)? }),
        )?)
    })
    .unwrap()
}
async fn settings(c: &Ctx, e: &Entry) -> Value {
    c.call("calendar.attendance_settings", json!({"calendar_id":e.cal,"event_id":e.id})).await.unwrap()
}
async fn rule(c: &Ctx, e: &Entry, scope: &str, choice: &str) -> Value {
    let before = settings(c, e).await;
    c.call(
        "calendar.attendance_rule",
        json!({"calendar_id":e.cal,"event_id":e.id,
        "scope":scope,"choice":choice,"seen":before["choices"]["seen"]}),
    )
    .await
    .unwrap()
}
async fn review(c: &Ctx, recall: &str, e: &Entry) -> chausar_kernel::Result<Value> {
    c.call("calendar.attendance_review", json!({"event_id":e.id, "connection_id":recall})).await
}
async fn authorization(c: &Ctx, recall: &str, e: &Entry) -> Value {
    let review = review(c, recall, e).await.unwrap();
    assert_eq!(review["link"], LINK);
    json!({"meeting":{"event_id":e.id,"connection_id":recall},"review":review["review"],
           "notice_given":true,"everyone_agreed":true,"approve_invite":true,"confirm_cost":true})
}
async fn authorize(c: &Ctx, input: &Value) {
    c.call("calendar.attendance_authorize", input.clone()).await.unwrap();
}

async fn wait_for(c: &Ctx, e: &Entry, want: &str) {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let rows = c.call("calendar.attendance_history", json!({})).await.unwrap();
            if rows.as_array().unwrap().iter().any(|v| v["event_id"] == e.id && v["finding"] == want) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
}

async fn restart(k: &Kernel) -> Kernel {
    let home = testkit::power_cut(k).home(k).await;
    let next = testkit::open(home, k.clock().clone(), vec![Box::new(chausar_connect::Connect::default())]);
    next.start().await.unwrap();
    next
}

#[tokio::test]
async fn exact_and_series_skips_override_calendar_without_granting_consent() {
    let (k, c, s, recall) = fixture().await;
    for id in ["exact", "sibling", "one-off", "declined"] {
        s.add("work", id, 10);
    }
    s.add("other", "other", 10);
    s.edit("work", "one-off", |e| {
        e.as_object_mut().unwrap().remove("recurringEventId");
    });
    s.edit("work", "declined", |e| {
        e["organizer"] = json!({"self":false});
        e["attendees"] = json!([{"self":true,"responseStatus":"declined","email":"owner@example.test"}]);
    });
    sync(&c).await;
    let exact = entry(&c, "work", "exact");
    let sibling = entry(&c, "work", "sibling");
    let one = entry(&c, "work", "one-off");
    let decline = entry(&c, "work", "declined");
    let other = entry(&c, "other", "other");
    let stale = settings(&c, &exact).await;
    rule(&c, &exact, "calendar", "attend").await;
    assert!(
        c.call(
            "calendar.attendance_rule",
            json!({"calendar_id":exact.cal,"event_id":exact.id,
         "scope":"event","choice":"skip","seen":stale["choices"]["seen"]})
        )
        .await
        .is_err()
    );
    rule(&c, &exact, "series", "skip").await;
    assert_eq!(settings(&c, &sibling).await["choices"]["effective"], "skip");
    assert_eq!(settings(&c, &one).await["choices"]["from"], "calendar");
    assert_eq!(settings(&c, &other).await["choices"]["effective"], "inherit");
    assert_eq!(settings(&c, &decline).await["eligible"], false);
    assert!(review(&c, &recall, &decline).await.is_err());
    rule(&c, &exact, "event", "attend").await;
    assert_eq!(settings(&c, &exact).await["choices"]["from"], "event");
    assert!(review(&c, &recall, &sibling).await.is_err());
    let approval = authorization(&c, &recall, &exact).await;
    for check in ["notice_given", "everyone_agreed", "approve_invite", "confirm_cost"] {
        let mut missing = approval.clone();
        missing[check] = json!(false);
        assert_eq!(c.call("calendar.attendance_authorize", missing).await.unwrap_err().code, Code::Denied);
    }
    for actor in [
        Actor::Person { device_id: "device".into(), role: Role::Member },
        Actor::Agent { agent_id: "test-agent".into(), run_id: "test-run".into() },
        Actor::system("outside-job"),
    ] {
        assert!(
            c.clone()
                .with_actor(actor)
                .call("calendar.attendance_authorize", approval.clone())
                .await
                .is_err()
        );
    }
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = Actor::Workflow {
            workflow_id: "workflow".into(),
            run_id: "run".into(),
            step: Some("step".into()),
            reach: Some(Reach { autonomy, agents: Vec::new(), tools: None, author: None }),
        };
        assert!(
            c.clone()
                .with_actor(workflow)
                .call("calendar.attendance_authorize", approval.clone())
                .await
                .is_err()
        );
    }
    rule(&c, &exact, "event", "skip").await;
    assert!(c.call("calendar.attendance_authorize", approval).await.is_err());
    k.clock().advance(11 * MINUTE);
    assert_eq!(s.posts(), 0);
    assert_eq!(*s.calendar_writes.lock().unwrap(), 0);
    assert!(!common::in_db(&k, "synthetic-calendar-passcode"));
    k.shutdown().await;
}

#[tokio::test]
async fn changed_cancelled_revoked_and_late_visits_never_dispatch() {
    let (k, c, s, recall) = fixture().await;
    for (id, minutes) in [("moved", 10), ("cancelled", 10), ("revoked", 10), ("late", 20), ("undo", 10)] {
        s.add("work", id, minutes);
    }
    sync(&c).await;
    let moved = entry(&c, "work", "moved");
    let cancelled = entry(&c, "work", "cancelled");
    let revoked = entry(&c, "work", "revoked");
    let late = entry(&c, "work", "late");
    let undo = entry(&c, "work", "undo");
    rule(&c, &moved, "calendar", "attend").await;
    for e in [&moved, &cancelled, &revoked, &late, &undo] {
        authorize(&c, &authorization(&c, &recall, e).await).await;
    }
    rule(&c, &revoked, "event", "skip").await;
    rule(&c, &revoked, "event", "inherit").await;
    let cancelled_id = "cancelled";
    s.edit("work", cancelled_id, |e| *e = json!({"id":cancelled_id,"status":"cancelled"}));
    s.edit("work", "moved", |e| {
        e["start"]["dateTime"] = e["end"]["dateTime"].clone();
        e["end"]["dateTime"] = json!("2026-01-05T07:30:00Z");
        e["etag"] = json!("moved");
    });
    c.write(|tx| {
        tx.execute("UPDATE cal_events SET start_at=start_at+60000 WHERE id=?", [&undo.id])?;
        tx.execute("UPDATE cal_events SET start_at=start_at-60000 WHERE id=?", [&undo.id])?;
        Ok(())
    })
    .unwrap();
    k.clock().advance(10 * MINUTE);
    for (e, result) in
        [(&moved, "changed"), (&cancelled, "cancelled"), (&revoked, "revoked"), (&undo, "changed")]
    {
        wait_for(&c, e, result).await;
    }
    sync(&c).await;
    let fresh = authorization(&c, &recall, &moved).await;
    assert!(fresh["review"].is_string());
    k.clock().advance(13 * MINUTE);
    wait_for(&c, &late, "too_late").await;
    assert_eq!(s.posts(), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn revoked_during_the_calendar_read_stays_revoked_after_reenabling() {
    let (k, c, s, recall) = fixture().await;
    s.add("work", "meeting", 10);
    sync(&c).await;
    let e = entry(&c, "work", "meeting");
    rule(&c, &e, "series", "attend").await;
    authorize(&c, &authorization(&c, &recall, &e).await).await;
    let gate = Arc::new(Gate::default());
    *s.pause.lock().unwrap() = Some(gate.clone());
    k.clock().advance(10 * MINUTE);
    tokio::time::timeout(Duration::from_secs(10), gate.entered.notified()).await.unwrap();
    rule(&c, &e, "event", "skip").await;
    rule(&c, &e, "event", "inherit").await;
    gate.release.notify_one();
    wait_for(&c, &e, "revoked").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !c
            .read(|db| {
                Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE kind='connect.meeting_attendance' AND state='done')",
            [], |r| r.get::<_, bool>(0),
        )?)
            })
            .unwrap()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    k.shutdown().await;
    assert_eq!(s.posts(), 0);
}

#[tokio::test]
async fn scheduled_visit_uses_existing_receipt_after_restart_and_duplicate_calendar_copy() {
    let (k, c, s, recall) = fixture().await;
    s.add("work", "original", 10);
    s.add("other", "duplicate", 10);
    sync(&c).await;
    let e = entry(&c, "work", "original");
    let duplicate = entry(&c, "other", "duplicate");
    for e in [&e, &duplicate] {
        rule(&c, e, "event", "attend").await;
        let approval = authorization(&c, &recall, e).await;
        authorize(&c, &approval).await;
        authorize(&c, &approval).await;
    }
    // A broader rule edit does not revoke consent for the winning exact rule.
    rule(&c, &e, "series", "skip").await;
    assert_eq!(settings(&c, &e).await["finding"], "scheduled");
    assert_eq!(s.posts(), 0);
    let k = restart(&k).await;
    let c = testkit::owner(&k);
    k.clock().advance(10 * MINUTE);
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let rows = c.call("calendar.attendance_history", json!({})).await.unwrap();
            if rows
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["finding"] != "scheduled" && r["finding"] != "unconfirmed")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(s.posts(), 1);
    let post = s.posts.lock().unwrap()[0].clone();
    assert_eq!(post["meeting_url"], LINK);
    assert_eq!(post["bot_name"], "Chausar (taking notes)");
    assert_eq!(post["recording_config"]["retention"]["hours"], 24);
    assert_eq!(c.call("meetings.list", json!({})).await.unwrap()[0]["bot"], BOT);
    let k = restart(&k).await;
    assert_eq!(
        testkit::owner(&k).call("meetings.list", json!({})).await.unwrap().as_array().unwrap().len(),
        1
    );
    k.shutdown().await;
    assert_eq!(s.posts(), 1);
    assert_eq!(*s.calendar_writes.lock().unwrap(), 0);
}

#[tokio::test]
async fn uncertain_automatic_visit_is_never_retried_even_if_the_job_runs_again() {
    let (k, c, s, recall) = fixture().await;
    *s.uncertain.lock().unwrap() = true;
    s.add("work", "uncertain", 10);
    sync(&c).await;
    let e = entry(&c, "work", "uncertain");
    rule(&c, &e, "event", "attend").await;
    authorize(&c, &authorization(&c, &recall, &e).await).await;
    k.clock().advance(10 * MINUTE);
    wait_for(&c, &e, "unconfirmed").await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !c
            .read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM receipts WHERE tool='meetings.join' AND state='uncertain')",
                    [],
                    |r| r.get::<_, bool>(0),
                )?)
            })
            .unwrap()
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let k = restart(&k).await;
    let c = testkit::owner(&k);
    let replay = c
        .write(|tx| {
            let grant: String =
                tx.query_row("SELECT id FROM cal_attendance_grants WHERE event_id=?", [&e.id], |r| r.get(0))?;
            tx.enqueue(NewJob::new(c.workspace()?, "connect.meeting_attendance", json!({"id":grant})))
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if c.read(|db| {
                Ok(db.query_row("SELECT state FROM jobs WHERE id=?", [&replay], |r| r.get::<_, String>(0))?)
            })
            .unwrap()
                == "done"
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(s.posts(), 1);
    assert!(!common::in_db(&k, "synthetic-calendar-passcode"));
    k.shutdown().await;
}
