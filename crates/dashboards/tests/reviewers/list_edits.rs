use super::*;
use chausar_business::Business;
use std::sync::atomic::{AtomicBool, Ordering};

const UPDATE: &str = "dashboards.page_update_record";

struct Level(Autonomy);
#[async_trait::async_trait]
impl Module for Level {
    fn name(&self) -> &'static str {
        "review_level"
    }
    fn migrations(&self) -> Vec<Migration> {
        vec![]
    }
    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
    }
}

fn schema() -> Value {
    json!({"name":"parcel","title":"Parcel","plural":"Parcels","title_field":"name","fields":[
        {"key":"name","title":"Name","kind":"text","required":true},
        {"key":"step","title":"Step","kind":"select","options":["Open","Waiting"]},
        {"key":"packed","title":"Packed","kind":"boolean"},
        {"key":"notes","title":"Notes","kind":"text"}
    ]})
}

async fn parcel(c: &Ctx, name: &str, packed: bool) -> Value {
    ok(
        c,
        "objects.create",
        json!({"type":"parcel","fields":{
            "name":name,"packed":packed,"step":"Open","notes":"Staff only"
        }}),
    )
    .await
}

async fn setup(level: Autonomy) -> (Kernel, Ctx, Ctx, Value, Value) {
    let k = testkit::kernel(vec![
        Box::new(Business),
        Box::new(Dashboards),
        Box::new(ServerModule::default()),
        Box::new(Level(level)),
    ])
    .await;
    let me = owner(&k);
    let member = pair(&k, "phone", Role::Member);
    ok(&me, "objects.type_save", schema()).await;
    let row = parcel(&me, "Blue", false).await;
    let widget = |id: &str, key: &str| {
        json!({
            "kind":"records","id":id,"title":"Delivery",
            "query":{"records":{"type":"parcel","where":[{"field":"packed","op":"eq","value":false}],
                "sort":[{"field":"title","dir":"asc"}],"limit":1}},
            "options":{"columns":["step","packed"],"change":key}
        })
    };
    let d = ok(
        &me,
        "dashboards.save",
        json!({"title":"Dispatch","pages":[
            {"id":"summary","title":"Today","widgets":[widget("steps","step"),widget("boxes","packed")]},
            {"id":"other","title":"Later","widgets":[widget("later","step")]}
        ]}),
    )
    .await;
    ok(&me, SET, edit(&me, &d, "phone", Some(1)).await).await;
    (k, me, member, d, row)
}

async fn grant(me: &Ctx, d: &Value, device: &str, widget: &str) -> Value {
    let mut g = edit(me, d, device, Some(1)).await;
    g["edit_widget"] = json!(widget);
    g
}

async fn change(c: &Ctx, d: &Value, row: &Value, value: Value) -> Value {
    let page = ok(c, READ, target(d)).await;
    assert!(page["edit"].is_object(), "{page}");
    json!({"grant":page["edit"],"record_id":row["id"],"record_version":row["version"],"value":value})
}

async fn get(c: &Ctx, row: &Value) -> Value {
    ok(c, "objects.get", json!({"id":row["id"]})).await
}

#[tokio::test]
async fn only_one_reviewed_field_and_only_current_rows_in_the_filtered_window() {
    let (_k, me, member, d, row) = setup(Autonomy::Prepare).await;
    assert!(ok(&member, READ, target(&d)).await["edit"].is_null());
    let info = ok(&me, SETTINGS, target(&d)).await;
    assert_eq!(info["lists"].as_array().unwrap().len(), 2);
    assert_eq!(info["lists"][0]["field"], "step");
    for widget in ["later", "notes", "missing"] {
        assert!(me.call(SET, grant(&me, &d, "phone", widget).await).await.is_err());
    }
    let rights = ok(&me, SET, grant(&me, &d, "phone", "steps").await).await;
    assert_eq!(rights["devices"][0]["edit_widget"], "steps");
    let input = change(&member, &d, &row, json!("Waiting")).await;
    let excluded = parcel(&me, "Amber", true).await;
    let beyond = parcel(&me, "Yellow", false).await;
    for (path, v) in [
        ("/grant/field", json!("packed")),
        ("/grant/field", json!("notes")),
        ("/grant/widget", json!("boxes")),
        ("/grant/version", json!(2)),
        ("/grant/schema", json!(2)),
        ("/grant/page", json!("other")),
        ("/grant/revision", json!("old")),
        ("/record_version", json!(2)),
        ("/record_id", excluded["id"].clone()),
        ("/record_id", beyond["id"].clone()),
        ("/value", json!(" Waiting ")),
        ("/value", json!("Closed")),
        ("/value", json!(null)),
        ("/value", json!(true)),
        ("/value", json!({"step":"Waiting"})),
    ] {
        let mut bad = input.clone();
        *bad.pointer_mut(path).unwrap() = v;
        assert!(member.call(UPDATE, bad).await.is_err(), "{path}");
    }
    let mut extra = input.clone();
    extra["fields"] = json!({"notes":"Unexpected"});
    assert!(member.call(UPDATE, extra).await.is_err());
    assert_eq!(get(&me, &row).await["version"], row["version"]);
    assert_eq!(ok(&member, UPDATE, input.clone()).await, json!({"ok":true}));
    let after = get(&me, &row).await;
    assert_eq!(after["fields"], json!({"name":"Blue","packed":false,"step":"Waiting","notes":"Staff only"}));
    assert!(member.call(UPDATE, input).await.is_err());
    ok(&me, SET, grant(&me, &d, "phone", "boxes").await).await;
    let check = change(&member, &d, &after, json!(true)).await;
    ok(&member, UPDATE, check).await;
    assert_eq!(get(&me, &row).await["fields"]["packed"], true);
    assert!(
        member.call(UPDATE, change(&member, &d, &get(&me, &row).await, json!(false)).await).await.is_err()
    );
}

#[tokio::test]
async fn the_named_secure_member_alone_can_use_the_grant_at_every_autonomy() {
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let (k, me, member, d, row) = setup(level).await;
        let other = pair(&k, "other", Role::Member);
        let viewer = pair(&k, "viewer", Role::Viewer);
        for id in ["viewer", "other"] {
            ok(&me, SET, edit(&me, &d, id, Some(1)).await).await;
        }
        assert!(me.call(SET, grant(&me, &d, "viewer", "steps").await).await.is_err());
        let allow = grant(&me, &d, "phone", "steps").await;
        let bot = agent(&k, "test");
        assert!(bot.call(SET, allow.clone()).await.is_err());
        assert!(member.call(SET, allow.clone()).await.is_err());
        ok(&me, SET, allow).await;
        ok(&me, SET, grant(&me, &d, "other", "steps").await).await;
        let input = change(&member, &d, &row, json!("Waiting")).await;
        let other_input = change(&other, &d, &row, json!("Waiting")).await;
        assert_ne!(input["grant"]["revision"], other_input["grant"]["revision"]);
        let forged = k.ctx(member.actor.clone(), Some(&first_workspace(&k)));
        for caller in [
            me.clone(),
            viewer,
            other,
            bot,
            forged.clone(),
            forged.clone().with_device(Some("other"), true),
            forged.with_device(Some("phone"), false),
        ] {
            assert!(caller.call(UPDATE, input.clone()).await.is_err());
        }
        let ws = first_workspace(&k);
        let outside = ok(&me, "workspaces.create", json!({"name":"Elsewhere","kind":"business"})).await;
        ok(&me, "devices.set_workspaces", json!({"id":"phone","workspaces":[outside["id"]]})).await;
        assert!(member.call(UPDATE, input.clone()).await.is_err());
        let away = k.ctx(member.actor.clone(), outside["id"].as_str()).with_device(Some("phone"), true);
        assert!(away.call(UPDATE, input.clone()).await.is_err());
        ok(&me, "devices.set_workspaces", json!({"id":"phone","workspaces":[ws]})).await;
        assert!(member.call(UPDATE, input).await.is_err());
        assert_eq!(get(&me, &row).await["version"], row["version"]);
    }
}

#[tokio::test]
async fn stale_access_schema_version_and_regrant_never_reuse_an_open_edit() {
    let (k, me, member, d, row) = setup(Autonomy::Prepare).await;
    ok(&me, SET, grant(&me, &d, "phone", "steps").await).await;
    let old = change(&member, &d, &row, json!("Waiting")).await;
    ok(&me, SET, edit(&me, &d, "phone", Some(1)).await).await;
    assert!(ok(&member, READ, target(&d)).await["edit"].is_null());
    assert!(member.call(UPDATE, old.clone()).await.is_err());
    ok(&me, SET, grant(&me, &d, "phone", "steps").await).await;
    assert!(member.call(UPDATE, old).await.is_err());
    let old = change(&member, &d, &row, json!("Waiting")).await;
    let pending = grant(&me, &d, "phone", "boxes").await;
    let mut kind = schema();
    kind["version"] = json!(1);
    kind["fields"][1]["title"] = json!("Next step");
    ok(&me, "objects.type_save", kind).await;
    assert!(me.call(SET, pending).await.is_err());
    assert!(member.call(UPDATE, old).await.is_err());
    assert!(ok(&member, READ, target(&d)).await["edit"].is_null());
    ok(&me, SET, grant(&me, &d, "phone", "steps").await).await;
    let old = change(&member, &d, &row, json!("Waiting")).await;
    let next =
        ok(&me, "dashboards.save", json!({"id":d["id"],"version":1,"title":"New","pages":d["pages"]})).await;
    assert!(member.call(UPDATE, old).await.is_err());
    assert!(ok(&member, READ, target(&next)).await["edit"].is_null());
    ok(&me, SET, grant(&me, &next, "phone", "steps").await).await;
    assert!(ok(&member, READ, target(&d)).await["edit"].is_null());
    let old = change(&member, &next, &row, json!("Waiting")).await;
    let ws = first_workspace(&k);
    for agents in [json!({}), json!(null)] {
        ok(&me, "devices.set_agents", json!({"id":"phone","workspace_id":ws,"agents":agents})).await;
        assert!(member.call(UPDATE, old.clone()).await.is_err());
    }
    let old = change(&member, &next, &row, json!("Waiting")).await;
    k.db().write(|tx| hold::put(tx, &ws, hold::Why::Leaving)).unwrap();
    assert!(member.call(UPDATE, old.clone()).await.is_err());
    k.db().write(|tx| hold::lift(tx, &ws)).unwrap();
    assert!(member.call(UPDATE, old).await.is_err());
    let old = change(&member, &next, &row, json!("Waiting")).await;
    ok(&me, SET, edit(&me, &next, "phone", None).await).await;
    assert!(member.call(UPDATE, old).await.is_err());
    assert_eq!(get(&me, &row).await["version"], row["version"]);
}

#[tokio::test]
async fn membership_grant_and_query_window_are_rechecked_inside_the_record_write() {
    let (_k, me, member, d, row) = setup(Autonomy::Prepare).await;
    ok(&me, SET, grant(&me, &d, "phone", "steps").await).await;
    let input = change(&member, &d, &row, json!("Waiting")).await;
    parcel(&me, "Yellow", false).await;
    // Inject the race immediately before the inner check. Its transaction rolls back on refusal.
    for sql in [
        "UPDATE devices SET revoked_at=1 WHERE id='phone'",
        "UPDATE devices SET role='viewer' WHERE id='phone'",
        "DELETE FROM dashboard_page_reviewers WHERE device_id='phone'",
        "UPDATE dashboards SET version=version+1",
        "UPDATE objects SET title='Amber' WHERE title='Yellow'",
    ] {
        let ran = Arc::new(AtomicBool::new(false));
        let seen = ran.clone();
        let racing = member.clone().with_write_check(move |db| {
            assert_eq!(db.execute(sql, [])?, 1);
            seen.store(true, Ordering::SeqCst);
            Ok(())
        });
        assert!(racing.call(UPDATE, input.clone()).await.is_err(), "{sql}");
        assert!(ran.load(Ordering::SeqCst), "{sql}");
        assert_eq!(get(&me, &row).await["version"], row["version"]);
    }
    ok(&member, UPDATE, input).await;
}

#[tokio::test]
async fn one_destination_survives_restart_and_cannot_be_widened_by_omission_or_a_stale_editor() {
    let (k, me, member, d, row) = setup(Autonomy::Prepare).await;
    let other = pair(&k, "tablet", Role::Member);
    ok(&me, SET, edit(&me, &d, "tablet", Some(1)).await).await;
    ok(&me, SET, grant(&me, &d, "phone", "steps").await).await;
    let open = change(&member, &d, &row, json!("Waiting")).await;
    let mut limit = grant(&me, &d, "phone", "steps").await;
    let mut no_choice = limit.clone();
    no_choice["all_values"] = json!(false);
    assert!(me.call(SET, no_choice).await.is_err());
    for invalid in [json!(null), json!("Closed"), json!(true), json!(["Waiting"])] {
        limit["edit_value"] = invalid;
        assert!(me.call(SET, limit.clone()).await.is_err());
    }
    limit["edit_value"] = json!("Waiting");
    assert!(me.clone().with_local_script().call(SET, limit.clone()).await.is_err());
    let result = ok(&me, SET, limit).await;
    assert_eq!(result["lists"][0]["values"], json!(["Open", "Waiting"]));
    assert_eq!(result["lists"][1]["values"], json!([true, false]));
    assert!(member.call(UPDATE, open).await.is_err());
    let home = k.home().clone();
    k.shutdown().await;
    drop((other, member, me, k));

    let k = testkit::open(
        home,
        chausar_kernel::Clock::manual(testkit::START),
        vec![
            Box::new(Business),
            Box::new(Dashboards),
            Box::new(ServerModule::default()),
            Box::new(Level(Autonomy::Prepare)),
        ],
    );
    k.start().await.unwrap();
    let me = owner(&k);
    let reader = |id: &str| {
        k.ctx(Actor::Person { device_id: id.into(), role: Role::Member }, Some(&first_workspace(&k)))
            .with_device(Some(id), true)
    };
    let member = reader("phone");
    let other = reader("tablet");
    let input = change(&member, &d, &row, json!("Waiting")).await;
    assert_eq!(input["grant"]["edit_value"], "Waiting");
    assert!(other.call(UPDATE, input.clone()).await.is_err());
    assert!(ok(&other, READ, target(&d)).await["edit"].is_null());
    ok(&member, UPDATE, input).await;
    let saved = get(&me, &row).await;
    let mut back = change(&member, &d, &saved, json!("Open")).await;
    assert!(member.call(UPDATE, back.clone()).await.is_err());
    back["grant"].as_object_mut().unwrap().remove("edit_value");
    assert!(member.call(UPDATE, back).await.is_err());
    let mut widen = grant(&me, &d, "phone", "steps").await;
    assert!(me.call(SET, widen.clone()).await.is_err());
    widen["all_values"] = json!(true);
    ok(&me, SET, widen).await;
    ok(&member, UPDATE, change(&member, &d, &saved, json!("Open")).await).await;
    let mut limit = grant(&me, &d, "phone", "boxes").await;
    limit["edit_value"] = json!(false);
    ok(&me, SET, limit).await;
    let input = change(&member, &d, &get(&me, &row).await, json!(true)).await;
    assert_eq!(input["grant"]["edit_value"], false);
    assert!(member.call(UPDATE, input).await.is_err());
    assert_eq!(get(&me, &row).await["fields"]["packed"], false);
}

mod fields;
