use super::{DB, create, open_ro, recover, restore, restore_until, verify};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Clock, HOUR, Home, Kernel, MINUTE, mark, testkit};
use chausar_server::ServerModule;
use serde_json::json;
use std::path::Path;
use std::time::Duration;

fn open(home: &Home) -> Kernel {
    testkit::open(home.clone(), Clock::manual(testkit::START), vec![Box::new(ServerModule::default())])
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

async fn stop(k: Kernel) {
    k.shutdown().await;
    assert!(k.db().close(Duration::from_secs(5)));
}

#[tokio::test]
async fn an_equal_sequence_restore_clears_credentials_that_survive_an_ordinary_restart() {
    let home = testkit::temp_home();
    let k = open(&home);
    add_credentials(&k);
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
    assert_eq!(mark::written(&k), Some(seq));
    assert_eq!(k.db().last_seq().unwrap(), seq);
    stop(k).await;

    let kept = restore(home.root(), &backup.dir).unwrap();
    for (table, before) in [("account_sessions", 2), ("account_requests", 1), ("account_passkeys", 1)] {
        assert_eq!(rows(home.root(), table), 0, "{table}");
        assert_eq!(rows(&kept, table), before, "{table} in replaced database");
        assert_eq!(rows(&backup.dir, table), before, "{table} in source backup");
    }
    assert_eq!(rows(home.root(), "email_accounts"), 1);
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
    stop(k).await;
    std::fs::remove_dir_all(home.root()).unwrap();
}

#[tokio::test]
async fn recovering_an_interrupted_restore_cannot_bring_back_a_revoked_passkey() {
    let home = testkit::temp_home();
    let k = open(&home);
    add_credentials(&k);
    let backup = create(home.root(), Some(&k)).unwrap();
    k.db()
        .write(|tx| {
            tx.execute("DELETE FROM account_passkeys WHERE id='fixture-key'", [])?;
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
    assert_eq!(recover(home.root()).unwrap(), Some(true));
    assert_eq!(rows(home.root(), "account_passkeys"), 0);
    assert_eq!(rows(home.root(), "account_sessions"), 0);
    assert_eq!(rows(home.root(), "account_requests"), 0);
    std::fs::remove_dir_all(home.root()).unwrap();
}

#[test]
fn a_backup_from_before_passkeys_also_loses_sessions_and_codes() {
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
