use chausar_dashboards::{Dashboards, hash};
use chausar_kernel::testkit::{self, first_workspace, owner};
use chausar_kernel::{Actor, Clock, Code, Ctx, DAY, Kernel, Module, Role};
use chausar_server::ServerModule;
use rusqlite::params;
use serde_json::{Value, json};

fn modules() -> Vec<Box<dyn Module>> {
    vec![Box::new(Dashboards), Box::new(ServerModule::default())]
}

async fn call(c: &Ctx, op: &str, input: Value) -> Value {
    c.call(op, input).await.unwrap_or_else(|e| panic!("{op}: {e:?}"))
}

async fn board(c: &Ctx) -> Value {
    call(c, "dashboards.save", json!({
        "title": "Manuals",
        "pages": [
            {"id":"delivery", "title":"Delivery", "widgets":[{"kind":"text","title":"First","options":{"text":"Read the instructions."}}]},
            {"id":"pickup", "title":"Pickup", "widgets":[{"kind":"text","title":"Second","options":{"text":"Bring a receipt."}}]}
        ]
    })).await
}

async fn publish(c: &Ctx, board: &Value, protection: Option<&str>) -> Value {
    let preview =
        call(c, "dashboards.publish_preview", json!({"id":board["id"], "protection":protection})).await;
    call(
        c,
        "dashboards.publish",
        json!({"id":board["id"], "content":preview["content"], "protection":protection}),
    )
    .await
}

fn device(k: &Kernel, id: &str, role: Role) -> Ctx {
    k.ctx(Actor::Person { device_id: id.into(), role }, None).with_device(Some(id), true)
}

fn viewer(k: &Kernel, id: &str) -> Ctx {
    let workspace = first_workspace(k);
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
             VALUES(?1,'Same display name','viewer',?1,?2,?3)",
                params![id, tx.now, json!([workspace]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    device(k, id, Role::Viewer)
}

async fn get(c: &Ctx, share: &Value) -> Value {
    call(c, "dashboards.reader_state", share.clone()).await
}

async fn save(c: &Ctx, share: &Value, initial: &Value, change: Value) -> Value {
    call(
        c,
        "dashboards.reader_save",
        json!({"share": share, "binding": initial["binding"], "change": change}),
    )
    .await
}

#[tokio::test]
async fn personal_state_survives_restart_and_republication_but_old_links_stop_at_once() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let k = testkit::open(home.clone(), clock.clone(), modules());
    k.start().await.unwrap();
    let me = owner(&k);
    let a = viewer(&k, "reader_a");
    let b = viewer(&k, "reader_b");
    let d = board(&me).await;
    let link = publish(&me, &d, None).await;
    let mut share = json!({"token":link["token"], "page":hash("delivery")});
    let empty = get(&a, &share).await;
    assert_eq!(empty["state"]["note"], "");
    assert_eq!(get(&b, &share).await["state"], empty["state"]);

    let elsewhere =
        call(&me, "workspaces.create", json!({"name":"Unrelated workspace","kind":"business"})).await;
    let note = format!("Individual reader only <script>नोट</script> {}", elsewhere["id"].as_str().unwrap());
    let edit = json!({"field":"note","note":note,"revision":0});
    let saved = save(&a, &share, &empty, edit.clone()).await;
    assert_eq!(saved["state"]["note_revision"], 1);
    assert_eq!(save(&a, &share, &empty, edit).await, saved, "replayed write is idempotent");
    let checked = save(&a, &share, &empty, json!({"field":"check","checked":true,"revision":0})).await;
    assert_eq!(checked["state"]["note"], note, "different fields merge");
    assert_eq!(checked["state"]["checked"], true);
    let stale = save(&a, &share, &empty, json!({"field":"note","note":"Overwrite","revision":0})).await;
    assert_eq!(stale["conflict"], true);
    assert_eq!(stale["state"]["note"], note);

    let spoof = json!({"share":share,"binding":empty["binding"],"change":{"field":"note","note":"Spoof","revision":0}});
    assert_eq!(b.call("dashboards.reader_save", spoof).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(get(&b, &share).await["state"]["note"], "");
    assert_eq!(get(&me, &share).await["state"]["note"], "");
    assert_eq!(get(&a, &json!({"token":link["token"],"page":hash("pickup")})).await["state"]["note"], "");
    assert!(
        a.call("dashboards.reader_state", json!({"token":link["token"],"page":hash("unknown")}))
            .await
            .is_err()
    );
    assert_eq!(
        a.call(
            "dashboards.reader_state",
            json!({"token":link["token"],"page":hash("delivery"),"reader":"reader_b"})
        )
        .await
        .unwrap_err()
        .code,
        Code::InvalidInput
    );
    let no_transport = k.ctx(a.actor.clone(), None);
    assert_eq!(
        no_transport.call("dashboards.reader_state", share.clone()).await.unwrap_err().code,
        Code::AuthRequired
    );
    assert_eq!(
        testkit::agent(&k, "agt_missing").call("dashboards.reader_save", json!({
            "share":share, "binding":empty["binding"], "change":{"field":"note","note":"Agent overwrite","revision":1}
        })).await.unwrap_err().code,
        Code::Denied
    );
    k.shutdown().await;

    let k = testkit::open(home, clock, modules());
    k.start().await.unwrap();
    let a = device(&k, "reader_a", Role::Viewer);
    let me = owner(&k);
    assert_eq!(get(&a, &share).await, checked);
    let mut pages = d["pages"].as_array().unwrap().clone();
    pages.swap(0, 1);
    pages[1]["title"] = "Updated delivery".into();
    let updated = call(
        &me,
        "dashboards.save",
        json!({
            "id":d["id"], "version":d["version"], "title":"Revised manuals", "pages":pages
        }),
    )
    .await;
    call(&me, "dashboards.unpublish", json!({"id":d["id"]})).await;
    assert_eq!(a.call("dashboards.reader_state", share.clone()).await.unwrap_err().code, Code::NotFound);
    assert_eq!(a.call("dashboards.reader_save", json!({
        "share":share,"binding":empty["binding"],"change":{"field":"check","checked":false,"revision":1}
    })).await.unwrap_err().code, Code::NotFound);
    let next = publish(&me, &updated, None).await;
    share["token"] = next["token"].clone();
    assert_eq!(get(&a, &share).await, checked);

    let logs = k.db().events_after(0, 100).unwrap();
    assert!(logs.iter().all(|e| !e.data.to_string().contains("Individual reader only")));
    call(&me, "devices.revoke", json!({"id":"reader_a"})).await;
    assert_eq!(a.call("dashboards.reader_state", share).await.unwrap_err().code, Code::AuthRequired);
}

#[tokio::test]
async fn a_passcode_proof_is_bound_to_one_active_share_and_is_never_a_reader_identity() {
    let k = testkit::kernel(modules()).await;
    let me = owner(&k);
    let a = viewer(&k, "reader_a");
    let d = board(&me).await;
    let link = publish(&me, &d, Some("day")).await;
    let mut share = json!({"token":link["token"],"page":"overview"});
    assert_eq!(a.call("dashboards.reader_state", share.clone()).await.unwrap_err().code, Code::NotFound);
    let code_hash: String = k
        .db()
        .read(|db| Ok(db.query_row("SELECT code_hash FROM dashboard_shares", [], |r| r.get(0))?))
        .unwrap();
    share["proof"] = chausar_server::guard::page_reader_proof(&code_hash).into();
    let empty = get(&a, &share).await;
    let insecure = k.ctx(a.actor.clone(), None).with_device(Some("reader_a"), false);
    assert_eq!(
        insecure.call("dashboards.reader_state", share.clone()).await.unwrap_err().code,
        Code::AuthRequired
    );
    let too_long = a
        .call(
            "dashboards.reader_save",
            json!({
                "share":share, "binding":empty["binding"],
                "change":{"field":"note","note":"आ".repeat(4_001),"revision":0}
            }),
        )
        .await
        .unwrap_err();
    assert_eq!(too_long.code, Code::InvalidInput);
    let next_board = board(&me).await;
    let next = publish(&me, &next_board, Some("day")).await;
    let other_share = json!({"token":next["token"],"page":"overview","proof":share["proof"]});
    assert_eq!(a.call("dashboards.reader_state", other_share).await.unwrap_err().code, Code::NotFound);
    k.clock().advance(DAY);
    assert_eq!(a.call("dashboards.reader_state", share).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn the_same_verified_account_syncs_across_owner_devices_and_a_new_login_cannot_reuse_its_draft() {
    let k = testkit::kernel(modules()).await;
    let me = owner(&k);
    let paired = k.ctx(Actor::Owner, None).with_device(Some("other_owner"), true).with_remote_origin(true);
    k.db().write(|tx| {
        tx.execute(
            "INSERT INTO devices(id,name,role,token_hash,created_at) VALUES('other_owner','Reader','owner','fake',?)",
            [tx.now],
        )?;
        for (id, email) in [("account_a", "alex@reader.test"), ("account_b", "bob@reader.test")] {
            tx.execute("INSERT INTO email_accounts(id,email,created_at) VALUES(?,?,?)", params![id, email, tx.now])?;
        }
        for device in ["host", "other_owner"] {
            tx.execute(
                "INSERT INTO account_sessions(device,account_id,started_at,expires_at) VALUES(?,'account_a',?,?)",
                params![device, tx.now, tx.now + DAY],
            )?;
        }
        Ok(())
    }).unwrap();

    let d = board(&me).await;
    let link = publish(&me, &d, None).await;
    let share = json!({"token":link["token"], "page":"overview"});
    let empty = get(&me, &share).await;
    let saved =
        save(&me, &share, &empty, json!({"field":"note","note":"Account A's note","revision":0})).await;
    assert_eq!(get(&paired, &share).await, saved);
    k.db()
        .write(|tx| {
            tx.execute("UPDATE account_sessions SET account_id='account_b' WHERE device='other_owner'", [])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        paired.call("dashboards.reader_save", json!({
            "share":share,"binding":empty["binding"],"change":{"field":"note","note":"Account A's draft","revision":1}
        })).await.unwrap_err().code,
        Code::AuthRequired
    );
    assert_eq!(get(&paired, &share).await["state"]["note"], "");
    assert_eq!(get(&me, &share).await, saved);

    let erase = k.ext::<chausar_server::devices::page_reader::EraseAccountReader>().unwrap();
    k.db().write(|tx| (erase.0)(tx, "account_a")).unwrap();
    assert_eq!(get(&me, &share).await["state"]["note"], "");
}
