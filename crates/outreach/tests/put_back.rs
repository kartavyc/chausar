//! Two approved messages leave; then a copy of the data made before they left is put back by hand.
//! Their receipts are not in the copy, so without more both would leave a second time. The copy
//! starts asleep, nothing leaves, and the owner is told that what left after the copy is unknown.
//! (From the fifth safety review, `r5_an_older_copy_sends_again`.)

mod common;
use chausar_kernel::hold::{self, Why};
use chausar_kernel::testkit::START;
use chausar_kernel::{HOUR, MINUTE, mark};
use common::Desk;
use serde_json::json;

#[tokio::test(flavor = "multi_thread")]
async fn an_older_copy_put_back_sends_nothing_again() {
    let d = Desk::new().await;
    let id = d.ok("outreach.start", json!({ "recipient": { "name": "Asha Rao", "address": "asha@example.com", "channel": "gmail" }, "purpose": "outreach",
        "steps": [{ "subject": "One", "text": "Hello Asha, one.", "at": START + 2 * HOUR }] })).await["id"].as_str().unwrap().to_string();
    let plain = d.ok("outreach.start", json!({ "recipient": { "name": "Ravi Nair", "address": "ravi@example.com", "channel": "gmail" }, "purpose": "outreach",
        "steps": [{ "subject": "One", "text": "Hello Ravi, one." }] })).await["id"].as_str().unwrap().to_string();
    d.approve(&id, 1).await;
    d.approve(&plain, 1).await;
    // A consent on record when the copy is made (consents are never changed or removed)...
    d.ok("consent.record", json!({ "address": "dev@example.com", "purpose": "newsletter", "granted": true, "evidence": { "source": "form:footer", "text": "Yes, send me the monthly letter.", "version": "2", "given_by": "person" } })).await;
    let root = d.k.home().root().to_path_buf();
    let copy = root.parent().unwrap().join(format!("copy-{}.sqlite", chausar_kernel::new_id("b")));
    d.k.db().backup_to(&copy).unwrap();
    d.k.clock().advance(2 * HOUR + MINUTE);
    for _ in 0..5 {
        d.settle_down().await;
    }
    let before = d.inbox.left().len();
    // ...and withdrawn after it.
    d.ok("consent.record", json!({ "address": "dev@example.com", "purpose": "newsletter", "granted": false, "evidence": { "source": "form:footer", "text": "Please stop the letter.", "version": "2", "given_by": "person" } })).await;
    assert!(before >= 1, "the approved messages left");
    let now = d.k.now();
    let ws = d.ws.clone();
    d.k.shutdown().await;
    drop(d);

    for e in ["chausar.sqlite-wal", "chausar.sqlite-shm"] {
        let _ = std::fs::remove_file(root.join(e));
    }
    std::fs::copy(&copy, root.join("chausar.sqlite")).unwrap();
    let inbox = common::Inbox::default();
    inbox.0.lock().unwrap().connections =
        vec![common::connection("con_mail", "gmail", "desk@studio.example")];
    let d = Desk::open(chausar_kernel::Home::new(root), now + 5 * MINUTE, inbox).await;
    for _ in 0..3 {
        d.settle_down().await;
        d.k.clock().advance(12 * HOUR);
    }
    d.settle_down().await;
    assert_eq!(
        d.inbox.left().len(),
        0,
        "nothing left again: {:?}",
        d.inbox.left().iter().map(|m| &m.to).collect::<Vec<_>>()
    );
    assert_eq!(d.k.db().read(|c| hold::get(c, &ws)).unwrap().map(|h| h.why), Some(Why::PutBack));
    let said = d.k.db().read(mark::put_back_said).unwrap().expect("the owner is told");
    // The withdrawal made after the copy is still there; the copy cannot bring the yes back.
    let check = d
        .ok(
            "consent.check",
            json!({ "address": "dev@example.com", "purpose": "newsletter", "channel": "email" }),
        )
        .await;
    assert_eq!(
        (check["allowed"].as_bool(), check["withdrawn"].as_bool()),
        (Some(false), Some(true)),
        "{check}"
    );
    assert!(said.data_from.is_some_and(|t| t < now), "{said:?}");
    d.k.shutdown().await;
    let _ = std::fs::remove_file(copy);
}
