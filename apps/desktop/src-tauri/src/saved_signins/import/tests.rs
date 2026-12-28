use super::*;
use std::cell::Cell;

const FIXTURE_TICKET: &str = "0123456789abcdef0123456789abcdef";

fn import_call() -> Value {
    json!({ "op": IMPORT, "workspace": "fixture-workspace", "input": { "profile": "fixture-profile" } })
}

#[test]
fn only_the_import_scope_can_come_from_the_renderer() {
    let valid = import_call();
    assert!(Call::parse(&valid).unwrap().encode().is_some());
    for workspace in [Value::Null, json!(""), json!("  "), json!(true)] {
        let mut body = valid.clone();
        body["workspace"] = workspace;
        assert!(Call::parse(&body).is_none());
    }
    let mut body = valid.clone();
    body.as_object_mut().unwrap().remove("workspace");
    assert!(Call::parse(&body).is_none());

    for input in [
        json!({}),
        json!({ "profile": "" }),
        json!({ "profile": " \t" }),
        json!({ "profile": 2 }),
        json!({ "profile": "fixture-profile", "path": "fixture.csv" }),
        json!({ "profile": "fixture-profile", "ticket": FIXTURE_TICKET }),
        json!({ "profile": "fixture-profile", "csv": "synthetic" }),
        json!({ "profile": "fixture-profile", "rows": [] }),
    ] {
        let mut body = valid.clone();
        body["input"] = input;
        assert!(Call::parse(&body).is_none());
    }
    for field in ["path", "ticket", "csv", "rows"] {
        let mut body = valid.clone();
        body[field] = json!("synthetic");
        assert!(Call::parse(&body).is_none());
    }
    let mut prepare = valid.clone();
    prepare["op"] = json!(PREPARE);
    assert!(Call::parse(&prepare).is_none());
    let mut oversized = valid;
    oversized["workspace"] = json!("x".repeat(MAX_REQUEST));
    assert!(Call::parse(&oversized).unwrap().encode().is_none());
}

#[test]
fn cancelling_sends_only_an_admitted_prepare() {
    let call = Call::parse(&import_call()).unwrap();
    let prepared = Cell::new(false);
    let focused = Cell::new(true);
    let result = perform(
        &call,
        || focused.get(),
        || {
            assert!(prepared.get());
            focused.set(false);
            Ok(None)
        },
        |body| {
            assert!(!prepared.replace(true));
            assert_eq!(
                serde_json::from_slice::<Value>(body).unwrap(),
                json!({ "op": PREPARE, "workspace": "fixture-workspace", "input": { "profile": "fixture-profile" } })
            );
            Some(json!({ "ok": { "ticket": FIXTURE_TICKET } }))
        },
    );
    assert_eq!(result, Ok(json!({ "ok": { "cancelled": true } })));
}

#[test]
fn a_selected_csv_is_committed_once_with_only_the_native_ticket_and_contents() {
    let call = Call::parse(&import_call()).unwrap();
    let dir = file::Fixture::new();
    let path = dir.0.join("fixture.csv");
    let csv = "url,username,password\nhttps://fixture.test,synthetic,fixture\n";
    std::fs::write(&path, csv).unwrap();
    let posts = Cell::new(0);
    let result = json!({"ok": { "imported": 1, "existing": 0, "duplicate": 0, "invalid": 0, "full": 0 }});
    assert_eq!(
        perform(
            &call,
            || true,
            || {
                assert_eq!(posts.get(), 1);
                Ok(Some(path))
            },
            |body| {
                let count = posts.get();
                posts.set(count + 1);
                let request = serde_json::from_slice::<Value>(body).unwrap();
                match count {
                    0 => {
                        assert_eq!(request["op"], PREPARE);
                        Some(json!({"ok": {"ticket": FIXTURE_TICKET}}))
                    }
                    1 => {
                        assert_eq!(
                            request,
                            json!({
                                "op": IMPORT,
                                "workspace": "fixture-workspace",
                                "input": {"profile": "fixture-profile", "ticket": FIXTURE_TICKET, "csv": csv}
                            })
                        );
                        Some(result.clone())
                    }
                    _ => panic!("unexpected submission"),
                }
            }
        ),
        Ok(result)
    );
    assert_eq!(posts.get(), 2);
}

#[test]
fn a_new_attachment_with_the_same_connection_details_cannot_import_the_selection() {
    let call = Call::parse(&import_call()).unwrap();
    let engine = Engine::new();
    let details = Conn {
        url: "http://127.0.0.1:4680".into(),
        token: "fixture".into(),
        version: "fixture".into(),
        pid: 1,
    };
    engine.set_connection(Some(details.clone()));
    let conn = engine.connection().unwrap();
    let session = engine.while_connected(&conn, || engine.saved_signins.current(|| {})).unwrap();
    let posts = Cell::new(0);
    let result = perform(
        &call,
        || session.current() && engine.while_connected(&conn, || ()).is_some(),
        || {
            engine.set_connection(Some(details.clone()));
            assert_eq!(engine.connection().as_deref(), Some(&details));
            Ok(Some("unread-fixture.csv".into()))
        },
        |_| {
            posts.set(posts.get() + 1);
            Some(json!({ "ok": { "ticket": FIXTURE_TICKET } }))
        },
    );
    assert_eq!(result, Err(denied()));
    assert_eq!(posts.get(), 1);
}

#[test]
fn a_malformed_prepare_never_opens_the_dialog() {
    let call = Call::parse(&import_call()).unwrap();
    for malformed in [
        json!({ "ok": { "ticket": "a".repeat(31) } }),
        json!({ "ok": { "ticket": "a".repeat(33) } }),
        json!({ "ok": { "ticket": "A".repeat(32) } }),
        json!({ "ok": { "ticket": "g".repeat(32) } }),
        json!({ "ok": { "ticket": 123 } }),
        json!({ "ok": { "ticket": FIXTURE_TICKET, "extra": "fixture" } }),
        json!({ "ok": { "ticket": FIXTURE_TICKET }, "extra": "fixture" }),
    ] {
        assert_eq!(
            perform(&call, || true, || panic!("dialog opened"), |_| Some(malformed.clone())),
            Err(unavailable())
        );
    }
}

#[test]
fn only_the_native_commit_can_use_the_larger_request_limit() {
    let csv = "\0".repeat(file::MAX_CSV_BYTES as usize);
    let body = commit_request("fixture-workspace", "fixture-profile", FIXTURE_TICKET, &csv).unwrap();
    assert!(body.len() > MAX_REQUEST && body.len() <= MAX_IMPORT_REQUEST);
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap(),
        json!({ "op": IMPORT, "workspace": "fixture-workspace", "input": { "profile": "fixture-profile", "ticket": FIXTURE_TICKET, "csv": csv } })
    );
    assert!(
        commit_request(
            "fixture-workspace",
            "fixture-profile",
            FIXTURE_TICKET,
            &"x".repeat(MAX_IMPORT_REQUEST)
        )
        .is_err()
    );
}

#[test]
fn commit_responses_only_expose_the_exact_counts_or_a_fixed_error() {
    let valid = json!({ "ok": { "imported": 1, "existing": 2, "duplicate": 3, "invalid": 4, "full": 0 } });
    assert_eq!(counts(valid.clone()), Ok(valid.clone()));
    for count in
        [json!(-1), json!(1.5), json!(true), json!("fixture"), json!(2_001), json!(file::MAX_CSV_BYTES + 1)]
    {
        let mut body = valid.clone();
        body["ok"]["full"] = count;
        assert_eq!(counts(body), Err(unavailable()));
    }
    let mut overflow = valid.clone();
    overflow["ok"]["imported"] = json!(201);
    assert_eq!(counts(overflow), Err(unavailable()));
    assert_eq!(
        counts(json!({"ok":{"imported":0,"existing":0,"duplicate":0,"invalid":0,"full":0}})),
        Err(unavailable())
    );
    let mut extra = valid.clone();
    extra["ok"]["ticket"] = json!(FIXTURE_TICKET);
    assert_eq!(counts(extra), Err(unavailable()));
    let mut missing = valid;
    missing["ok"].as_object_mut().unwrap().remove("imported");
    assert_eq!(counts(missing), Err(unavailable()));
    assert_eq!(counts(json!({ "ok": { "cancelled": true } })), Err(unavailable()));
    let diagnostic =
        json!({"error": {"code": "invalid_input", "message": "fixture", "data": {"ticket": FIXTURE_TICKET}}});
    assert_eq!(ticket(&diagnostic), Err(invalid()));
    assert_eq!(counts(diagnostic), Err(invalid()));
}

mod engine;
