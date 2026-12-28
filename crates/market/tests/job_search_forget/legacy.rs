use super::{EMAIL, call};
use chausar_kernel::forget::GONE;
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Reach, Role, testkit};
use serde_json::{Value, json};

const FINISH: &str = "playbooks.finish_departing_client_erasure";
const LIST: &str = "playbooks.list_departing_client_erasures";
const DECOY: &str = "obj_same_time_different_desk";

pub(super) async fn check(
    c: &Ctx,
    desk: &str,
    candidate: &str,
    approval: &Value,
    invoice: &Value,
    paper: &Value,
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

    let (seq, at) = c.write(|tx| {
        // Replay the Desk row and single history entry produced by the old Business hook.
        // The completed approval, erasure event, tombstone, bill and invoice all came from the
        // real workflow above. A same-time decoy also has a bill but no approval for its ID.
        let (at, actor): (i64, String) = tx.query_row(
            "SELECT at, actor FROM events WHERE workspace_id=? AND entity_id=?
               AND topic='privacy' AND kind='forgotten' ORDER BY seq LIMIT 1",
            params![ws, candidate],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        // Enough lookalikes to force discovery to continue after an empty first page.
        let ids = (0..19).map(|n| format!("obj_legacy_lookalike_{n}")).collect::<Vec<_>>();
        for id in [desk, DECOY].into_iter().chain(ids.iter().map(String::as_str)) {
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
        Ok((seq, at))
    }).unwrap();

    let desk_query = json!({"type":"js_client","include_archived":true,"search":"Nisha Rao"});
    assert_eq!(call(c, "objects.query", desk_query.clone()).await["total"], 0);
    assert_eq!(call(c, "objects.export", desk_query).await["rows"], 0);
    for (tool, input) in [
        ("objects.get", json!({"id":desk,"links":true,"lineage":true})),
        ("objects.history", json!({"id":desk})),
        ("objects.whose", json!({"id":desk})),
        ("objects.archive", json!({"id":desk})),
        ("objects.update", json!({"id":desk,"fields":{"name":"Accidental rewrite"}})),
        ("objects.link", json!({"from":desk,"to":local_customer["id"],"rel":"reference"})),
        ("objects.link", json!({"from":local_customer["id"],"to":desk,"rel":"reference"})),
    ] {
        let err = c.call(tool, input).await.expect_err(tool);
        assert_eq!(err.code, Code::NotFound, "{tool}: {err:?}");
        assert!(!format!("{err:?}").contains("Nisha Rao"), "{tool}: {err:?}");
    }
    // Business runs this backfill at startup. It cannot append ownership history to the Desk's
    // one original erasure entry or the dedicated recovery would lose its proof.
    c.write(chausar_business::whose::note_existing).unwrap();

    let first = call(c, LIST, json!({})).await;
    assert_eq!(first["records"], json!([]));
    assert!(first["next"].is_number(), "{first}");
    let page = call(c, LIST, json!({"before": first["next"]})).await;
    assert_eq!(page, json!({"records": [{"record": desk, "archived_at": at}], "next": null}));
    assert_eq!(call(&other, LIST, json!({})).await, json!({"records": [], "next": null}));
    assert_eq!(c.call(LIST, json!({"limit": 10000})).await.unwrap_err().code, Code::InvalidInput);

    let input = json!({"record": desk});
    for autonomy in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let actor = Actor::Workflow {
            workflow_id: "wf_cleanup".into(),
            run_id: "run_cleanup".into(),
            step: None,
            reach: Some(Reach { autonomy, agents: vec![], tools: None, author: None }),
        };
        let workflow = c.k.ctx(actor, Some(ws));
        assert_eq!(workflow.call(FINISH, input.clone()).await.unwrap_err().code, Code::Denied);
        assert_eq!(workflow.call(LIST, json!({})).await.unwrap_err().code, Code::Denied);
    }
    for role in [Role::Member, Role::Viewer] {
        let person = c.k.ctx(Actor::Person { device_id: "dev_cleanup".into(), role }, Some(ws));
        assert_eq!(person.call(FINISH, input.clone()).await.unwrap_err().code, Code::Denied);
        assert_eq!(person.call(LIST, json!({})).await.unwrap_err().code, Code::Denied);
    }
    let agent =
        c.k.ctx(Actor::Agent { agent_id: "agt_cleanup".into(), run_id: "run_cleanup".into() }, Some(ws));
    assert_eq!(agent.call(FINISH, input.clone()).await.unwrap_err().code, Code::Denied);
    assert_eq!(agent.call(LIST, json!({})).await.unwrap_err().code, Code::Denied);
    assert_eq!(call(&other, FINISH, input.clone()).await, json!({"removed": false}));

    let stale = c.call(FINISH, json!({"record": desk, "archived_at": at - 1})).await.unwrap_err();
    assert_eq!(stale.code, Code::Conflict);
    assert!(stale.data.is_none());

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
    assert_eq!(call(c, LIST, json!({"before": first["next"]})).await["records"], json!([]));
    c.write(|tx| {
        tx.execute(
            "UPDATE objects SET fields=? WHERE workspace_id=? AND id=?",
            params![fields, ws, invoice_id],
        )?;
        Ok(())
    })
    .unwrap();

    // Another reader pins a pre-cleanup WAL snapshot. The Desk removal commits even though
    // physical cleanup must be retried. The retry uses the same review after the row is gone.
    let reader = Connection::open(c.k.db().path()).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    reader.query_row("SELECT seq FROM objects WHERE id=?", [desk], |row| row.get::<_, i64>(0)).unwrap();
    let reviewed = json!({"record": desk, "archived_at": at});
    let checkpoint = c.call(FINISH, reviewed.clone()).await.unwrap_err();
    assert_eq!(checkpoint.code, Code::Conflict);
    assert_eq!(checkpoint.data, Some(json!({"stage": "checkpoint"})));
    reader.execute_batch("ROLLBACK").unwrap();
    drop(reader);
    assert_eq!(c.call("objects.get", json!({"id": desk})).await.unwrap_err().code, Code::NotFound);
    assert_eq!(call(c, FINISH, reviewed).await, json!({"removed": false}));
    assert_eq!(call(c, LIST, json!({})).await, json!({"records": [], "next": null}));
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
    assert_eq!(c.call("objects.get", json!({"id":DECOY})).await.unwrap_err().code, Code::NotFound);
    let decoy: String = c
        .read(|db| {
            Ok(db.query_row(
                "SELECT title FROM objects WHERE workspace_id=? AND id=?",
                [ws, DECOY],
                |row| row.get(0),
            )?)
        })
        .unwrap();
    assert_eq!(decoy, "Nisha Rao");
    assert_eq!(call(c, "objects.get", json!({"id": invoice_id})).await, *invoice);
    assert_eq!(call(c, "money.render", json!({"id":invoice_id})).await, *paper);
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
