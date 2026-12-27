//! Emptied fields do not travel: the file a workspace is moved to another computer in holds no
//! trace of the values, in the records, their history, search or anything else that goes along.
use chausar_kernel::{Actor, Kernel, testkit};
use serde_json::{Value, json};

const EMAIL: &str = "quillfeather.move@erasetest.example";
const PHONE: &str = "+919812398123";
const NOTE: &str = "Grandma Quillfeather answers after six";

async fn export(k: &Kernel, ws: &str) -> Vec<u8> {
    let out =
        k.ctx(Actor::Owner, Some(ws)).call("transfer.export", json!({ "workspace_id": ws })).await.unwrap();
    let file =
        k.home().root().join("transfers").join(format!("{}.chausar", out["file_id"].as_str().unwrap()));
    std::fs::read(file).unwrap()
}
fn holds(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[tokio::test]
async fn a_move_carries_no_trace_of_what_was_erased() {
    let k = testkit::kernel(chausar_engine::modules()).await;
    let ws = testkit::first_workspace(&k);
    let me = testkit::owner(&k);
    let c: Value = me
        .call(
            "objects.create",
            json!({"type": "customer", "fields": {"name": "Zephyrine Q", "email": EMAIL, "phone": PHONE, "notes": NOTE}}),
        )
        .await
        .unwrap();
    me.call("objects.update", json!({"id": c["id"], "fields": {"phone": "+91 98123 98124"}})).await.unwrap();

    let before = export(&k, &ws).await;
    for v in [EMAIL, PHONE, NOTE] {
        assert!(holds(&before, v), "the file should carry {v} before, or this test shows nothing");
    }
    me.call("objects.erase_fields", json!({"ids": [c["id"]], "fields": ["email", "phone", "notes"]}))
        .await
        .unwrap();
    let after = export(&k, &ws).await;
    for v in [EMAIL, PHONE, "+919812398124", NOTE, "Grandma", "erasetest.example"] {
        assert!(!holds(&after, v), "the file still carries {v}");
    }
    // What stays travels: the record, and that it changed.
    assert!(holds(&after, "Zephyrine Q") && holds(&after, "erased"));
}
