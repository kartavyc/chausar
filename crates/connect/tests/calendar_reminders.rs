//! The real connectors and durable scheduler against loopback calendars only.
mod common;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{Method, StatusCode},
};
use chausar_connect::Connect;
use chausar_kernel::{
    Actor, Autonomy, Clock, Ctx, DAY, Kernel, MINUTE, Ms, Reach, Role, Secret, rusqlite::params, testkit,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const VIEW: &str = "calendar.private_reminders";
const SELECT: &str = "calendar.private_reminder_source";
const REFRESH: &str = "calendar.refresh_private_reminders";

#[derive(Default)]
struct Feed {
    events: BTreeMap<String, Vec<Value>>,
    reads: Vec<String>,
    writes: Vec<String>,
    deny_google: bool,
    hide_outlook: bool,
    fail_second_page: bool,
}

async fn calendar(State(s): State<Arc<Mutex<Feed>>>, request: Request) -> (StatusCode, Json<Value>) {
    let mut feed = s.lock().unwrap();
    let path = request.uri().path();
    let query = request.uri().query().unwrap_or_default();
    if request.method() != Method::GET {
        feed.writes.push(path.into());
        return (StatusCode::METHOD_NOT_ALLOWED, Json(json!({})));
    }
    feed.reads.push(path.into());
    let payload = match path {
        "/users/me/calendarList" if query == "pageToken=second" => {
            json!({"items":[{"id":"google-shared","summary":"Shared Google","accessRole":"reader"}]})
        }
        "/users/me/calendarList" => {
            json!({"items":[{"id":"google-main","summary":"Google","accessRole":"owner"}],"nextPageToken":"second"})
        }
        "/me/calendars" if feed.hide_outlook => json!({"value":[]}),
        "/me/calendars" => json!({"value":[{"id":"outlook","name":"Outlook","canEdit":false}]}),
        "/calendars/google-shared/events" if feed.deny_google => {
            return (StatusCode::FORBIDDEN, Json(json!({})));
        }
        "/calendars/google-shared/events" if query.contains("pageToken=second") && feed.fail_second_page => {
            return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({})));
        }
        "/calendars/google-shared/events" if !query.contains("pageToken=second") => {
            json!({"items":[],"nextPageToken":"second"})
        }
        "/calendars/google-shared/events" => {
            json!({"items":feed.events.get("shared").cloned().unwrap_or_default()})
        }
        "/calendars/google-main/events" => {
            json!({"items":feed.events.get("main").cloned().unwrap_or_default()})
        }
        "/me/calendars/outlook/calendarView" => {
            json!({"value":feed.events.get("outlook").cloned().unwrap_or_default()})
        }
        _ => return (StatusCode::NOT_FOUND, Json(json!({}))),
    };
    (StatusCode::OK, Json(payload))
}

fn google(id: &str, title: &str, start: Ms) -> Value {
    let iso = |ms| chrono::DateTime::from_timestamp_millis(ms).unwrap().to_rfc3339();
    json!({"id":id, "summary":title, "status":"confirmed", "organizer":{"self":true},
        "description":"Fixture description https://example.test/private", "recurringEventId":"series",
        "start":{"dateTime":iso(start)},"end":{"dateTime":iso(start+20*MINUTE)},
        "attendees":[{"email":"guest@example.test"}]})
}

fn outlook(id: &str, title: &str, start: Ms) -> Value {
    let utc =
        |ms| chrono::DateTime::from_timestamp_millis(ms).unwrap().format("%Y-%m-%dT%H:%M:%S").to_string();
    json!({"id":id,"subject":title,"isCancelled":false,"isAllDay":false,"sensitivity":"normal",
        "start":{"dateTime":utc(start)},"end":{"dateTime":utc(start+20*MINUTE)},
        "attendees":[{"type":"required","emailAddress":{"address":"guest@example.test"}}]})
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn fixture() -> (Kernel, Ctx, Arc<Mutex<Feed>>) {
    let feed = Arc::new(Mutex::new(Feed::default()));
    let base = common::serve(Router::new().fallback(calendar).with_state(feed.clone())).await;
    let k = testkit::open(
        testkit::temp_home(),
        Clock::manual(testkit::START),
        vec![Box::new(Connect::default())],
    );
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    c.write(|tx| {
        for connector in ["gcal", "outlook_calendar"] {
            tx.execute(
                "INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at)
                 VALUES(?1,?2,?1,?1,'api_key','ready',?3,'[]',?4,?5,?5)",
                params![connector,c.workspace()?,json!({"id":connector,"name":connector}).to_string(),
                    json!({"base_url":base}).to_string(),tx.now],
            )?;
            k.vault().put(tx, &format!("connection:{connector}:token"), &Secret::new("loopback-fixture"))?;
        }
        Ok(())
    }).unwrap();
    for connector in ["gcal", "outlook_calendar"] {
        call(&c, "calendar.refresh_list", json!({"id":connector})).await;
    }
    (k, c, feed)
}

async fn source(c: &Ctx, name: &str) -> String {
    call(c, VIEW, json!({})).await["calendars"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .into()
}

async fn select(c: &Ctx, id: &str, enabled: bool) {
    call(c, SELECT, json!({"calendar_id":id,"enabled":enabled})).await;
}

fn rows(view: &Value) -> &[Value] {
    view["reminders"].as_array().unwrap()
}

async fn restart(k: &Kernel) -> (Kernel, Ctx) {
    let home = testkit::power_cut(k).home(k).await;
    let k = testkit::open(home, k.clock().clone(), vec![Box::new(Connect::default())]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    (k, c)
}

fn alert_count(c: &Ctx) -> i64 {
    c.read(|db| {
        Ok(db
            .query_row("SELECT count(*) FROM cal_reminders WHERE alerted_at IS NOT NULL", [], |r| r.get(0))?)
    })
    .unwrap()
}

#[tokio::test]
async fn source_changes_update_only_reminders_and_access_can_be_revoked() {
    let (k, c, feed) = fixture().await;
    let now = k.now();
    let shared = source(&c, "Shared Google").await;
    let main = source(&c, "Google").await;
    let outlook_id = source(&c, "Outlook").await;
    let mut private = google("private", "Private fixture", now + MINUTE);
    private["visibility"] = json!("private");
    let mut declined = google("declined", "Declined fixture", now + MINUTE);
    declined["attendees"][0]["self"] = json!(true);
    declined["attendees"][0]["responseStatus"] = json!("declined");
    {
        let mut s = feed.lock().unwrap();
        s.events.insert("main".into(), vec![google("same", "Unselected calendar", now + 10 * MINUTE)]);
        s.events.insert(
            "shared".into(),
            vec![
                google("same", "Briefing https://example.test/private", now + 15 * MINUTE),
                google("gone", "Gone", now + 16 * MINUTE),
                google("cancel", "Cancelled fixture", now + 17 * MINUTE),
                private,
                declined,
                google("distant", "Outside the window", now + 2 * DAY + 1),
            ],
        );
        s.events.insert("outlook".into(), vec![outlook("same", "Outlook briefing", now + 18 * MINUTE)]);
    }
    call(&c, "calendar.sync", json!({})).await;
    let before = call(&c, "calendar.events", json!({"from":now,"to":now+3*DAY})).await;
    assert!(!before.as_array().unwrap().is_empty());
    feed.lock().unwrap().reads.clear();
    assert!(rows(&call(&c, REFRESH, json!({})).await).is_empty());
    assert!(
        feed.lock().unwrap().reads.iter().all(|p| !p.ends_with("events") && !p.ends_with("calendarView"))
    );

    select(&c, &shared, true).await;
    select(&c, &outlook_id, true).await;
    let first = call(&c, REFRESH, json!({})).await;
    let meetings = rows(&first);
    assert_eq!(
        meetings.iter().map(|v| v["title"].as_str().unwrap()).collect::<Vec<_>>(),
        ["Briefing", "Gone", "Cancelled fixture", "Outlook briefing"]
    );
    let original = meetings[0]["id"].clone();
    assert_ne!(original, meetings[3]["id"]);
    assert!(meetings.iter().all(|v| v["calendar_id"] != main));
    assert!(feed.lock().unwrap().reads.iter().all(|p| !p.contains("google-main/events")));
    assert_eq!(alert_count(&c), 0);

    {
        let mut s = feed.lock().unwrap();
        s.events.insert(
            "shared".into(),
            vec![
                google("same", "Moved briefing", now + 35 * MINUTE),
                json!({"id":"cancel","status":"cancelled"}),
            ],
        );
        s.fail_second_page = true;
    }
    let failed = call(&c, REFRESH, json!({})).await;
    assert_eq!(
        failed["calendars"].as_array().unwrap().iter().find(|r| r["id"] == shared).unwrap()["issue"],
        "connection"
    );
    assert_eq!(rows(&failed).len(), 1);
    feed.lock().unwrap().fail_second_page = false;
    let moved = call(&c, REFRESH, json!({})).await;
    assert_eq!(rows(&moved).len(), 2);
    assert_eq!(rows(&moved)[1]["id"], original);
    assert_eq!(rows(&moved)[1]["starts_at"], now + 35 * MINUTE);
    assert_eq!(rows(&moved)[1]["title"], "Moved briefing");

    {
        let mut s = feed.lock().unwrap();
        s.deny_google = true;
        s.hide_outlook = true;
    }
    let revoked = call(&c, REFRESH, json!({})).await;
    assert!(rows(&revoked).is_empty());
    assert_eq!(revoked["calendars"].as_array().unwrap().iter().filter(|r| r["issue"] == "access").count(), 2);
    assert_eq!(call(&c, "calendar.events", json!({"from":now,"to":now+3*DAY})).await, before);
    assert!(feed.lock().unwrap().writes.is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn scheduled_refresh_after_restart_alerts_once_and_only_the_owner_can_read_it() {
    let (k, c, feed) = fixture().await;
    let now = k.now();
    let cal = source(&c, "Shared Google").await;
    feed.lock()
        .unwrap()
        .events
        .insert("shared".into(), vec![google("kept", "Initial meeting", now + 5 * MINUTE)]);
    select(&c, &cal, true).await;
    let before = call(&c, REFRESH, json!({})).await;
    let id = rows(&before)[0]["id"].clone();

    // The edit takes place while the engine is stopped. Startup lines up a fresh calendar check.
    let home = testkit::power_cut(&k).home(&k).await;
    feed.lock()
        .unwrap()
        .events
        .insert("shared".into(), vec![google("kept", "Moved meeting", now + 10 * MINUTE)]);
    let k = testkit::open(home, k.clock().clone(), vec![Box::new(Connect::default())]);
    k.start().await.unwrap();
    let c = testkit::owner(&k);
    testkit::eventually("restart refresh", || {
        c.read(|db| Ok(db.query_row("SELECT title='Moved meeting' FROM cal_reminders", [], |r| r.get(0))?))
            .unwrap()
    })
    .await;
    k.clock().advance(5 * MINUTE);
    let old_time = call(&c, REFRESH, json!({})).await;
    assert_eq!(rows(&old_time)[0]["id"], id);
    assert_eq!(rows(&old_time)[0]["due"], false);
    assert_eq!(alert_count(&c), 0);
    k.clock().advance(5 * MINUTE);
    testkit::eventually("one due reminder", || alert_count(&c) == 1).await;
    assert_eq!(rows(&call(&c, VIEW, json!({})).await)[0]["due"], true);

    let (k, c) = restart(&k).await;
    let repeated = call(&c, REFRESH, json!({})).await;
    assert_eq!(rows(&repeated).len(), 1);
    assert_eq!(rows(&repeated)[0]["id"], id);
    assert_eq!(alert_count(&c), 1);
    select(&c, &cal, false).await;
    assert!(rows(&call(&c, VIEW, json!({})).await).is_empty());
    feed.lock()
        .unwrap()
        .events
        .insert("shared".into(), vec![google("kept", "Same occurrence after opt-in", now + 11 * MINUTE)]);
    select(&c, &cal, true).await;
    assert_eq!(rows(&call(&c, REFRESH, json!({})).await)[0]["id"], id);
    k.clock().advance(MINUTE);
    assert!(rows(&call(&c, REFRESH, json!({})).await).is_empty());
    assert_eq!(alert_count(&c), 1);

    let ws = c.workspace().unwrap();
    let paired = k.ctx(Actor::Person { device_id: "fixture".into(), role: Role::Member }, Some(ws));
    let agent = testkit::agent(&k, "fixture");
    let private_ops =
        [(VIEW, json!({})), (REFRESH, json!({})), (SELECT, json!({"calendar_id":cal,"enabled":false}))];
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let workflow = k.ctx(
            Actor::Workflow {
                workflow_id: "fixture".into(),
                run_id: "run_fixture".into(),
                step: None,
                reach: Some(Reach { autonomy, agents: Vec::new(), tools: None, author: None }),
            },
            Some(ws),
        );
        for who in [&paired, &agent, &workflow] {
            for (op, input) in &private_ops {
                assert!(who.call(op, input.clone()).await.is_err());
            }
        }
    }
    assert!(
        call(&c, VIEW, json!({})).await["calendars"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == cal && r["selected"] == true)
    );
    assert!(feed.lock().unwrap().writes.is_empty());
    k.shutdown().await;
}
