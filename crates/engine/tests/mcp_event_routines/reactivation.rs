use super::*;
use chausar_kernel::DAY;

impl Watch {
    async fn review(&self, server: &Value, arguments: Value) {
        let owner = testkit::owner(&self.k);
        let types = call(&owner, "mcp.event_types", json!({"id":server})).await;
        let event = &types[0];
        let draft = call(
            &owner,
            "routines.save",
            json!({
                "id":self.id,"title":"New parcels","schedule":{"every":"1m"},"do":{"op":"fixture.check"},
                "paused":true,"check":{"mcp_event":{"server_id":server,"name":event["name"],
                    "connection":event["connection"],"definition":event["definition"],"arguments":arguments
                }}
            }),
        )
        .await;
        call(&owner, "routines.resume", json!({"id":self.id,"hash":draft["hash"],"read":true})).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reactivation_discards_old_positions_but_only_starts_work_for_new_parcels() {
    for change in ["enabled", "revised"] {
        let w = Watch::new().await;
        let owner = testkit::owner(&w.k);
        let routine = call(&owner, "routines.get", json!({"id":w.id})).await;
        let server = &routine["check"]["mcp_event"]["server_id"];
        let mut first = page("opaque-b", false, &[1]);
        first["nextPollMs"] = json!(900_000);
        w.queue([page("opaque-a", true, &[]), first]);
        w.tick(1, "done").await;
        assert_eq!(w.actions(), 1);
        if change == "enabled" {
            for enabled in [false, true] {
                call(&owner, "mcp.set_enabled", json!({"id":server,"enabled":enabled})).await;
            }
        } else {
            *w.service.mode.lock().unwrap() = "revised";
        }
        // Only a changed definition needs to wait out the original server delay.
        w.clock.advance(if change == "enabled" { MINUTE } else { 900_000 });
        w.settled(2, "failed").await;
        w.paused().await;
        assert_eq!(w.service.polls.lock().unwrap().len(), 2);
        w.review(server, json!({"depot":"north"})).await;
        w.queue([page("opaque-a", false, &[1]), page("opaque-b", false, &[1, 2])]);
        w.tick(3, "quiet").await;
        assert_eq!(w.actions(), 1);
        w.tick(4, "done").await;
        assert_eq!(
            w.check()["events"],
            json!([{"timestamp":"2026-01-05T04:30:00+00:00","data":{"parcel":2}}])
        );
        assert_eq!(w.actions(), 2);
        assert_eq!(
            *w.service.polls.lock().unwrap(),
            [Value::Null, json!("opaque-a"), Value::Null, json!("opaque-a")]
        );
        w.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_poll_after_restart_warns_only_beyond_two_days_since_activation() {
    for elapsed in [2 * DAY, 2 * DAY + 1] {
        let mut w = Watch::new().await;
        // The time spent paused does not count. The first due slot is a minute
        // after activation and would still be inside the window in both cases.
        {
            let owner = testkit::owner(&w.k);
            let r = call(&owner, "routines.pause", json!({"id":w.id})).await;
            w.clock.advance(3 * DAY);
            call(&owner, "routines.resume", json!({"id":w.id,"hash":r["hash"],"read":true})).await;
        }
        assert!(w.progress().is_null());
        w.queue([page("opaque-first", false, &[])]);
        let home = w.k.home().clone();
        w.k.shutdown().await;
        drop(w.k);
        w.clock.advance(elapsed);
        w.k = testkit::open(home, w.clock.clone(), modules());
        w.k.start().await.unwrap();
        let log = w.settled(1, "quiet").await;
        assert_eq!(
            log["recovery"].as_str().is_some_and(|s| s.contains("missing")),
            elapsed > 2 * DAY,
            "{log}"
        );
        assert_eq!(w.actions(), 0);
        assert_eq!(*w.service.polls.lock().unwrap(), [Value::Null]);
        w.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changed_selector_installation_or_credential_has_independent_parcel_ids() {
    for change in ["south", "installation", "credential"] {
        let w = Watch::new().await;
        let owner = testkit::owner(&w.k);
        w.queue([page("opaque-a", false, &[1]), page("opaque-a", false, &[1])]);
        w.tick(1, "done").await;
        let r = call(&owner, "routines.pause", json!({"id":w.id})).await;
        let id = &r["check"]["mcp_event"]["server_id"];
        match change {
            "south" => {
                *w.service.mode.lock().unwrap() = "south";
                w.review(id, json!({"depot":"south"})).await;
            }
            "installation" => {
                let listed = call(&owner, "mcp.event_servers", json!({})).await;
                let other = call(
                    &owner,
                    "mcp.add",
                    json!({"name":"Second","transport":{
                        "kind":"http","url":listed[0]["address"]
                    }}),
                )
                .await;
                w.review(&other["id"], json!({"depot":"north"})).await;
            }
            _ => {
                // Simulate a replacement account grant on the same installation.
                w.k.db()
                    .write(|tx| {
                        let id = id.as_str().unwrap();
                        w.k.vault().put(
                            tx,
                            &format!("mcp:{id}:token"),
                            &chausar_kernel::Secret::new("fixture"),
                        )?;
                        tx.execute("UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE id=?", [id])?;
                        Ok(())
                    })
                    .unwrap();
                w.review(id, json!({"depot":"north"})).await;
            }
        }
        w.tick(2, "done").await;
        assert_eq!(w.actions(), 2);
        assert_eq!(*w.service.polls.lock().unwrap(), [Value::Null, Value::Null]);
        w.close().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reordered_filter_still_selects_the_same_parcels_after_review() {
    let w = Watch::new().await;
    let owner = testkit::owner(&w.k);
    let r = call(&owner, "routines.pause", json!({"id":w.id})).await;
    let server = &r["check"]["mcp_event"]["server_id"];
    *w.service.mode.lock().unwrap() = "filter";
    w.review(server, json!({"depot":"north","filter":{"zone":1,"aisle":2}})).await;
    w.queue([page("opaque-a", false, &[1]), page("opaque-b", false, &[1])]);
    w.tick(1, "done").await;
    call(&owner, "routines.pause", json!({"id":w.id})).await;
    w.review(server, json!({"filter":{"aisle":2,"zone":1},"depot":"north"})).await;
    w.tick(2, "quiet").await;
    assert_eq!(w.actions(), 1);
    w.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rediscovery_refreshes_an_expired_grant_without_replaying_parcels() {
    let w = Watch::new().await;
    let owner = testkit::owner(&w.k);
    let r = call(&owner, "routines.pause", json!({"id":w.id})).await;
    let server = &r["check"]["mcp_event"]["server_id"];
    let id = server.as_str().unwrap();
    let servers = call(&owner, "mcp.event_servers", json!({})).await;
    let url = servers[0]["address"].as_str().unwrap();
    // Start with a grant and checkpoint from before grant tracking.
    let oauth = json!({"client_id":"fixture","resource":url,
        "token_endpoint":url.replace("/mcp","/token"),"expires_at":w.k.now()+3*MINUTE});
    w.k.db()
        .write(|tx| {
            tx.execute("UPDATE mcp_servers SET oauth=? WHERE id=?", (oauth.to_string(), id))?;
            for (name, value) in [("token", "fixture-a"), ("refresh", "fixture-first")] {
                w.k.vault().put(tx, &format!("mcp:{id}:{name}"), &chausar_kernel::Secret::new(value))?;
            }
            Ok(())
        })
        .unwrap();
    w.review(server, json!({"depot":"north"})).await;
    w.queue([page("opaque-a", false, &[1])]);
    w.tick(1, "done").await;
    let source = w.progress()["source"].clone();
    assert!(source.is_string());
    for (log, token) in [(2, "fixture-b"), (3, "fixture-c")] {
        call(&owner, "routines.pause", json!({"id":w.id})).await;
        for enabled in [false, true] {
            call(&owner, "mcp.set_enabled", json!({"id":server,"enabled":enabled})).await;
        }
        w.clock.advance(3 * MINUTE);
        w.review(server, json!({"depot":"north"})).await;
        assert_eq!(w.k.vault().get(&format!("mcp:{id}:token")).unwrap().unwrap().expose(), token);
        assert_eq!(w.progress()["source"], source);
        w.queue([page("opaque-b", false, &[1])]);
        w.tick(log, "quiet").await;
        assert_eq!(w.actions(), 1);
    }
    w.queue([page("opaque-c", false, &[1, 2])]);
    w.tick(4, "done").await;
    assert_eq!(w.check()["events"].as_array().unwrap().len(), 1);
    assert_eq!(w.check()["events"][0]["data"]["parcel"], 2);
    assert_eq!(*w.service.polls.lock().unwrap(), [Value::Null, Value::Null, Value::Null, json!("opaque-b")]);
    w.close().await;
}
