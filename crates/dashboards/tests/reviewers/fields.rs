//! An ordinary pairing with no scope, role or visibility in the owner's workspace.
use super::*;

const REVIEW: &str = "dashboards.page_fields";
const CHANGE: &str = "dashboards.set_page_field";
const FIELDS: &str = "dashboards.shared_fields";
const SUBMIT: &str = "dashboards.submit_page_field";

async fn outside(k: &Kernel, me: &Ctx, id: &str, room: &str, role: Role) -> Ctx {
    let paired = pair(k, id, role);
    ok(me, "devices.set_workspaces", json!({"id":id,"workspaces":[room]})).await;
    k.ctx(paired.actor, Some(room)).with_device(Some(id), true)
}

async fn fixture(level: Autonomy) -> (Kernel, Ctx, Ctx, Value, Value) {
    let (k, me, _, d, row) = setup(level).await;
    let room = ok(&me, "workspaces.create", json!({"name":"Collection desk","kind":"business"})).await;
    let reader = outside(&k, &me, "desk", room["id"].as_str().unwrap(), Role::Member).await;
    (k, me, reader, d, row)
}

async fn offer(me: &Ctx, d: &Value, row: &Value) -> Value {
    let page = ok(me, REVIEW, target(d)).await;
    let reviewer = page["reviewers"].as_array().unwrap().iter().find(|p| p["device_id"] == "desk").unwrap();
    json!({"target":target(d),"revision":page["revision"],"device_id":"desk","destination":reviewer["destination"],
        "grant":{"widget":"steps","record_id":row["id"],"record_version":row["version"],"field":"step","values":["Waiting"],"expires_at":me.k.now()+60_000}})
}

async fn allow(me: &Ctx, reader: &Ctx, d: &Value, row: &Value) -> Value {
    ok(me, CHANGE, offer(me, d, row).await).await;
    let fields = ok(reader, FIELDS, json!({})).await;
    assert_eq!(fields.as_array().unwrap().len(), 1, "{fields}");
    json!({"revision":fields[0]["revision"],"value":"Waiting"})
}

#[tokio::test]
async fn one_cell_only_no_record_or_list_access_and_an_attributed_owner_history() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, me, reader, d, row) = fixture(level).await;
        let ws = first_workspace(&k);
        let room = reader.workspace().unwrap();
        let other = outside(&k, &me, "other-desk", room, Role::Member).await;
        let viewer = outside(&k, &me, "watcher", room, Role::Viewer).await;
        let hidden = parcel(&me, "Yellow", false).await;
        assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
        let preview = ok(&me, REVIEW, target(&d)).await;
        assert_eq!(preview["choices"].as_array().unwrap().len(), 2);
        assert!(!preview.to_string().contains("Staff only"));
        let grant = offer(&me, &d, &row).await;
        let bot = agent(&k, "reviewer");
        for unauthorized in
            [&reader, &viewer, &bot, &me.clone().with_remote_origin(true), &me.clone().with_local_script()]
        {
            assert!(unauthorized.call(REVIEW, target(&d)).await.is_err());
            assert!(unauthorized.call(CHANGE, grant.clone()).await.is_err());
        }
        let edit = allow(&me, &reader, &d, &row).await;
        let projection = ok(&reader, FIELDS, json!({})).await;
        assert_eq!(
            projection,
            json!([{"revision":edit["revision"],"page":"Today","version":1,
           "record":"Blue","label":"Step","current":"Open","values":["Waiting"],"expires_at":k.now()+60_000}])
        );
        assert_eq!(ok(&other, FIELDS, json!({})).await, json!([]));
        let fake = k.ctx(reader.actor.clone(), Some(room));
        for caller in [
            me.clone(),
            bot,
            other,
            viewer,
            fake.clone(),
            fake.clone().with_device(Some("desk"), false),
            fake.with_device(Some("other-desk"), true),
        ] {
            assert!(caller.call(SUBMIT, edit.clone()).await.is_err());
        }
        let source = k.ctx(reader.actor.clone(), Some(&ws)).with_device(Some("desk"), true);
        for op in
            ["objects.get", "objects.history", "objects.query", "objects.update", "dashboards.data", READ]
        {
            let input = match op {
                "objects.query" => json!({"type":"parcel"}),
                "objects.update" => json!({"id":row["id"],"fields":{"step":"Waiting"}}),
                "dashboards.data" | READ => target(&d),
                _ => json!({"id":row["id"]}),
            };
            for caller in [&reader, &source] {
                let error = caller.call(op, input.clone()).await.unwrap_err();
                assert!(!format!("{error:?}").contains("Staff only"));
            }
        }
        for key in [
            "id",
            "record_id",
            "field",
            "widget",
            "fields",
            "op",
            "action",
            "formula",
            "source",
            "workspace_id",
        ] {
            let mut bad = edit.clone();
            bad[key] = hidden["id"].clone();
            assert!(reader.call(SUBMIT, bad).await.is_err(), "{key}");
        }
        for value in [
            json!("Open"),
            json!(" Waiting "),
            json!(true),
            json!(null),
            json!({"op":"mail.send"}),
            json!(["Waiting"]),
        ] {
            let mut bad = edit.clone();
            bad["value"] = value;
            assert!(reader.call(SUBMIT, bad).await.is_err());
        }
        assert_eq!(ok(&reader, SUBMIT, edit.clone()).await, json!({"ok":true}));
        assert!(reader.call(SUBMIT, edit).await.is_err());
        assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
        let after = get(&me, &row).await;
        assert_eq!(after["version"], 2);
        assert_eq!(
            after["fields"],
            json!({"name":"Blue","step":"Waiting","packed":false,"notes":"Staff only"})
        );
        assert_eq!(get(&me, &hidden).await, hidden);
        let history = ok(&me, "objects.history", json!({"id":row["id"]})).await;
        assert!(history.as_array().unwrap().iter().any(|h| h["actor"] == "person:desk"
            && h["source"] == format!("page:{}:summary:1", d["id"].as_str().unwrap())));
        let activity = ok(&me, "activity.list", json!({"topics":["objects"]})).await;
        assert_eq!(activity[0]["data"]["page_field"], true);
        let feed = ok(&reader, "activity.list", json!({})).await.to_string();
        for secret in [
            "Staff only",
            "parcel",
            "Blue",
            "Yellow",
            &ws,
            row["id"].as_str().unwrap(),
            d["id"].as_str().unwrap(),
        ] {
            assert!(!feed.contains(secret), "{secret} in {feed}");
        }
    }
}

#[tokio::test]
async fn explicit_host_review_expires_and_cannot_follow_a_regrant_or_a_different_scope() {
    let (k, me, reader, d, row) = fixture(Autonomy::Prepare).await;
    let grant = offer(&me, &d, &row).await;
    for (path, value) in [
        ("/device_id", json!("phone")),
        ("/target/page", json!("other")),
        ("/target/version", json!(2)),
        ("/destination", json!(first_workspace(&k))),
        ("/grant/field", json!("notes")),
        ("/grant/record_version", json!(2)),
        ("/grant/record_id", json!("other")),
        ("/grant/widget", json!("boxes")),
        ("/grant/values", json!([])),
        ("/grant/values", json!(["Open"])),
        ("/grant/values", json!([true])),
        ("/grant/expires_at", json!(k.now())),
        ("/grant/expires_at", json!(k.now() + 8 * 86_400_000i64)),
    ] {
        let mut bad = grant.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(me.call(CHANGE, bad).await.is_err(), "{path}");
    }
    let old = allow(&me, &reader, &d, &row).await;
    let mut revoke = offer(&me, &d, &row).await;
    revoke["grant"] = Value::Null;
    ok(&me, CHANGE, revoke).await;
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    assert!(me.call(CHANGE, grant).await.is_err());
    let new = allow(&me, &reader, &d, &row).await;
    assert_ne!(old, new);
    assert!(reader.call(SUBMIT, old).await.is_err());
    k.clock().advance(60_000);
    assert!(reader.call(SUBMIT, new).await.is_err());
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    let old = allow(&me, &reader, &d, &row).await;
    let room = reader.workspace().unwrap();
    for agents in [json!({}), Value::Null] {
        ok(&me, "devices.set_agents", json!({"id":"desk","workspace_id":room,"agents":agents})).await;
        assert!(reader.call(SUBMIT, old.clone()).await.is_err());
    }
    let old = allow(&me, &reader, &d, &row).await;
    for workspaces in [json!([first_workspace(&k)]), json!([room])] {
        ok(&me, "devices.set_workspaces", json!({"id":"desk","workspaces":workspaces})).await;
        assert!(reader.call(SUBMIT, old.clone()).await.is_err());
    }
    let old = allow(&me, &reader, &d, &row).await;
    let source = first_workspace(&k);
    k.db().write(|tx| hold::put(tx, &source, hold::Why::Leaving)).unwrap();
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    k.db().write(|tx| hold::lift(tx, &source)).unwrap();
    assert!(reader.call(SUBMIT, old).await.is_err());
    let old = allow(&me, &reader, &d, &row).await;
    ok(&me, "dashboards.save", json!({"id":d["id"],"version":1,"title":"New","pages":d["pages"]})).await;
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    assert!(reader.call(SUBMIT, old).await.is_err());
    assert_eq!(get(&me, &row).await["version"], 1);
}

#[tokio::test]
async fn concurrent_changes_and_deletion_are_checked_under_the_writer() {
    let (_k, me, reader, d, row) = fixture(Autonomy::Prepare).await;
    let edit = allow(&me, &reader, &d, &row).await;
    let pending = offer(&me, &d, &row).await;
    for sql in [
        "UPDATE objects SET version=version+1 WHERE title='Blue'",
        "UPDATE devices SET role='viewer' WHERE id='desk'",
        "DELETE FROM dashboard_page_fields",
        "DELETE FROM dashboard_versions",
        "UPDATE dashboards SET archived_at=1",
        "UPDATE dashboards SET held_by='owner'",
        "UPDATE objects SET archived_at=1 WHERE title='Blue'",
    ] {
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        let race = reader.clone().with_write_check(move |db| {
            assert_eq!(db.execute(sql, [])?, 1);
            seen.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert!(race.call(SUBMIT, edit.clone()).await.is_err(), "{sql}");
        assert!(ran.load(Ordering::SeqCst));
    }
    let next =
        ok(&me, "objects.update", json!({"id":row["id"],"version":1,"fields":{"notes":"Changed privately"}}))
            .await;
    assert!(me.call(CHANGE, pending).await.is_err());
    assert!(reader.call(SUBMIT, edit).await.is_err());
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    let edit = allow(&me, &reader, &d, &next).await;
    for op in ["objects.archive", "objects.restore"] {
        ok(&me, op, json!({"id":row["id"]})).await;
        assert!(reader.call(SUBMIT, edit.clone()).await.is_err());
        assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    }
    let edit = allow(&me, &reader, &d, &get(&me, &row).await).await;
    parcel(&me, "Amber", false).await;
    assert!(reader.call(SUBMIT, edit).await.is_err());
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    assert_eq!(get(&me, &row).await["fields"]["step"], "Open");
}

#[tokio::test]
async fn an_interrupted_window_permission_or_schema_needs_a_new_review() {
    let (_k, me, reader, d, row) = fixture(Autonomy::Prepare).await;
    let edit = allow(&me, &reader, &d, &row).await;
    let other = parcel(&me, "Amber", false).await;
    ok(&me, "objects.archive", json!({"id":other["id"]})).await;
    assert!(reader.call(SUBMIT, edit).await.is_err());
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    let edit = allow(&me, &reader, &d, &row).await;
    let permission = ok(
        &me,
        "permissions.save",
        json!({"policy":{"title":"Test","rule":"deny","scope":{"tools":["objects.update"]}}}),
    )
    .await;
    ok(&me, "permissions.remove", json!({"id":permission["id"]})).await;
    assert!(reader.call(SUBMIT, edit).await.is_err());
    let edit = allow(&me, &reader, &d, &row).await;
    let mut kind = schema();
    kind["version"] = json!(1);
    kind["fields"][1]["options"] = json!(["Open", "Waiting", "Ready"]);
    ok(&me, "objects.type_save", kind.clone()).await;
    assert!(reader.call(SUBMIT, edit).await.is_err());
    let mut grant = offer(&me, &d, &row).await;
    grant["grant"]["values"] = json!(["Waiting", "Ready"]);
    ok(&me, CHANGE, grant).await;
    let shown = ok(&reader, FIELDS, json!({})).await;
    assert_eq!(shown[0]["values"], json!(["Waiting", "Ready"]));
    ok(&reader, SUBMIT, json!({"revision":shown[0]["revision"],"value":"Ready"})).await;
    assert_eq!(get(&me, &row).await["fields"]["step"], "Ready");
    kind["version"] = json!(2);
    kind["fields"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key":"computed","title":"Calculated","kind":"computed","formula":{"field":"notes"}}));
    ok(&me, "objects.type_save", kind).await;
    assert_eq!(ok(&me, REVIEW, target(&d)).await["choices"], json!([]));
}

#[tokio::test]
async fn no_buttons_or_action_aliases_and_no_generic_access_on_the_first_grant() {
    let (k, me, reader, _, row) = fixture(Autonomy::Prepare).await;
    let d = ok(
        &me,
        "dashboards.save",
        json!({"title":"Shop","pages":[{"id":"summary","title":"Desk","widgets":[{
            "id":"steps","kind":"records","title":"Orders","options":{"columns":["step"],"change":"step"},
            "query":{"records":{"type":"parcel"}}
        }]}]}),
    )
    .await;
    let edit = allow(&me, &reader, &d, &row).await;
    assert_eq!(ok(&me, "dashboards.get", json!({"id":d["id"]})).await["restricted"], true);
    let plan = k.db().read(chausar_server::transfer::plan::Plan::of).unwrap();
    for moving in [true, false] {
        assert!(!plan.arriving(moving).any(|t| t.table == "dashboard_page_fields"));
    }
    // Explicit restore must drop the grant even when the engine mark still matches.
    let copy = k.home().root().join("test-copy.sqlite");
    k.db().backup_to(&copy).unwrap();
    let mut copy = rusqlite::Connection::open(copy).unwrap();
    let count = |db: &rusqlite::Connection| {
        db.query_row("SELECT count(*) FROM dashboard_page_fields", [], |r| r.get::<_, i64>(0)).unwrap()
    };
    assert_eq!(count(&copy), 1);
    chausar_server::clear_restored_account_credentials(&mut copy).unwrap();
    assert_eq!(count(&copy), 0);
    let mut kind = schema();
    kind["version"] = json!(1);
    kind["actions"] = json!([{"name":"submit","title":"Review","op":SUBMIT,"input":edit}]);
    assert!(me.call("objects.type_save", kind.clone()).await.is_err());
    kind["actions"] =
        json!([{"name":"archive","title":"Archive","op":"objects.archive","input":{"id":"{{id}}"}}]);
    ok(&me, "objects.type_save", kind).await;
    assert_eq!(ok(&me, REVIEW, target(&d)).await["choices"], json!([]));
    assert_eq!(ok(&reader, FIELDS, json!({})).await, json!([]));
    assert!(reader.call(SUBMIT, edit).await.is_err());
}

#[tokio::test]
async fn a_checkbox_accepts_only_the_reviewed_boolean_and_never_replays_an_old_access_revision() {
    let (_k, me, reader, d, row) = fixture(Autonomy::Prepare).await;
    let mut grant = offer(&me, &d, &row).await;
    grant["grant"]["widget"] = json!("boxes");
    grant["grant"]["field"] = json!("packed");
    grant["grant"]["values"] = json!([true]);
    ok(&me, CHANGE, grant).await;
    let fields = ok(&reader, FIELDS, json!({})).await;
    assert_eq!(fields[0]["current"], false);
    assert_eq!(fields[0]["values"], json!([true]));
    let old = json!({"revision":fields[0]["revision"],"value":true});
    ok(&me, SET, edit(&me, &d, "phone", None).await).await;
    assert!(reader.call(SUBMIT, old).await.is_err());
    let fresh = ok(&reader, FIELDS, json!({})).await;
    for value in [json!("true"), json!(false), json!(1)] {
        assert!(reader.call(SUBMIT, json!({"revision":fresh[0]["revision"],"value":value})).await.is_err());
    }
    ok(&reader, SUBMIT, json!({"revision":fresh[0]["revision"],"value":true})).await;
    assert_eq!(get(&me, &row).await["fields"]["packed"], true);
}
