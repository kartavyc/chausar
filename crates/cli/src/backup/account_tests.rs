use super::{DB, create, open_ro, recover, restore, restore_until, verify};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Clock, HOUR, Home, Kernel, MINUTE, Role, mark, testkit};
use chausar_server::ServerModule;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

fn open(home: &Home) -> Kernel {
    testkit::open(
        home.clone(),
        Clock::manual(testkit::START),
        vec![Box::new(ServerModule::default()), Box::new(crate::restore::Restores)],
    )
}

fn add_credentials(k: &Kernel) {
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO email_accounts VALUES ('fixture', 'owner@example.test', ?)", [tx.now])?;
            tx.execute(
                "INSERT INTO account_passkeys
                 VALUES ('fixture-key', 'fixture', ?, 'Test key', X'01', '{}', ?)",
                params![mark::lineage(tx)?.unwrap(), tx.now],
            )?;
            tx.execute(
                "INSERT INTO account_sessions
                     (device, account_id, started_at, expires_at, generation, passkey_email_proof_until)
                 VALUES ('host', 'fixture', ?1, ?2, 'host-login', ?3),
                        ('phone', 'fixture', ?1, ?2, 'phone-login', NULL)",
                params![tx.now, tx.now + HOUR, tx.now + 5 * MINUTE],
            )?;
            tx.execute(
                "INSERT INTO account_requests
                     (id, device, destination, purpose, verifier, state, created_at, updated_at)
                 VALUES ('fixture-code', 'host', X'01', 'login', X'00', 'open', ?1, ?1)",
                [tx.now],
            )?;
            Ok(())
        })
        .unwrap();
}

fn rows(home: &Path, table: &str) -> i64 {
    open_ro(&home.join(DB))
        .unwrap()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

async fn add_team(k: &Kernel) -> serde_json::Value {
    testkit::owner(k)
        .call(
            "devices.team_create",
            json!({
                "id":"restore-team", "shared":{"name":"Shared Studio"}, "first_name":"First",
                "first":{"name":"First room"}, "second_name":"Second", "second":{"name":"Second room"}
            }),
        )
        .await
        .unwrap()
}

fn add_naming(k: &Kernel, team: &serde_json::Value) {
    let shared = team["shared_id"].as_str().unwrap();
    k.db()
        .write(|tx| {
            for (id, room, email) in [
                ("first", "first_id", "first@example.test"),
                ("second", "second_id", "second@example.test"),
            ] {
                tx.execute("INSERT INTO email_accounts VALUES (?,?,?)", params![id, email, tx.now])?;
                tx.execute(
                    "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces,team_room)
                     VALUES(?1,?1,'member',?1,?2,json_array(?3,?4),?4)",
                    params![id, tx.now, shared, team[room].as_str().unwrap()],
                )?;
            }
            let lineage = mark::lineage(tx)?.unwrap();
            tx.execute(
                "INSERT INTO team_name_grants(id,workspace_id,account_id,device_id,device_revision,lineage,accepted_at)
                 VALUES('fixture-grant',?,'first','first',0,?,?)",
                params![shared, lineage, tx.now],
            )?;
            tx.execute(
                "INSERT INTO team_name_offers(id,shared_id,workspace_name,owner_account_id,owner_generation,account_id,
                                             device_id,device_revision,lineage,created_at,expires_at,updated_at,state)
                 VALUES('fixture-offer',?1,'Shared Studio','fixture','host-login','second','second',0,?2,?3,?4,?3,'pending')",
                params![shared, lineage, tx.now, tx.now + HOUR],
            )?;
            Ok(())
        })
        .unwrap();
}

async fn assert_host_controls_name(k: &Kernel, shared: &str) {
    let owner = k.ctx(Actor::Owner, Some(shared));
    let member = |id: &str| {
        k.ctx(Actor::Person { device_id: id.into(), role: Role::Member }, Some(shared))
            .with_device(Some(id), true)
            .with_remote_origin(true)
    };
    let status = owner.call("team_names.status", json!({})).await.unwrap();
    assert_eq!(status["can_manage"], true);
    assert!(status["offer"].is_null() && status["grant"].is_null());
    assert!(member("second").call("team_names.decline", json!({"id":"fixture-offer"})).await.is_err());
    assert!(
        member("first")
            .call(
                "team_names.rename",
                json!({
                    "grant_id":"fixture-grant", "name":"Revived", "expected_name":"Shared Studio"
                })
            )
            .await
            .is_err()
    );
    assert_eq!(
        owner.call("workspaces.update", json!({"id":shared, "name":"Restored Studio"})).await.unwrap()["name"],
        "Restored Studio"
    );
}

async fn stop(k: Kernel) {
    k.shutdown().await;
    assert!(k.db().close(Duration::from_secs(5)));
}

#[tokio::test]
async fn an_equal_sequence_restore_clears_credentials_that_survive_an_ordinary_restart() {
    let home = testkit::temp_home();
    let k = open(&home);
    add_credentials(&k);
    let team = add_team(&k).await;
    let shared = team["shared_id"].as_str().unwrap();
    add_naming(&k, &team);
    let backup = create(home.root(), Some(&k)).unwrap();
    let seq = k.db().last_seq().unwrap();
    let lineage = k.db().read(mark::lineage).unwrap();
    stop(k).await;

    crate::restore::on_start(home.root()).unwrap();
    let k = open(&home);
    k.start().await.unwrap();
    let status = testkit::owner(&k).call("account.passkey_status", json!({})).await.unwrap();
    assert_eq!(status["keys"][0]["id"], "fixture-key");
    assert_eq!(status["session"], "host-login");
    assert_eq!(status["email_proof"], true);
    assert_eq!(rows(home.root(), "account_sessions"), 2);
    assert_eq!(rows(home.root(), "account_requests"), 1);
    let naming = k.ctx(Actor::Owner, Some(shared)).call("team_names.status", json!({})).await.unwrap();
    assert_eq!(naming["grant"]["id"], "fixture-grant");
    assert_eq!(naming["offer"]["id"], "fixture-offer");
    assert_eq!(mark::written(&k), Some(seq));
    assert_eq!(k.db().last_seq().unwrap(), seq);
    stop(k).await;

    let kept = restore(home.root(), &backup.dir).unwrap();
    for (table, before) in [
        ("account_sessions", 2),
        ("account_requests", 1),
        ("account_passkeys", 1),
        ("team_name_offers", 1),
        ("team_name_grants", 1),
    ] {
        assert_eq!(rows(home.root(), table), 0, "{table}");
        assert_eq!(rows(&kept, table), before, "{table} in replaced database");
        assert_eq!(rows(&backup.dir, table), before, "{table} in source backup");
    }
    assert_eq!(rows(home.root(), "email_accounts"), 3);
    assert_eq!(rows(home.root(), "device_teams"), 1);
    assert_eq!(rows(home.root(), "devices"), 2);
    verify(&backup.dir).unwrap();

    let k = open(&home);
    k.start().await.unwrap();
    assert_eq!(mark::written(&k), Some(seq));
    assert_eq!(k.db().read(mark::lineage).unwrap(), lineage);
    assert!(k.db().read(mark::last_put_back).unwrap().is_none());
    let status = testkit::owner(&k).call("account.passkey_status", json!({})).await.unwrap();
    assert!(status["session"].is_null());
    assert_eq!(status["email_proof"], false);
    assert_eq!(status["can_sign_in"], false);
    assert_host_controls_name(&k, shared).await;
    stop(k).await;
    std::fs::remove_dir_all(home.root()).unwrap();
}

#[tokio::test]
async fn recovering_an_interrupted_restore_cannot_bring_back_a_revoked_passkey_or_naming_authority() {
    let home = testkit::temp_home();
    let k = open(&home);
    add_credentials(&k);
    let team = add_team(&k).await;
    add_naming(&k, &team);
    let backup = create(home.root(), Some(&k)).unwrap();
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM account_passkeys WHERE id='fixture-key'", [])?;
            tx.execute("DELETE FROM team_name_offers", [])?;
            tx.execute("DELETE FROM team_name_grants", [])?;
            Ok(())
        })
        .unwrap();
    stop(k).await;
    assert_eq!(rows(home.root(), "account_passkeys"), 0);
    assert_eq!(rows(&backup.dir, "account_passkeys"), 1);

    restore_until(home.root(), &backup.dir, 6).unwrap();
    assert_eq!(rows(home.root(), "account_passkeys"), 0);
    // Emulate a restore interrupted after an earlier binary installed the uncleaned database.
    std::fs::copy(backup.dir.join(DB), home.root().join(DB)).unwrap();
    assert_eq!(rows(home.root(), "account_passkeys"), 1);
    assert_eq!(rows(home.root(), "team_name_offers"), 1);
    assert_eq!(rows(home.root(), "team_name_grants"), 1);
    assert_eq!(recover(home.root()).unwrap(), Some(true));
    assert_eq!(rows(home.root(), "account_passkeys"), 0);
    assert_eq!(rows(home.root(), "account_sessions"), 0);
    assert_eq!(rows(home.root(), "account_requests"), 0);
    assert_eq!(rows(home.root(), "team_name_offers"), 0);
    assert_eq!(rows(home.root(), "team_name_grants"), 0);
    std::fs::remove_dir_all(home.root()).unwrap();
}

#[tokio::test]
async fn desktop_go_back_does_not_reinstate_naming_at_the_latest_mark() {
    let home = testkit::temp_home();
    let k = open(&home);
    add_credentials(&k);
    let team = add_team(&k).await;
    let shared = team["shared_id"].as_str().unwrap();
    let older = create(home.root(), Some(&k)).unwrap();
    add_naming(&k, &team);
    let seq = k.db().last_seq().unwrap();
    let lineage = k.db().read(mark::lineage).unwrap();

    let request = testkit::owner(&k)
        .call("backups.restore", json!({"id":older.dir.file_name().unwrap().to_str().unwrap()}))
        .await
        .unwrap();
    k.stopping().cancelled().await;
    stop(k).await;
    crate::restore::on_start(home.root()).unwrap();

    let k = open(&home);
    k.start().await.unwrap();
    let owner = testkit::owner(&k);
    let last = owner.call("backups.restored", json!({})).await.unwrap();
    assert_eq!(last["last"]["ok"], true);
    let before = &last["last"]["before"];
    assert_eq!(*before, request["before"]);
    let go_back = home.root().join("backups").join(before.as_str().unwrap());
    assert_eq!(rows(&go_back, "team_name_offers"), 1);
    assert_eq!(rows(&go_back, "team_name_grants"), 1);
    owner.call("backups.restore", json!({"id":before})).await.unwrap();
    drop(owner);
    k.stopping().cancelled().await;
    stop(k).await;
    crate::restore::on_start(home.root()).unwrap();

    let k = open(&home);
    k.start().await.unwrap();
    assert_eq!(testkit::owner(&k).call("backups.restored", json!({})).await.unwrap()["last"]["ok"], true);
    assert_eq!(mark::written(&k), Some(seq));
    assert_eq!(k.db().read(mark::lineage).unwrap(), lineage);
    assert!(k.db().read(mark::last_put_back).unwrap().is_none());
    assert_eq!(rows(home.root(), "team_name_offers"), 0);
    assert_eq!(rows(home.root(), "team_name_grants"), 0);
    assert_eq!(rows(home.root(), "devices"), 2);
    assert_host_controls_name(&k, shared).await;
    stop(k).await;
    std::fs::remove_dir_all(home.root()).unwrap();
}

#[test]
fn a_backup_from_before_passkeys_and_naming_also_loses_sessions_and_codes() {
    let home = testkit::temp_home();
    std::fs::create_dir_all(home.root()).unwrap();
    let db = Connection::open(home.root().join(DB)).unwrap();
    db.execute_batch(include_str!("../../../server/src/account/account.sql")).unwrap();
    db.execute_batch(
        "CREATE TABLE schema_migrations(module TEXT, version INTEGER);
         INSERT INTO schema_migrations VALUES ('account', 1);
         INSERT INTO email_accounts VALUES ('fixture', 'owner@example.test', 1);
         INSERT INTO account_sessions VALUES ('host', 'fixture', 1, 2);
         INSERT INTO account_requests (id, device, mailbox, proof, verifier, new_address, state, created_at, updated_at)
              VALUES ('fixture-code', 'host', X'01', X'02', X'03', 0, 'open', 1, 1);",
    )
    .unwrap();
    drop(db);

    let backup = create(home.root(), None).unwrap();
    restore(home.root(), &backup.dir).unwrap();
    assert_eq!(rows(home.root(), "account_sessions"), 0);
    assert_eq!(rows(home.root(), "account_requests"), 0);
    assert_eq!(rows(home.root(), "email_accounts"), 1);
    std::fs::remove_dir_all(home.root()).unwrap();
}
