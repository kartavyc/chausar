//! Synthetic bookings only. The two fixtures have only GET routes and use no real credentials.
mod common;

use axum::{Json, Router, extract::State, http::StatusCode, routing::get};
use chausar_kernel::{Actor, Ctx, Kernel, Role, Secret, rusqlite::params, testkit};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Default)]
struct Server {
    response: Mutex<Value>,
    entered: Notify,
    release: Notify,
}
async fn single(State(server): State<Arc<Server>>) -> (StatusCode, Json<Value>) {
    let body = server.response.lock().unwrap().clone();
    if body == "block" {
        server.entered.notify_one();
        server.release.notified().await;
        return (StatusCode::OK, Json(json!({"id":"appointment","status":"cancelled"})));
    }
    (if body.is_null() { StatusCode::NOT_FOUND } else { StatusCode::OK }, Json(body))
}
async fn fixture(connector: &str) -> (Kernel, Ctx, Arc<Server>) {
    let server = Arc::new(Server::default());
    let url = common::serve(
        Router::new()
            .route(
                if connector == "gcal" {
                    "/calendars/work/events/appointment"
                } else {
                    "/me/calendars/work/events/appointment"
                },
                get(single),
            )
            .route(
                "/users/me/calendarList",
                get(|| async {
                    Json(json!({"items":[{"id":"work","summary":"Work","accessRole":"owner"}]}))
                }),
            )
            .route(
                "/calendars/work/events",
                get(|| async { Json(json!({"items":[],"nextPageToken":"repeated"})) }),
            )
            .with_state(server.clone()),
    )
    .await;
    let k = common::kernel(None).await;
    common::hub(&k).set_base(connector, &url);
    let c = testkit::owner(&k);
    c.write(|tx|{
        let ws=c.workspace()?;
        tx.execute("INSERT INTO connections(id,workspace_id,connector,label,method,state,account,scopes,config,created_at,updated_at) VALUES('office',?,?,'Office','api_key','ready',?,'[]',?,?,?)",params![ws,connector,json!({"name":"Owner","id":"test-owner"}).to_string(),json!({"base_url":url}).to_string(),tx.now,tx.now])?;
        k.vault().put(tx,"connection:office:token",&Secret::new("synthetic-only"))?;
        tx.execute("INSERT INTO cal_calendars(id,workspace_id,connection_id,external_id,name,timezone,is_primary,writable,created_at,updated_at) VALUES('work',?,'office','work','Work','UTC',1,1,?,?)",params![ws,tx.now,tx.now])?;
        tx.execute("INSERT INTO cal_events(id,workspace_id,calendar_id,external_id,title,start_at,end_at,all_day,timezone,attendees,busy,state,origin,created_at,updated_at) VALUES('entry',?,'work','appointment','Review',1735722000000,1735725600000,0,'UTC','[]',1,'scheduled','sync',?,?)",params![ws,tx.now,tx.now])?;
        Ok(())
    }).unwrap();
    (k, c, server)
}
async fn status(c: &Ctx) -> Value {
    c.call("calendar.booking_status", json!({"ids":["entry"]})).await.unwrap()[0].take()
}
async fn request(c: &Ctx) -> Value {
    let version = status(c).await["version"].take();
    assert!(version.is_string());
    json!({"id":"entry","version":version})
}
fn count(c: &Ctx) -> i64 {
    c.read(|db| Ok(db.query_row("SELECT COUNT(*) FROM cal_booking_checks", [], |r| r.get(0))?)).unwrap()
}
const CHECK: &str = "calendar.check_booking";

#[tokio::test]
async fn outlook_exact_calendar_and_version_only_and_no_raw_provider_data() {
    let (k, c, server) = fixture("outlook_calendar").await;
    let input = request(&c).await;
    let mut event = json!({"id":"appointment","subject":"Review","isCancelled":false,"isAllDay":false,"showAs":"busy","attendees":[],"start":{"dateTime":"2025-01-01T09:00:00.0000000","timeZone":"UTC"},"end":{"dateTime":"2025-01-01T10:00:00","timeZone":"UTC"}});
    *server.response.lock().unwrap() = event.clone();
    assert_eq!(c.call(CHECK, input.clone()).await.unwrap()["last"]["finding"], "matches");
    event["end"]["dateTime"] = json!("2025-01-01T11:00:00");
    event["attendees"] = json!([{"emailAddress":{"address":"sensitive@example.test"}}]);
    event["subject"] = json!("Outside text");
    *server.response.lock().unwrap() = event.clone();
    let last = c.call(CHECK, input.clone()).await.unwrap()["last"].take();
    assert_eq!(last["finding"], "changed");
    assert_eq!(last["moved_end"], 1735729200000_i64);
    assert_eq!(last["guests_changed"], true);
    assert_eq!(last["details_changed"], true);
    assert_eq!(status(&c).await["last"], last);
    assert!(!common::in_db(&k, "sensitive@example.test") && !common::in_db(&k, "Outside text"));
    event["end"]["timeZone"] = json!("Local");
    *server.response.lock().unwrap() = event;
    assert!(c.call(CHECK, input.clone()).await.is_err());
    assert_eq!(count(&c), 0);
    *server.response.lock().unwrap() = json!({"id":"appointment","isCancelled":true});
    assert_eq!(c.call(CHECK, input.clone()).await.unwrap()["last"]["finding"], "cancelled");
    c.write(|tx| {
        tx.execute("UPDATE cal_events SET attendees='[\"guest@example.test\"]'", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&c), 0);
    assert!(c.call(CHECK, input).await.is_err());
    c.call(CHECK, request(&c).await).await.unwrap();
    assert_eq!(count(&c), 1);
    c.write(|tx| {
        tx.execute("DELETE FROM cal_events", [])?;
        Ok(())
    })
    .unwrap();
    assert_eq!(count(&c), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn google_missing_is_not_cancelled_and_unverifiable_responses_clear_a_stale_check() {
    let (k, c, server) = fixture("gcal").await;
    let input = request(&c).await;
    assert_eq!(c.call(CHECK, input.clone()).await.unwrap()["last"]["finding"], "unavailable");
    for value in [
        json!({"id":"other","status":"cancelled"}),
        json!({"id":"appointment","status":"confirmed"}),
        json!({"id":"appointment","status":"confirmed","attendeesOmitted":true,"start":{"dateTime":"2025-01-01T09:00:00Z"},"end":{"dateTime":"2025-01-01T10:00:00Z"}}),
    ] {
        *server.response.lock().unwrap() = value;
        assert!(c.call(CHECK, input.clone()).await.is_err());
        assert!(status(&c).await["last"].is_null());
    }
    *server.response.lock().unwrap() = json!({"id":"appointment","status":"confirmed","summary":"Review","start":{"date":"2025-01-01"},"end":{"date":"2025-01-02"}});
    let day = c.call(CHECK, input.clone()).await.unwrap();
    assert_eq!(day["last"]["finding"], "changed");
    assert_eq!(day["last"]["all_day"], true);
    assert!(
        day["last"]["moved_start"].is_null() && day["last"]["moved_end"].is_null(),
        "No invented midnight"
    );
    *server.response.lock().unwrap() = json!({"id":"appointment","status":"cancelled"});
    assert_eq!(c.call(CHECK, input.clone()).await.unwrap()["last"]["finding"], "cancelled");
    assert!(c.call("calendar.sync", json!({})).await.is_err(), "a repeated cursor is incomplete");
    let synced = c
        .read(|db| {
            Ok(db.query_row("SELECT synced_at FROM cal_calendars WHERE id='work'", [], |r| {
                r.get::<_, Option<i64>>(0)
            })?)
        })
        .unwrap();
    assert!(synced.is_none());
    for sql in [
        "UPDATE cal_calendars SET external_id='other'",
        "UPDATE connections SET account=json_set(account,'$.id','different')",
        "UPDATE cal_events SET start_at=start_at+1000",
    ] {
        let before = request(&c).await;
        c.write(|tx| {
            tx.execute(sql, [])?;
            Ok(())
        })
        .unwrap();
        assert!(status(&c).await["last"].is_null());
        assert!(c.call(CHECK, before).await.is_err());
    }
    k.shutdown().await;
}

#[tokio::test]
async fn respect_workspace_role_concurrency_and_revocation_at_commit() {
    let (k, c, server) = fixture("gcal").await;
    let input = request(&c).await;
    for other in [
        k.ctx(Actor::Owner, Some("other")),
        k.ctx(Actor::Person { device_id: "test".into(), role: Role::Member }, Some(c.workspace().unwrap())),
    ] {
        assert!(other.call("calendar.booking_status", json!({"ids":["entry"]})).await.is_err());
        assert!(other.call(CHECK, input.clone()).await.is_err());
    }
    *server.response.lock().unwrap() = json!("block");
    let slow = c.call(CHECK, input.clone());
    let revoke = async {
        server.entered.notified().await;
        assert!(c.call(CHECK, input.clone()).await.is_err());
        c.write(|tx| {
            tx.execute("UPDATE connections SET orphaned=1", [])?;
            Ok(())
        })
        .unwrap();
        server.release.notify_one();
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        let (r, ()) = tokio::join!(slow, revoke);
        assert!(r.is_err());
    })
    .await
    .unwrap();
    assert_eq!(count(&c), 0);
    assert!(status(&c).await["version"].is_null());
    k.shutdown().await;
}
