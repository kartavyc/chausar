use super::{RECONCILE, fingerprint};
use crate::engine::billing::withhold_invoice_letter;
use chausar_kernel::address::Address;
use chausar_kernel::{Drafted, Releasing, Withheld};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const RECIPIENT: &str = "client@desk.example";

fn prepare(db: &Connection, sequence: &str, step: &str) {
    db.execute(
        "INSERT INTO outreach_sequences VALUES (?1,'ws','needs_approval','js_client','client',?2,'workflow:bill')",
        params![sequence, RECIPIENT],
    ).unwrap();
    db.execute(
        "INSERT INTO outreach_steps VALUES (?1,'ws',?2,'draft','[{\"id\":\"pdf\",\"sha256\":\"file-digest\"}]')",
        params![step, sequence],
    ).unwrap();
}

fn fixture() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch(
        "CREATE TABLE objects(id,workspace_id,type,title,fields,state,version,origin,lineage,archived_at,merged_into,created_at,updated_at);
         CREATE TABLE object_changes(workspace_id,object_id,version,at,kind,source,changes);
         CREATE TABLE market_installations(id,workspace_id,kind,ref_id,items);
         CREATE TABLE market_bills(key,workspace_id,installation,record,rule,invoice,invoice_terms,created_at);
         CREATE TABLE outreach_sequences(id,workspace_id,state,about_type,about_id,address,created_by);
         CREATE TABLE outreach_steps(id,workspace_id,sequence_id,state,files);
         INSERT INTO market_installations VALUES ('desk','ws','playbook','job-search-service',
             '[{\"key\":\"workflow:bill-agreed-fees\",\"id\":\"bill\"}]');
         INSERT INTO object_changes VALUES
             ('ws','invoice',2,2,'updated','money.invoice_issue',
              '{\"number\":{\"from\":null,\"to\":\"INV/2026-27/0001\"},\"issue_date\":{\"from\":null,\"to\":\"2026-11-01\"}}'),
             ('ws','invoice',3,2,'state',NULL,'{\"event\":\"issue\",\"from\":\"draft\",\"to\":\"issued\"}');
         INSERT INTO objects VALUES ('paper','ws','document_file','Invoice PDF',
             '{\"document\":\"invoice\",\"file_id\":\"pdf\",\"format\":\"pdf\",\"sha256\":\"file-digest\"}',
             NULL,1,NULL,NULL,NULL,NULL,2,2);",
    ).unwrap();
    let fields = json!({
        "customer": "buyer", "number": "INV/2026-27/0001", "issue_date": "2026-11-01",
        "currency": "INR", "lines": [{"description": "Service", "qty": 1, "unit_minor": 300_000}],
    });
    db.execute(
        "INSERT INTO objects VALUES ('invoice','ws','invoice','Invoice',?1,'issued',3,NULL,NULL,NULL,NULL,1,2)",
        [fields.to_string()],
    ).unwrap();
    db.execute(
        "INSERT INTO market_bills VALUES ('desk:service:client:once','ws','desk','client','service','invoice',?1,1)",
        [fingerprint(fields.as_object().unwrap())],
    ).unwrap();
    db
}

fn release(db: &Connection, sequence: &str, step: &str, buyer: &str) -> Option<Withheld> {
    let message = Releasing {
        to: &Address::parse(RECIPIENT, Some("email")).unwrap(),
        about: Some(("js_client", "client")),
        purpose: "service",
        files: true,
        prepared: Some(Drafted { sequence, step, connection_id: "desk-email", version: "v1", revised_at: 2 }),
    };
    let fields: Value = json!({"customer": buyer});
    withhold_invoice_letter(db, "ws", "client", &fields, &message).unwrap()
}

#[test]
fn desk_delivery_requires_the_issued_claim_buyer_and_exact_paper() {
    let db = fixture();
    prepare(&db, "first", "one");
    let held = Some(Withheld::Never(RECONCILE.into()));
    assert_eq!(release(&db, "first", "one", "buyer"), None);
    assert_eq!(release(&db, "first", "one", "unrelated-buyer"), held);

    db.execute(
        "INSERT INTO market_bills VALUES ('other','ws','desk','other','service','invoice',NULL,1)",
        [],
    )
    .unwrap();
    assert_eq!(release(&db, "first", "one", "buyer"), held);
    db.execute("DELETE FROM market_bills WHERE key='other'", []).unwrap();

    db.execute(
        "INSERT INTO objects VALUES ('other','ws','js_client','Other client','{\"customer\":\"buyer\"}',
         'active',1,NULL,NULL,NULL,NULL,1,1)",
        [],
    )
    .unwrap();
    assert_eq!(release(&db, "first", "one", "buyer"), held);
    db.execute("DELETE FROM objects WHERE id='other'", []).unwrap();

    db.execute("UPDATE outreach_steps SET files=json_set(files,'$[0].sha256','different')", []).unwrap();
    assert_eq!(release(&db, "first", "one", "buyer"), held);
}

#[test]
fn desk_delivery_needs_the_original_issued_terms_even_after_a_merge_is_reversed() {
    let db = fixture();
    prepare(&db, "first", "one");
    db.execute_batch(
        "INSERT INTO object_changes VALUES
           ('ws','invoice',4,3,'updated','merge:buyer:other','{\"customer\":{\"from\":\"buyer\",\"to\":\"other\"}}'),
           ('ws','invoice',5,4,'updated','unmerge:buyer','{\"customer\":{\"from\":\"other\",\"to\":\"buyer\"}}');
         UPDATE objects SET version=5 WHERE id='invoice';",
    ).unwrap();
    assert_eq!(release(&db, "first", "one", "buyer"), Some(Withheld::Never(RECONCILE.into())));
}

#[test]
fn desk_delivery_suppresses_another_letter_while_delivery_is_pending_or_uncertain() {
    let db = fixture();
    prepare(&db, "first", "one");
    prepare(&db, "second", "two");
    let held = Some(Withheld::Never(RECONCILE.into()));
    assert_eq!(release(&db, "first", "one", "buyer"), None);
    for state in ["draft", "approved", "sending", "uncertain", "sent"] {
        db.execute("UPDATE outreach_steps SET state=?1 WHERE id='one'", [state]).unwrap();
        assert_eq!(release(&db, "second", "two", "buyer"), held, "{state}");
    }
    db.execute("UPDATE outreach_steps SET state='cancelled' WHERE id='one'", []).unwrap();
    assert_eq!(release(&db, "second", "two", "buyer"), None);
}
