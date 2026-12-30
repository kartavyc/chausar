use super::*;
use tauri::Url;

#[test]
fn only_allowlisted_saved_sign_in_calls_and_their_fields_are_accepted() {
    for (name, input) in [
        ("list", json!({ "profile": "test-profile" })),
        ("unlock", json!({ "profile": "test-profile" })),
        ("lock", json!({ "profile": "test-profile" })),
        (
            "create",
            json!({ "profile": "test-profile", "origin": "https://example.test", "username": "", "password": "fixture" }),
        ),
        (
            "update",
            json!({ "profile": "test-profile", "id": "test-id", "revision": "test-revision", "origin": "https://example.test", "username": "", "password": "fixture" }),
        ),
        ("delete", json!({ "profile": "test-profile", "id": "test-id", "revision": "test-revision" })),
    ] {
        let body = json!({ "op": format!("browser.saved_signins_{name}"), "input": input, "workspace": "test-workspace" });
        let call = Call::parse(&body).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&call.encode().unwrap()).unwrap(), body);
    }

    for invalid in [
        json!({ "op": "tools.call", "input": {}, "workspace": null }),
        json!({ "op": "browser.saved_signins_fill", "input": { "profile": "p" } }),
        json!({ "op": "browser.saved_signins_list ", "input": { "profile": "p" } }),
        json!({ "op": "browser_saved_signins_list", "input": { "profile": "p" } }),
        json!({ "op": "browser.saved_signins_list", "input": [] }),
        json!({ "op": "browser.saved_signins_list", "input": { "profile": false } }),
        json!({ "op": "browser.saved_signins_list", "input": { "profile": "p", "password": "fixture" } }),
        json!({ "op": "browser.saved_signins_update", "input": { "profile": "p", "origin": "https://example.test", "username": "", "password": "fixture" } }),
        json!({ "op": "browser.saved_signins_delete", "input": { "profile": "p", "id": "i" } }),
        json!({ "op": "browser.saved_signins_list", "input": { "profile": "p" }, "workspace": [] }),
        json!({ "op": "browser.saved_signins_list", "input": { "profile": "p" }, "address": "http://127.0.0.1:1234" }),
        json!({ "op": "browser.saved_signins_list", "input": { "profile": "p" }, "token": "caller-value" }),
    ] {
        assert!(Call::parse(&invalid).is_none());
    }
    let oversized = json!({ "op": "browser.saved_signins_create", "input": {
        "profile": "test-profile", "origin": "https://example.test", "username": "", "password": "x".repeat(MAX_REQUEST),
    } });
    assert!(Call::parse(&oversized).unwrap().encode().is_none());
}

#[test]
fn contact_calls_require_exact_typed_fields_and_interactive_fill() {
    let mut save = json!({
        "op": "browser.saved_signins_contacts_create",
        "input": {
            "profile": "fixture", "origin": "https://contacts.test:8443",
            "fields": { "name": "synthetic-contact", "postal-code": "fixture-post" }
        },
        "workspace": "fixture-workspace"
    });
    assert!(Call::parse(&save).is_some());
    save["input"]["fields"]["address-line1"] = json!(12);
    assert!(Call::parse(&save).is_none());
    save["input"]["fields"] = json!({"password": "forbidden-fixture"});
    assert!(Call::parse(&save).is_none());
    let mut fill = json!({
        "op": "browser.saved_signins_contacts_fill",
        "input": { "profile": "fixture", "id": "fixture-id", "revision": "fixture-revision",
            "origin": "https://contacts.test:8443", "tab": "private", "document": "current", "field": "name" }
    });
    assert!(Call::parse(&fill).is_some());
    fill["op"] = json!("browser.saved_signins_fill");
    assert!(Call::parse(&fill).is_none());
    fill["input"]["field"] = json!("current-password");
    assert!(Call::parse(&fill).is_some());
    assert!(!Operation::SigninFill.allowed(false, || true));
    assert!(!Operation::SigninFill.allowed(true, || false));
    fill["input"]["selector"] = json!("#unsupported");
    assert!(Call::parse(&fill).is_none());
    assert!(Operation::ContactsFill.allowed(true, || true));
    assert!(!Operation::ContactsFill.allowed(true, || false));
    assert!(!Operation::ContactsFill.allowed(false, || true));
    assert!(Operation::ContactsLock.allowed(true, || false));
}

#[test]
fn only_a_trusted_main_window_can_lock_in_the_background() {
    let installed = Url::parse(if cfg!(target_os = "windows") {
        "http://tauri.localhost/"
    } else {
        "tauri://localhost/"
    })
    .unwrap();
    for label in ["main", "main-2"] {
        let trusted = crate::permissions::main_local(label, label, &installed);
        assert!(trusted);
        for op in [
            Operation::List,
            Operation::Unlock,
            Operation::Create,
            Operation::Update,
            Operation::Delete,
            Operation::Import,
        ] {
            assert!(op.allowed(trusted, || true));
            assert!(!op.allowed(trusted, || false));
        }
        assert!(Operation::Lock.allowed(trusted, || false));
    }
    let page_app = Url::parse("chausar-page://localhost/index.html").unwrap();
    let guest = Url::parse("http://127.0.0.1:4680/").unwrap();
    let external = Url::parse("https://guest.example.test/").unwrap();
    for (view, window, url) in [
        ("compact", "compact", &installed),
        ("main", "main-2", &installed),
        ("main-preview", "main-preview", &installed),
        ("page-1", "page-1", &installed),
        ("main", "main", &page_app),
        ("main", "main", &guest),
        ("main", "main", &external),
    ] {
        let trusted = crate::permissions::main_local(view, window, url);
        assert!(!Operation::List.allowed(trusted, || true));
        assert!(!Operation::Lock.allowed(trusted, || false));
        assert!(!Operation::Import.allowed(trusted, || true));
    }
}

#[test]
fn the_private_endpoint_requires_a_matching_local_engine_identity() {
    let mut listener = Listener {
        pid: 123,
        addr: "127.0.0.1:4680".parse().unwrap(),
        url: "http://127.0.0.1:4680".into(),
        version: "fixture".into(),
        started_at: 1,
    };
    let mut conn = Conn {
        url: listener.url.clone(),
        token: "owner-fixture".into(),
        version: "fixture".into(),
        pid: 123,
    };
    assert!(listener.matches(&conn));
    conn.pid = 2;
    assert!(!listener.matches(&conn));
    conn.pid = listener.pid;
    for addr in ["0.0.0.0:4680", "192.0.2.1:4680", "127.0.0.1:0"] {
        listener.addr = addr.parse().unwrap();
        listener.url = format!("http://{}", listener.addr);
        conn.url.clone_from(&listener.url);
        assert!(!listener.matches(&conn));
    }
    listener.addr = "[::1]:4680".parse().unwrap();
    listener.url = "http://[::1]:4680".into();
    conn.url.clone_from(&listener.url);
    assert!(listener.matches(&conn));
    listener.url.push_str("?relay=1");
    conn.url.clone_from(&listener.url);
    assert!(!listener.matches(&conn));
}

#[test]
fn an_identical_engine_reattachment_discards_the_old_saved_sign_in_response() {
    let engine = Engine::new();
    let details = Conn {
        url: "http://127.0.0.1:4680".into(),
        token: "owner-fixture".into(),
        version: "fixture".into(),
        pid: 123,
    };
    engine.set_connection(Some(details.clone()));
    let first_conn = engine.connection().unwrap();
    let first = engine.while_connected(&first_conn, || engine.saved_signins.current(|| {})).unwrap();
    let completed = json!({ "ok": { "locked": false, "entries": ["synthetic-metadata"] } });
    assert_eq!(first.response(Some(completed.clone())), completed);

    engine.set_connection(None);
    assert_eq!(first.response(Some(completed.clone())), unavailable());
    engine.set_connection(Some(details));
    let next_conn = engine.connection().unwrap();
    assert_eq!(first_conn.as_ref(), next_conn.as_ref());
    assert!(engine.while_connected(&first_conn, || ()).is_none());
    let next = engine.saved_signins.current(|| {});
    assert!(!Arc::ptr_eq(&first, &next));
    assert_eq!(first.response(Some(completed)), unavailable());
    assert!(
        first
            .post(Path::new("unused"), &first_conn, b"unused", || panic!("retired call dispatched"))
            .is_none()
    );
}

#[test]
fn malformed_proofs_and_unexpected_replies_fail_closed() {
    for value in [
        "".into(),
        "a".repeat(63),
        "a".repeat(65),
        "A".repeat(64),
        "g".repeat(64),
        format!("{}\n", "a".repeat(63)),
    ] {
        assert!(proof(value.as_bytes()).is_none());
    }
    let success = json!({ "ok": { "locked": true, "entries": [] } });
    let failure = denied();
    assert_eq!(reply(200, success.clone()), Some(success.clone()));
    assert_eq!(reply(403, failure.clone()), Some(failure.clone()));
    assert!(reply(302, success.clone()).is_none());
    assert!(reply(200, failure).is_none());
    assert!(reply(403, success).is_none());
    assert!(reply(200, json!({ "ok": {}, "extra": "fixture" })).is_none());
}

#[test]
fn only_an_empty_picker_cancellation_can_return_before_focus() {
    let cancelled = json!({"ok":{"cancelled":true}});
    assert!(Operation::Import.cancelled_import(Some(&cancelled)));
    assert!(!Operation::List.cancelled_import(Some(&cancelled)));
    assert!(!Operation::Import.cancelled_import(None));
    for other in [
        json!({"ok":{"cancelled":true,"extra":"fixture"}}),
        json!({"ok":{"cancelled":true},"extra":"fixture"}),
        json!({"ok":{"cancelled":false}}),
        json!({"ok":{"imported":1}}),
        json!({"error":{"code":"unavailable"}}),
    ] {
        assert!(!Operation::Import.cancelled_import(Some(&other)));
    }
}
