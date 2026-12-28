use super::{ENDED, Sessions};
use crate::devices::DeviceGate;
use crate::{Gate, ServerModule};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Code, Ctx, Kernel, Role, testkit};
use serde_json::{Value, json};

const REVIEW: &str = "devices.review_owner_access";
const END: &str = "devices.end_owner_access";

async fn start() -> Kernel {
    let k = testkit::kernel(vec![Box::new(ServerModule::default())]).await;
    for (id, role) in [("desk", "owner"), ("phone", "owner"), ("mate", "member")] {
        device(&k, id, role);
    }
    k
}

fn device(k: &Kernel, id: &str, role: &str) {
    let token = super::hash(&format!("cd_{id}"));
    sql(
        k,
        "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?3,1,'*')",
        &[id, role, &token],
    );
}

fn sql(k: &Kernel, text: &str, values: &[&str]) {
    k.db()
        .write(|tx| {
            tx.execute(text, chausar_kernel::rusqlite::params_from_iter(values))?;
            Ok(())
        })
        .unwrap();
}

async fn invite(c: &Ctx, role: &str) -> String {
    let made = c.call("devices.pair_start", json!({"role":role,"every":true})).await.unwrap();
    made["id"].as_str().unwrap().to_owned()
}

async fn review(c: &Ctx) -> Value {
    c.call(REVIEW, json!({})).await.unwrap()
}

fn input(review: &Value, devices: &[&str]) -> Value {
    json!({"revision":review["revision"],"device_ids":devices})
}

fn admitted(k: &Kernel, token: &str) -> bool {
    DeviceGate { owner: "synthetic-host-token".into() }.admit(k, token).is_some()
}

fn open_invite(k: &Kernel, id: &str) -> bool {
    k.db()
        .read(|db| {
            Ok(db.query_row("SELECT expires_at>? FROM pairings WHERE id=?", params![k.now(), id], |r| {
                r.get(0)
            })?)
        })
        .unwrap()
}

fn receipts(k: &Kernel) -> i64 {
    k.db()
        .read(|db| Ok(db.query_row("SELECT COUNT(*) FROM events WHERE kind=?", [ENDED], |r| r.get(0))?))
        .unwrap()
}

#[tokio::test]
async fn ends_only_the_chosen_owner_devices_and_every_owner_code() {
    let k = start().await;
    let c = testkit::owner(&k);
    let owner_code = invite(&c, "owner").await;
    let member_code = invite(&c, "member").await;
    sql(&k, "INSERT INTO email_accounts(id,email,created_at) VALUES('acct','owner@example.test',1)", &[]);
    for id in ["host", "desk", "phone"] {
        sql(
            &k,
            "INSERT INTO account_sessions(device,account_id,started_at,expires_at,generation)
             VALUES(?1,'acct',1,9999999999999,?1)",
            &[id],
        );
    }
    let sessions = k.ext::<Sessions>().unwrap();
    let (_, desk) = sessions.open("desk");
    let (_, phone) = sessions.open("phone");

    let seen = review(&c).await;
    assert_eq!(
        seen["devices"].as_array().unwrap().iter().map(|d| &d["id"]).collect::<Vec<_>>(),
        ["desk", "phone"]
    );
    assert_eq!(seen["invites"].as_array().unwrap().len(), 1);
    assert_eq!(seen["invites"][0]["id"], owner_code.as_str());

    let request = input(&seen, &["desk"]);
    let (first, repeated) = tokio::join!(c.call(END, request.clone()), c.call(END, request.clone()));
    assert_eq!(first.unwrap(), json!({"ok":true}));
    assert_eq!(repeated.unwrap(), json!({"ok":true}));
    assert_eq!(receipts(&k), 1);
    assert!(desk.is_cancelled() && !phone.is_cancelled());
    assert!(!admitted(&k, "cd_desk"));
    assert!(admitted(&k, "cd_phone") && admitted(&k, "cd_mate"));
    assert!(!open_invite(&k, &owner_code) && open_invite(&k, &member_code));
    let signed_in: Vec<String> = k
        .db()
        .read(|db| {
            let mut q = db.prepare("SELECT device FROM account_sessions ORDER BY device")?;
            Ok(q.query_map([], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
        })
        .unwrap();
    assert_eq!(signed_in, ["host", "phone"]);

    // The same reply, asked for again later, cannot cancel a code made since then.
    let later = invite(&c, "owner").await;
    c.call(END, request).await.unwrap();
    assert!(open_invite(&k, &later));

    // Even with every paired owner gone, the host computer still has owner access.
    let seen = review(&c).await;
    c.call(END, input(&seen, &["phone"])).await.unwrap();
    assert!(!admitted(&k, "cd_phone") && admitted(&k, "synthetic-host-token"));
    assert_eq!(review(&c).await["devices"], json!([]));
    k.shutdown().await;
}

#[tokio::test]
async fn refuses_changed_unreviewed_and_empty_choices() {
    let k = start().await;
    let c = testkit::owner(&k);
    let before = review(&c).await;
    assert_eq!(c.call(END, input(&before, &[])).await.unwrap_err().code, Code::InvalidInput);
    for other in ["mate", "host", "unknown"] {
        assert_eq!(c.call(END, input(&before, &["desk", other])).await.unwrap_err().code, Code::Conflict);
    }
    // Only being seen again keeps the review.
    sql(&k, "UPDATE devices SET last_seen_at=5 WHERE id='desk'", &[]);
    assert_eq!(review(&c).await["revision"], before["revision"]);

    // A member who became an owner, a role changed and changed back, and a new owner code.
    c.call("devices.set_role", json!({"id":"mate","role":"owner"})).await.unwrap();
    assert_eq!(c.call(END, input(&before, &["desk"])).await.unwrap_err().code, Code::Conflict);
    let before = review(&c).await;
    c.call("devices.set_role", json!({"id":"mate","role":"member","every":true})).await.unwrap();
    c.call("devices.set_role", json!({"id":"mate","role":"owner"})).await.unwrap();
    assert_eq!(c.call(END, input(&before, &["mate"])).await.unwrap_err().code, Code::Conflict);
    let before = review(&c).await;
    invite(&c, "owner").await;
    assert_eq!(c.call(END, input(&before, &["desk"])).await.unwrap_err().code, Code::Conflict);
    assert!(admitted(&k, "cd_desk") && admitted(&k, "cd_mate"));
    assert_eq!(receipts(&k), 0);

    // A failure halfway leaves every device and code as it was.
    let seen = review(&c).await;
    k.db()
        .write(|tx| {
            tx.execute_batch(
                "CREATE TRIGGER reject_cancel BEFORE UPDATE OF expires_at ON pairings
                 BEGIN SELECT RAISE(ABORT,'synthetic failure'); END;",
            )?;
            Ok(())
        })
        .unwrap();
    assert!(c.call(END, input(&seen, &["desk"])).await.is_err());
    assert!(admitted(&k, "cd_desk"));
    assert_eq!(receipts(&k), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn only_the_host_computer_can_review_or_end_owner_access() {
    let k = start().await;
    let c = testkit::owner(&k);
    let request = input(&review(&c).await, &["desk"]);
    let ws = testkit::first_workspace(&k);
    let paired = testkit::owner(&k).with_device(Some("phone"), true);
    let relayed = testkit::owner(&k).with_remote_origin(true);
    let member = k.ctx(Actor::Person { device_id: "mate".into(), role: Role::Member }, Some(&ws));
    let system = k.ctx(Actor::system("fictional"), Some(&ws));
    for other in [paired, relayed, member, system] {
        assert_eq!(other.call(REVIEW, json!({})).await.unwrap_err().code, Code::Denied);
        assert_eq!(other.call(END, request.clone()).await.unwrap_err().code, Code::Denied);
    }
    assert!(admitted(&k, "cd_desk"));
    k.shutdown().await;
}
