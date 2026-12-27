//! A progress form represents one append against the exact week and plan on screen.
mod common;
use chausar_kernel::Code;
use common::{Desk, list, running};
use serde_json::{Value, json};

fn form(w: &Value, number: i64) -> Value {
    let goal = &w["goals"][0];
    json!({"id":w["plan_id"], "goal":goal["what"], "number":number, "note":"  Three visits  ",
        "expect":{"version":w["version"],"from":w["from"],"entries":list(goal,"notes").len()}})
}

#[tokio::test(flavor = "multi_thread")]
async fn two_copies_of_a_form_count_once_and_corrections_preserve_the_log() {
    let d = Desk::new().await;
    running(&d).await;
    let w = d.ok("plans.week", json!({})).await;
    let input = form(&w, 3);
    let (a, b) =
        tokio::join!(d.call("plans.progress", input.clone()), d.call("plans.progress", input.clone()));
    let first = match (a, b) {
        (Ok(v), Err(e)) | (Err(e), Ok(v)) => {
            assert_eq!(e.code, Code::Conflict);
            v
        }
        pair => panic!("expected exactly one success: {pair:?}"),
    };
    assert_eq!(first["goals"][0]["done"], 3);
    assert_eq!(first["goals"][0]["notes"][0]["note"], "Three visits");
    for bad in [i64::MIN, -4, 0, 10_001] {
        assert!(d.call("plans.progress", form(&first, bad)).await.is_err());
    }
    let corrected = d.ok("plans.progress", form(&first, -3)).await;
    assert_eq!(corrected["goals"][0]["done"], 0);
    assert_eq!(list(&corrected["goals"][0], "notes").len(), 2);
    assert_eq!(d.call("plans.progress", input).await.unwrap_err().code, Code::Conflict);
    let mut wrong_version = form(&corrected, 2);
    wrong_version["expect"]["version"] = json!(0);
    assert_eq!(d.call("plans.progress", wrong_version).await.unwrap_err().code, Code::Conflict);
    d.clock.advance(7 * chausar_kernel::DAY);
    assert_eq!(d.call("plans.progress", form(&corrected, 2)).await.unwrap_err().code, Code::Conflict);
    let next = d.ok("plans.week", json!({})).await;
    assert!(list(&next["goals"][0], "notes").is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn evidence_must_still_be_finished_and_available_when_the_entry_is_saved() {
    let d = Desk::new().await;
    running(&d).await;
    let w = d.ok("plans.week", json!({})).await;
    let file = d.write("Visits.txt", "Three visits").await;
    let mut entry = form(&w, 3);
    entry["evidence"] = json!({"kind":"file","id":file});
    for mark in [json!({"id":file,"draft":true}), json!({"id":file,"withheld":"Waiting"})] {
        d.ok("files.mark", mark).await;
        assert!(d.call("plans.progress", entry.clone()).await.is_err());
    }
    d.ok("files.mark", json!({"id":file})).await;
    let w = d.ok("plans.progress", entry).await;
    let task = d.ok("tasks.create", json!({"title":"New visit"})).await;
    let mut pending = form(&w, 1);
    pending["evidence"] = json!({"kind":"task","id":task["id"]});
    assert!(d.call("plans.progress", pending).await.is_err());
    let done = list(&w, "work").iter().find(|t| t["state"] == "done").expect("finished work");
    let mut completed = form(&w, 1);
    completed["evidence"] = json!({"kind":"task","id":done["task_id"]});
    let w = d.ok("plans.progress", completed).await;
    assert_eq!(w["goals"][0]["done"], 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revision_is_fixed_when_counted_and_never_counts_twice() {
    let d = Desk::new().await;
    running(&d).await;
    let file = d.write("Log.txt", "Earlier").await;
    let w = d.ok("plans.week", json!({})).await;
    let mut input = form(&w, 1);
    input["evidence"] = json!({"kind":"file","id":file,"version":1});
    d.ok("files.write", json!({"path":"Log.txt","text":"Approved","expect_version":1})).await;
    assert_eq!(d.call("plans.progress", input.clone()).await.unwrap_err().code, Code::Conflict);
    // An older client only gives the id. A new entry from it still gets an exact version.
    input["evidence"] = json!({"kind":"file","id":file});
    let w = d.ok("plans.progress", input).await;
    let saved = &w["goals"][0]["notes"][0];
    assert_eq!(saved["evidence"], json!({"kind":"file","id":file,"version":2}));
    d.ok("files.write", json!({"path":"Log.txt","text":"Newer","expect_version":2})).await;
    let text = d.ok("files.read", json!({"id":file,"version":saved["evidence"]["version"]})).await;
    assert_eq!(text["text"], "Approved");
    let mut again = form(&w, 1);
    again["evidence"] = json!({"kind":"file","id":file,"version":3});
    assert_eq!(d.call("plans.progress", again).await.unwrap_err().code, Code::Conflict);
    // Simulate a pre-upgrade row. Never invent a version for it or let a later
    // week count this same file just because the old JSON omitted that field.
    d.owner()
        .write(|tx| {
            tx.execute(
                "UPDATE plan_progress SET evidence=json_remove(evidence,'$.version') WHERE id=?",
                [saved["id"].as_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    let old = d.ok("plans.week", json!({})).await;
    assert_eq!(old["goals"][0]["notes"][0]["evidence"], json!({"kind":"file","id":file}));
    d.clock.advance(7 * chausar_kernel::DAY);
    let next = d.ok("plans.week", json!({})).await;
    let mut again = form(&next, 1);
    again["evidence"] = json!({"kind":"file","id":file,"version":3});
    assert_eq!(d.call("plans.progress", again).await.unwrap_err().code, Code::Conflict);
}
