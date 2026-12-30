//! The last installation read may precede another window's change. The operation
//! must reject that review before taking away even one part.
use super::common::{Desk, edit, shipped, write};
use chausar_kernel::{Actor, Code, Role};
use chausar_market::catalog::package::sha256;
use serde_json::{Value, json};
use std::fs::{File, TryLockError};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

fn id(copy: &Value) -> Value {
    json!({"installation":copy["installation"]})
}

fn confirmed(copy: &Value) -> Value {
    let revision = copy["removal"]["revision"].as_str().unwrap();
    assert!(!revision.is_empty());
    json!({"installation":copy["installation"], "expected_revision":revision})
}

async fn stale(d: &Desk, request: Value) {
    let e = d.c.call("market.remove", request).await.unwrap_err();
    assert_eq!(e.code, Code::Conflict, "{e:?}");
    assert_eq!(e.data.unwrap()["conflict"], "stale_removal");
}

async fn skill(d: &Desk, copy: &Value) -> Value {
    d.ok("skills.get", json!({"id":copy["items"][0]["id"]})).await
}

#[tokio::test]
async fn updated_and_rolled_back_copies_require_fresh_reviews() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("Studio").await;
    let publisher = ("studio", "Studio");
    let files = shipped("skills", "weekly-summary");
    let old = write(&dir, files.clone(), publisher, "1.0.0", None);
    let first = d.install("skill", "weekly-summary", Some(&source), json!({})).await;
    let review = d.ok("market.installation", id(&first)).await;
    let (_, facts) = d.c.facts("market.remove", &id(&first)).await.unwrap();
    assert_eq!(facts.content.as_deref(), review["removal"]["revision"].as_str());
    std::fs::remove_dir_all(old).unwrap();
    write(&dir, files, publisher, "1.1.0", None);
    let page = d.get("skill", "weekly-summary", Some(&source)).await;
    let updated = d
        .ok(
            "market.update",
            json!({
                "installation":first["installation"],"content":page["update_changes"]["content"]
            }),
        )
        .await;
    stale(&d, confirmed(&review)).await;
    assert_eq!(skill(&d, &updated).await["current"]["version"], updated["items"][0]["version"]);
    let back = d.ok("market.rollback", id(&first)).await;
    assert_eq!(back["version"], first["version"]);
    stale(&d, confirmed(&updated)).await;
    stale(&d, confirmed(&first)).await;
    assert_eq!(skill(&d, &back).await["current"]["version"], back["items"][0]["version"]);
    let result = d.ok("market.remove", confirmed(&back)).await;
    assert_eq!(result["stays"], review["removal"]["stays"]);
    assert_eq!(d.c.call("market.rollback", id(&first)).await.unwrap_err().code, Code::NotFound);
}

#[tokio::test]
async fn a_new_user_blocks_removal_and_an_updated_dependency_invalidates_its_parents_review() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("Studio").await;
    let publisher = ("studio", "Studio");
    let files = shipped("skills", "payment-reminder");
    let old = write(&dir, files.clone(), publisher, "1.0.0", None);
    write(&dir, shipped("agents", "bookkeeper"), publisher, "1.0.0", None);
    let dep = d.install("skill", "payment-reminder", Some(&source), json!({})).await;
    let parent = d.install("agent", "bookkeeper", Some(&source), json!({})).await;
    stale(&d, confirmed(&dep)).await;
    let blocked = d.ok("market.installation", id(&dep)).await;
    let error = d.c.call("market.remove", confirmed(&blocked)).await.unwrap_err();
    assert!(error.message.contains("Bookkeeper"), "{error:?}");
    skill(&d, &dep).await;
    std::fs::remove_dir_all(old).unwrap();
    write(&dir, files, publisher, "1.1.0", None);
    let page = d.get("skill", "payment-reminder", Some(&source)).await;
    let updated = d
        .ok(
            "market.update",
            json!({
                "installation":dep["installation"],"content":page["update_changes"]["content"]
            }),
        )
        .await;
    let now = d.ok("market.installation", id(&parent)).await;
    assert_eq!(now["with"], parent["with"]);
    stale(&d, confirmed(&parent)).await;
    let agent = json!({"id":parent["items"][0]["id"]});
    assert_eq!(d.ok("agents.get", agent.clone()).await["state"], "active");
    let receipt = d.ok("market.remove", confirmed(&now)).await;
    assert_eq!(receipt["kept"], json!(["Payment reminder"]));
    assert_eq!(d.ok("agents.get", agent).await["state"], "archived");
    stale(&d, confirmed(&updated)).await;
    skill(&d, &dep).await;
    d.ok("market.remove", id(&dep)).await;
}

#[tokio::test]
async fn an_update_can_start_needing_an_already_installed_package() {
    let d = Desk::new().await;
    let (source, dir) = d.folder("Studio").await;
    let publisher = ("studio", "Studio");
    let mut files = shipped("skills", "weekly-summary");
    let old = write(&dir, files.clone(), publisher, "1.0.0", None);
    let parent = d.install("skill", "weekly-summary", Some(&source), json!({})).await;
    let dep = d.install("skill", "payment-reminder", None, json!({})).await;
    std::fs::remove_dir_all(old).unwrap();
    edit(&mut files, "package.yaml", |m| m["needs"]["packages"] = json!(["skill/payment-reminder"]));
    write(&dir, files, publisher, "1.1.0", None);
    let page = d.get("skill", "weekly-summary", Some(&source)).await;
    d.ok(
        "market.update",
        json!({
            "installation":parent["installation"],"content":page["update_changes"]["content"]
        }),
    )
    .await;
    stale(&d, confirmed(&dep)).await;
    let current = d.ok("market.installation", id(&parent)).await;
    assert_eq!(current["removal"]["kept"], json!(["Payment reminder"]));
    assert_eq!(current["with"], json!([]));
    assert_eq!(d.c.call("market.remove", id(&dep)).await.unwrap_err().code, Code::Conflict);
    let blocked = d.ok("market.installation", id(&dep)).await;
    d.ok("market.rollback", id(&parent)).await;
    stale(&d, confirmed(&blocked)).await;
    skill(&d, &dep).await;
    d.ok("market.remove", id(&dep)).await;
}

#[tokio::test]
async fn a_review_never_follows_a_replacement_or_crosses_workspaces_or_grants_access() {
    let d = Desk::new().await;
    let first = d.install("skill", "payment-reminder", None, json!({})).await;
    d.ok("market.remove", id(&first)).await;
    let next = d.install("skill", "payment-reminder", None, json!({})).await;
    stale(&d, confirmed(&first)).await;
    let mut swapped = confirmed(&first);
    swapped["installation"] = next["installation"].clone();
    stale(&d, swapped).await;
    let member = d.c.clone().with_actor(Actor::Person { device_id: "guest".into(), role: Role::Member });
    assert_eq!(member.call("market.remove", confirmed(&next)).await.unwrap_err().code, Code::Denied);
    let other = d.ok("workspaces.create", json!({"name":"Other shop","kind":"business"})).await;
    let c = d.k.ctx(Actor::Owner, other["id"].as_str());
    assert_eq!(c.call("market.remove", confirmed(&next)).await.unwrap_err().code, Code::NotFound);
    let page = c.call("market.get", json!({"kind":"skill","id":"payment-reminder"})).await.unwrap();
    let theirs = c
        .call("market.install", json!({"kind":"skill","id":"payment-reminder","content":page["content"]}))
        .await
        .unwrap();
    let mut foreign = confirmed(&theirs);
    foreign["installation"] = next["installation"].clone();
    stale(&d, foreign).await;
    skill(&d, &next).await;
    d.ok("market.remove", confirmed(&next)).await;
    c.call("skills.get", json!({"id":theirs["items"][0]["id"]})).await.unwrap();
}

#[tokio::test]
async fn all_package_writers_share_the_lease_through_delegated_deletion_and_commit() {
    let d = Desk::new().await;
    let copy = d.install("skill", "payment-reminder", None, json!({})).await;
    let page = d.get("agent", "bookkeeper", None).await;
    let lock = d.k.home().root().join("market-locks").join(sha256(d.c.workspace().unwrap()));
    let file = File::options().read(true).write(true).open(&lock).unwrap();
    file.try_lock().unwrap();
    for (op, input) in [
        ("market.install", json!({"kind":"agent","id":"bookkeeper","content":page["content"]})),
        ("market.rollback", id(&copy)),
        ("market.update", json!({"installation":copy["installation"],"content":"other"})),
        ("market.remove", confirmed(&copy)),
        ("market.remove", id(&copy)),
    ] {
        let e = d.c.call(op, input).await.unwrap_err();
        assert_eq!(e.code, Code::Conflict);
        assert!(e.message.contains("in progress"), "{op}: {e:?}");
    }
    skill(&d, &copy).await;
    drop(file);
    let writes = Arc::new(AtomicUsize::new(0));
    let seen = writes.clone();
    let guarded = d.c.clone().with_write_check(move |_| {
        let second = File::options().read(true).write(true).open(&lock).unwrap();
        assert!(matches!(second.try_lock(), Err(TryLockError::WouldBlock)));
        seen.fetch_add(1, Ordering::Relaxed);
        Ok(())
    });
    guarded.call("market.remove", confirmed(&copy)).await.unwrap();
    assert!(writes.load(Ordering::Relaxed) >= 2);
}

#[tokio::test]
async fn an_agent_approval_for_an_id_alone_cannot_outlive_a_changed_dependency() {
    let d = Desk::new().await;
    let dep = d.install("skill", "payment-reminder", None, json!({})).await;
    let agent = chausar_kernel::testkit::agent(&d.k, "agt_1");
    let e = agent.call("market.remove", id(&dep)).await.unwrap_err();
    assert_eq!(e.code, Code::ApprovalRequired, "{e:?}");
    let ask = d.ok("approvals.get", json!({"id":e.data.unwrap()["approval_id"]})).await;
    assert_eq!(ask["facts"]["content"], dep["removal"]["revision"]);
    d.install("agent", "bookkeeper", None, json!({})).await;
    let result =
        d.c.call(
            "approvals.answer",
            json!({
                "id": ask["id"], "approve":true, "seen":ask["facts"]["bound"]
            }),
        )
        .await;
    assert!(result.is_err(), "{result:?}");
    skill(&d, &dep).await;
}

#[tokio::test]
async fn a_substituted_item_with_the_same_package_version_cannot_trigger_even_the_first_write() {
    let d = Desk::new().await;
    let copy = d.install("skill", "weekly-summary", None, json!({})).await;
    let other = d.install("skill", "payment-reminder", None, json!({})).await;
    let review = d.ok("market.installation", id(&copy)).await;
    assert_eq!(confirmed(&copy), confirmed(&review), "unrelated installs do not invalidate a review");
    // Simulate a replaced part without changing title, version or timestamp.
    // The last item would be deleted first if validation happened inside the loop.
    let parts = json!([other["items"][0], copy["items"][0]]);
    d.c.write(|tx| {
        tx.execute(
            "UPDATE market_packages SET items=? WHERE id=?",
            rusqlite::params![parts.to_string(), copy["installation"].as_str().unwrap()],
        )?;
        Ok(())
    })
    .unwrap();
    let guarded = d.c.clone().with_write_check(|_| panic!("a stale request reached a write"));
    let err = guarded.call("market.remove", confirmed(&review)).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(err.data.unwrap()["conflict"], "stale_removal");
    skill(&d, &copy).await;
    skill(&d, &other).await;
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn local_skill_folders_follow_the_reviewed_installation_and_not_its_public_name() {
    let d = Desk::new().await;
    let first = d.install("skill", "weekly-summary", Some("chausar"), json!({})).await;
    let agent = d.ok("agents.create", json!({"name":"Reva"})).await;
    let target = json!({"agent_id":agent["id"],"skill_id":first["items"][0]["id"]});
    let before = d.ok("skills.folders", target.clone()).await;
    assert!(before["receipt"].is_null());
    let install = json!({"target":target,"review":before["review"],"install":true});
    let saved = d.ok("skills.set_folders", install.clone()).await;
    assert_eq!(saved["intact"], true);
    assert_eq!(d.ok("agents.get", json!({"id":agent["id"]})).await["tools"], agent["tools"]);
    let reviewed = d.ok("market.installation", id(&first)).await;
    d.ok("market.remove", confirmed(&reviewed)).await;
    assert!(d.c.call("skills.folders", target).await.is_err());
    let again = d.install("skill", "weekly-summary", Some("chausar"), json!({})).await;
    assert_ne!(again["items"][0]["id"], first["items"][0]["id"]);
    assert!(d.c.call("skills.set_folders", install).await.is_err());
    let fresh = json!({"agent_id":agent["id"],"skill_id":again["items"][0]["id"]});
    assert!(d.ok("skills.folders", fresh).await["receipt"].is_null());
}
