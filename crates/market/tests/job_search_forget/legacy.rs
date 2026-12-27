use super::{EMAIL, call};
use chausar_kernel::forget::GONE;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Reach, Role, testkit};
use serde_json::{Value, json};

const FINISH: &str = "playbooks.finish_departing_client_erasure";
const DECOY: &str = "obj_same_time_different_desk";

pub(super) async fn check(
    c: &Ctx,
    desk: &str,
    candidate: &str,
    approval: &Value,
    invoice: &Value,
    buyer: &Value,
) {
    let ws = c.workspace().unwrap();
    testkit::eventually("the candidate's second erasure pass has ended", || {
        c.read(|db| {
            Ok(db.query_row(
                "SELECT NOT EXISTS (SELECT 1 FROM jobs WHERE workspace_id=? AND kind='kernel.forget_again'
                                    AND state IN ('queued','running','waiting'))",
                [ws],
                |r| r.get::<_, bool>(0),
            )?)
        })
        .unwrap()
    })
    .await;
    let completed = call(c, "approvals.get", json!({"id": approval})).await;
    assert_eq!(completed["input"]["record"], GONE);
    assert_eq!(completed["input"]["candidate"], GONE);

    let other_workspace =
        call(c, "workspaces.create", json!({"name": "Second shop", "kind": "business"})).await;
    let other = c.k.ctx(Actor::Owner, other_workspace["id"].as_str());
    let other_customer = archived_customer(&other).await;
    let local_customer = archived_customer(c).await;

    let seq = c.write(|tx| {
        // Replay the Desk row and single history entry produced by the old Business hook.
        // The completed approval, erasure event, tombstone, bill and invoice all came from the
        // real workflow above. A same-time decoy also has a bill but no approval for its ID.
        let (at, actor): (i64, String) = tx.query_row(
            "SELECT at, actor FROM events WHERE workspace_id=? AND entity_id=?
               AND topic='privacy' AND kind='forgotten' ORDER BY seq LIMIT 1",
            params![ws, candidate],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        for id in [desk, DECOY] {
            tx.execute(
                "INSERT INTO objects(id,workspace_id,type,title,fields,state,version,lineage,archived_at,created_at,updated_at)
                 VALUES(?1,?2,'js_client','Nisha Rao','{\"name\":\"Nisha Rao\"}','leaving',5,'{}',?3,?3-1,?3)",
                params![id, ws, at],
            )?;
            tx.execute(
                "INSERT INTO object_changes(object_id,workspace_id,version,kind,changes,source,actor,at)
                 VALUES(?1,?2,5,'forgotten','{}','privacy.forget',?3,?4)",
                params![id, ws, actor, at],
            )?;
        }
        assert_eq!(
            tx.execute(
                "INSERT INTO market_bills(key,workspace_id,installation,invoice,created_at,record)
                 SELECT ?3, workspace_id, installation, invoice, created_at, ?3 FROM market_bills
                 WHERE workspace_id=?1 AND record=?2 AND invoice=?4",
                params![ws, desk, DECOY, invoice["id"].as_str().unwrap()],
            )?,
            1,
            "the installed billing rule connects the original Desk ID to its issued invoice"
        );
        let seq: i64 = tx.query_row("SELECT seq FROM objects WHERE id=?", [desk], |row| row.get(0))?;
        // Include a stale search entry to verify that the repair clears it too.
        tx.execute("INSERT INTO objects_fts(rowid,title,body) VALUES(?,'Nisha Rao','')", [seq])?;
        Ok(seq)
    }).unwrap();

    let input = json!({"record": desk});
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "wf_cleanup".into(),
            run_id: "run_cleanup".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        assert_eq!(
            c.k.ctx(actor, Some(ws)).call(FINISH, input.clone()).await.unwrap_err().code,
            Code::Denied
        );
    }
    let member = c.k.ctx(Actor::Person { device_id: "dev_cleanup".into(), role: Role::Member }, Some(ws));
    assert_eq!(member.call(FINISH, input.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(call(&other, FINISH, input.clone()).await, json!({"removed": false}));

    for id in [DECOY, local_customer["id"].as_str().unwrap()] {
        let err = c.call(FINISH, json!({"record": id})).await.unwrap_err();
        assert_eq!(err.code, Code::Conflict);
        assert!(err.recovery.is_some(), "{err:?}");
    }

    // A surviving money reference to the Desk ID prevents removal even with an exact approval.
    let invoice_id = invoice["id"].as_str().unwrap();
    let fields: String = c
        .write(|tx| {
            let fields = tx.query_row(
                "SELECT fields FROM objects WHERE workspace_id=? AND id=?",
                params![ws, invoice_id],
                |row| row.get(0),
            )?;
            tx.execute(
                "UPDATE objects SET fields=json_set(fields,'$.customer',?) WHERE workspace_id=? AND id=?",
                params![desk, ws, invoice_id],
            )?;
            Ok(fields)
        })
        .unwrap();
    assert_eq!(c.call(FINISH, input.clone()).await.unwrap_err().code, Code::Conflict);
    c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=? WHERE workspace_id=? AND id=?",
            params![fields, ws, invoice_id],
        )?;
        Ok(())
    })
    .unwrap();

    assert_eq!(call(c, FINISH, input.clone()).await, json!({"removed": true}));
    assert_eq!(call(c, FINISH, input).await, json!({"removed": false}));
    assert_eq!(c.call("objects.get", json!({"id": desk})).await.unwrap_err().code, Code::NotFound);
    let remnants: (i64, i64) = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT (SELECT count(*) FROM object_changes WHERE workspace_id=?1 AND object_id=?2),
                    (SELECT count(*) FROM objects_fts WHERE rowid=?3)",
                params![ws, desk, seq],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?)
        })
        .unwrap();
    assert_eq!(remnants, (0, 0));
    assert_eq!(call(c, "objects.get", json!({"id": DECOY})).await["title"], "Nisha Rao");
    assert_eq!(call(c, "objects.get", json!({"id": invoice_id})).await, *invoice);
    assert_eq!(call(c, "objects.get", json!({"id": buyer["id"]})).await, *buyer);
    assert_eq!(call(c, "objects.get", json!({"id": local_customer["id"]})).await, local_customer);
    assert_eq!(call(&other, "objects.get", json!({"id": other_customer["id"]})).await, other_customer);
    assert_eq!(
        call(c, "suppression.check", json!({"addresses": [EMAIL], "channel": "email"})).await[0]["suppressed"],
        true,
    );
}

async fn archived_customer(c: &Ctx) -> Value {
    let customer = call(
        c, "objects.create",
        json!({"type": "customer", "fields": {"name": "Nisha Rao", "email": "another-nisha@fiction.example"}}),
    ).await;
    call(c, "objects.archive", json!({"id": customer["id"]})).await;
    call(c, "objects.get", json!({"id": customer["id"]})).await
}
