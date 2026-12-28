use super::*;
use crate::install::run::{self, ItemStatus};
use chausar_kernel::{Clock, Kernel, Module, testkit};
use serde_json::Value;
use std::path::Path;

const INSTALLATION: &str = "ins_recovery_fixture";

fn modules() -> Vec<Box<dyn Module>> {
    vec![Box::new(crate::Market::new(Vec::new))]
}

fn open(home: chausar_kernel::Home) -> Kernel {
    testkit::open(home, Clock::manual(testkit::START), modules())
}

async fn reopen(k: Kernel) -> Kernel {
    let cut = testkit::power_cut(&k);
    let home = cut.home(&k).await;
    open(home)
}

fn permission(title: &str) -> Value {
    json!({"title": title, "rule": "ask", "scope": {"tools": ["objects.create"]}, "enabled": false})
}

fn item(key: &str, title: &str) -> plan::Item {
    plan::Item {
        key: key.into(),
        kind: ItemKind::Permission,
        title: title.into(),
        summary: String::new(),
        op: "permissions.save".into(),
        input: json!({"policy": permission(title), "origin": "playbook:tidy-books"}),
        missing_module: None,
    }
}

fn placed(item: plan::Item, id: &str) -> Placed {
    Placed {
        item,
        id: Some(id.into()),
        status: ItemStatus::Done,
        held: true,
        active: false,
        note: None,
        hash: None,
        base: None,
        removed_by_owner: false,
        offered: None,
    }
}

async fn fixture() -> (Kernel, Placed) {
    let k = open(testkit::temp_home());
    let c = testkit::owner(&k);
    let p = item("permission:old", "Old permission");
    let result = c.call(&p.op, p.input.clone()).await.unwrap();
    let old = placed(p, &run::id_in(&result).unwrap());
    let ws = c.workspace().unwrap();
    let files =
        crate::load::read_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tidy-books"))
            .unwrap();
    c.write(|tx| {
        tx.execute(
            "INSERT INTO market_installations(id,workspace_id,kind,ref_id,version,title,state,files,base_files,items,created_at,updated_at)
             VALUES (?1,?2,'playbook','tidy-books','1.0.0','Fixture','active',?3,?3,?4,?5,?5)",
            params![INSTALLATION, ws, serde_json::to_string(&files)?, serde_json::to_string(&[&old])?, tx.now],
        )?;
        Ok(())
    }).unwrap();
    (k, old)
}

fn begin(c: &Ctx, direction: Direction, old: &Placed, next: Vec<plan::Item>) -> Journal {
    let ws = c.workspace().unwrap();
    let head = c.read(|db| Head::read(db, ws, INSTALLATION)).unwrap();
    let mut target = super::super::snapshot(&head.inst);
    target.version = if direction == Direction::Update { "1.1.0" } else { "0.9.0" }.into();
    let manifest = target.files.get_mut("playbook.yaml").unwrap();
    *manifest = manifest.replacen("version: 1.0.0", &format!("version: {}", target.version), 1);
    let watched = Journal::watch(c, std::slice::from_ref(old), &next).unwrap();
    let mut decisions: BTreeMap<_, _> =
        next.iter().map(|p| (p.key.clone(), Do::Make { held: true })).collect();
    decisions.insert(old.item.key.clone(), Do::TakeAway);
    Journal::begin(
        c,
        &head,
        Change { direction, target, next, decisions, retirement: None, parts: vec![] },
        watched,
    )
    .unwrap()
}

async fn review(c: &Ctx) -> Value {
    c.call("playbooks.change_review", json!({"installation": INSTALLATION})).await.unwrap()
}

async fn state(c: &Ctx) -> Value {
    c.call("playbooks.installation", json!({"installation": INSTALLATION})).await.unwrap()
}

#[tokio::test]
async fn restart_continues_an_update_from_the_last_completed_part_once() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let lock = lease::existing(&c, INSTALLATION, true).unwrap();
    let p = item("permission:next", "New permission");
    let mut change = begin(&c, Direction::Update, &old, vec![p.clone()]);
    let saved = change.call(&c, &p, &p.op, p.input.clone(), None).await.unwrap();
    change.checkpoint(&c, placed(p, &run::id_in(&saved).unwrap())).unwrap();
    assert_eq!(state(&c).await["state"], "changing");
    drop(lock);
    drop(c);

    let k = reopen(k).await;
    let c = testkit::owner(&k);
    let r = review(&c).await;
    assert_eq!(r["status"], "can_continue", "{r:#}");
    assert_eq!(r["actions"][0]["id"], saved["id"]);
    assert_eq!(r["actions"][0]["status"], "recorded");
    let input = json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"]});
    let result = c.call("playbooks.change_continue", input.clone()).await.unwrap();
    assert_eq!(result["outcome"], "updated", "{result:#}");
    assert_eq!(state(&c).await["state"], "active");
    assert_eq!(state(&c).await["version"], "1.1.0");
    assert_eq!(review(&c).await, Value::Null);
    assert_eq!(c.call("playbooks.change_continue", input).await.unwrap_err().code, Code::Conflict);
    let rules = c.call("permissions.list", json!({})).await.unwrap();
    let rules = rules.as_array().unwrap();
    assert_eq!(rules.iter().filter(|p| p["title"] == "New permission").count(), 1);
    assert!(!rules.iter().any(|p| p["title"] == "Old permission"));
    k.shutdown().await;
}

#[tokio::test]
async fn restart_reports_an_unconfirmed_rollback_removal_and_blocks_a_retry() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let lock = lease::existing(&c, INSTALLATION, true).unwrap();
    let mut j = begin(&c, Direction::Rollback, &old, vec![]);
    j.start_action(&c, &old.item, "permissions.remove", old.id.as_deref(), "fixture".into()).unwrap();
    let (guarded, _) = j.guarded(&c, c.workspace().unwrap()).unwrap();
    guarded.call("permissions.remove", json!({"id": old.id})).await.unwrap();
    // The owner transaction committed. The engine died before recording the result.
    drop(lock);
    drop(c);
    let k = reopen(k).await;
    let c = testkit::owner(&k);
    let r = review(&c).await;
    assert_eq!(r["direction"], "rollback");
    assert_eq!(r["status"], "needs_owner", "{r:#}");
    assert_eq!(r["can_discard"], false);
    assert_eq!(r["actions"][0]["status"], "unconfirmed");
    assert_eq!(r["actions"][0]["write"], "committed");
    assert_eq!(r["actions"][0]["operation"], "permissions.remove");
    assert_eq!(r["actions"][0]["id"], json!(old.id));
    assert_eq!(state(&c).await["state"], "changing");
    assert_eq!(state(&c).await["version"], "1.0.0");
    for op in [
        "playbooks.pause",
        "playbooks.resume",
        "playbooks.remove",
        "playbooks.rollback",
        "playbooks.change_continue",
    ] {
        let input = if op.ends_with("change_continue") {
            json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"]})
        } else {
            json!({"installation": INSTALLATION})
        };
        assert_eq!(c.call(op, input).await.unwrap_err().code, Code::Conflict, "{op}");
    }
    for action in ["discard", "resolve"] {
        let mut input = json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"]});
        input[action] = json!(true);
        assert_eq!(c.call("playbooks.change_continue", input).await.unwrap_err().code, Code::Conflict);
    }
    assert!(
        !c.call("permissions.list", json!({}))
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["title"] == "Old permission")
    );
    k.shutdown().await;
}

#[tokio::test]
async fn a_write_checks_for_edits_after_the_intent_even_at_the_same_time() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let mut j = begin(&c, Direction::Rollback, &old, vec![]);
    j.start_action(&c, &old.item, "permissions.remove", old.id.as_deref(), "fixture".into()).unwrap();
    let in_flight = review(&c).await;
    assert_eq!(in_flight["status"], "needs_owner");
    assert_eq!(in_flight["can_discard"], false);
    assert_eq!(in_flight["resolution"], Value::Null);
    for title in ["Owner's edit", "Old permission"] {
        c.call("permissions.save", json!({"id": old.id, "policy": permission(title)})).await.unwrap();
    }
    let ws = c.workspace().unwrap();
    let (guarded, _) = j.guarded(&c, ws).unwrap();
    let err = guarded.call("permissions.remove", json!({"id": old.id})).await.unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert!(!c.read(|db| j.wrote(db, ws)).unwrap());
    let r = review(&c).await;
    assert_eq!(r["status"], "needs_owner");
    assert_eq!(r["can_discard"], false);
    assert_eq!(r["resolution"], Value::Null);
    assert!(r["actions"].as_array().unwrap().iter().any(|a| a["status"] == "changed_since"));
    k.shutdown().await;
}

#[tokio::test]
async fn crash_after_a_returned_write_before_the_part_checkpoint_stays_visible() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let p = item("permission:next", "New permission");
    let mut j = begin(&c, Direction::Update, &old, vec![p.clone()]);
    let saved = j.call(&c, &p, &p.op, p.input.clone(), None).await.unwrap();
    drop(c);
    let k = reopen(k).await;
    let c = testkit::owner(&k);
    let r = review(&c).await;
    assert_eq!(r["status"], "needs_owner");
    assert_eq!(r["can_discard"], false);
    assert_eq!(r["resolution"], Value::Null);
    assert_eq!(r["actions"][0]["status"], "recorded");
    assert_eq!(r["actions"][0]["write"], "committed");
    assert_eq!(r["actions"][0]["id"], saved["id"]);
    k.shutdown().await;
}

#[tokio::test]
async fn an_accepted_retry_fences_a_different_request_for_the_same_part() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let lock = lease::existing(&c, INSTALLATION, true).unwrap();
    let ws = c.workspace().unwrap();
    let p = item("permission:next", "New permission");
    let mut j = begin(&c, Direction::Update, &old, vec![p.clone()]);
    let digest = crate::catalog::package::sha256(&serde_json::to_string(&(None::<&str>, &p.input)).unwrap());
    j.start_action(&c, &p, &p.op, None, digest).unwrap();
    let failed = j.actions.last_mut().unwrap();
    failed.status = ActionStatus::Failed;
    failed.write = Some(WriteEvidence::Unwritten);
    c.write(|tx| j.persist(&c, tx, ws)).unwrap();
    drop(lock);
    let r = review(&c).await;
    assert_eq!(r["resolution"]["kind"], "unwritten_step");
    let lock = lease::recover(&c, INSTALLATION, true).unwrap();
    let (_, mut j) = Journal::recover(
        &c,
        ws,
        &super::super::RecoverInput {
            installation: INSTALLATION.into(),
            fingerprint: r["fingerprint"].as_str().unwrap().into(),
            resolve: true,
            discard: false,
        },
    )
    .unwrap();
    let wrong = json!({"policy": permission("Unreviewed permission"), "origin": "playbook:tidy-books"});
    assert_eq!(j.call(&c, &p, &p.op, wrong, None).await.unwrap_err().code, Code::Conflict);
    assert!(!c.read(|db| j.wrote(db, ws)).unwrap());
    assert_eq!(j.actions.len(), 1);
    assert!(j.call(&c, &p, &p.op, p.input.clone(), None).await.is_ok());
    drop(lock);
    k.shutdown().await;
}

#[tokio::test]
async fn an_old_journal_can_resolve_a_completed_prefix_but_cannot_prove_a_failed_tail_unwritten() {
    for failed_tail in [false, true] {
        let (k, old) = fixture().await;
        let c = testkit::owner(&k);
        let p = item("permission:next", "New permission");
        let mut j = begin(&c, Direction::Update, &old, vec![p.clone()]);
        let saved = j.call(&c, &p, &p.op, p.input.clone(), None).await.unwrap();
        j.checkpoint(&c, placed(p, &run::id_in(&saved).unwrap())).unwrap();
        if failed_tail {
            j.start_action(&c, &old.item, "permissions.remove", old.id.as_deref(), "fixture".into()).unwrap();
            j.actions.last_mut().unwrap().status = ActionStatus::Failed;
        }
        j.checkpoint_actions = None;
        for action in &mut j.actions {
            action.request = None;
            action.write = None;
        }
        j.progress = Progress::NeedsOwner { error: "Synthetic failure".into(), correctable: false };
        c.write(|tx| j.persist(&c, tx, c.workspace()?)).unwrap();
        let r = review(&c).await;
        assert_eq!(r["status"], "needs_owner");
        assert_eq!(r["can_discard"], false);
        let result = c
            .call(
                "playbooks.change_continue",
                json!({
                    "installation": INSTALLATION, "fingerprint": r["fingerprint"], "resolve": true
                }),
            )
            .await;
        if failed_tail {
            assert_eq!(r["resolution"], Value::Null);
            assert_eq!(result.unwrap_err().code, Code::Conflict);
        } else {
            assert_eq!(r["resolution"]["kind"], "verified_prefix");
            assert_eq!(result.unwrap()["outcome"], "updated");
        }
        k.shutdown().await;
    }
}

#[tokio::test]
async fn evidence_without_the_local_review_cannot_authorize_resume() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let j = begin(&c, Direction::Rollback, &old, vec![]);
    // Workspace files carry the journal table, which has no copy of this local vault binding.
    c.write(|tx| Vault::remove_named(tx, &j.local_key())).unwrap();
    let r = review(&c).await;
    assert_eq!(r["status"], "needs_owner");
    assert_eq!(r["can_discard"], false);
    let err = c
        .call(
            "playbooks.change_continue",
            json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    assert_eq!(state(&c).await["state"], "changing");
    k.shutdown().await;
}

#[tokio::test]
async fn owner_edit_after_recovery_review_blocks_writes_and_can_keep_the_unchanged_version() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let _j = begin(&c, Direction::Rollback, &old, vec![]);
    drop(c);
    let k = reopen(k).await;
    let c = testkit::owner(&k);
    let r = review(&c).await;
    assert_eq!(r["status"], "can_continue");
    let input = json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"]});
    c.call("permissions.save", json!({"id": old.id, "policy": permission("Owner's edit")})).await.unwrap();
    assert_eq!(c.call("playbooks.change_continue", input).await.unwrap_err().code, Code::Conflict);
    let r = review(&c).await;
    assert_eq!(r["status"], "needs_owner", "{r:#}");
    assert_eq!(r["actions"][0]["status"], "changed_since");
    assert_eq!(r["actions"][0]["id"], json!(old.id));
    assert_eq!(r["can_discard"], true);
    let discarded = c
        .call(
            "playbooks.change_continue",
            json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"], "discard": true}),
        )
        .await
        .unwrap();
    assert_eq!(discarded["outcome"], "discarded");
    assert_eq!(state(&c).await["state"], "active");
    assert_eq!(state(&c).await["version"], "1.0.0");
    assert!(
        c.call("permissions.list", json!({}))
            .await
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["title"] == "Owner's edit")
    );
    k.shutdown().await;
}

#[tokio::test]
async fn an_edit_to_a_newly_saved_part_blocks_the_remaining_work_after_restart() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let p = item("permission:next", "New permission");
    let mut j = begin(&c, Direction::Update, &old, vec![p.clone()]);
    let saved = j.call(&c, &p, &p.op, p.input.clone(), None).await.unwrap();
    let id = run::id_in(&saved).unwrap();
    j.checkpoint(&c, placed(p, &id)).unwrap();
    drop(c);

    let k = reopen(k).await;
    let c = testkit::owner(&k);
    let before = review(&c).await;
    c.call("permissions.save", json!({"id": id, "policy": permission("Owner's new permission")}))
        .await
        .unwrap();
    let err = c
        .call(
            "playbooks.change_continue",
            json!({"installation": INSTALLATION, "fingerprint": before["fingerprint"]}),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, Code::Conflict);
    let after = review(&c).await;
    assert_eq!(after["status"], "needs_owner");
    assert_eq!(after["can_discard"], false);
    assert!(
        after["actions"].as_array().unwrap().iter().any(|a| a["id"] == id && a["status"] == "changed_since")
    );
    let rules = c.call("permissions.list", json!({})).await.unwrap();
    assert!(rules.as_array().unwrap().iter().any(|p| p["title"] == "Owner's new permission"));
    assert!(rules.as_array().unwrap().iter().any(|p| p["title"] == "Old permission"));
    k.shutdown().await;
}

#[tokio::test]
async fn rollback_can_finish_after_the_final_transaction_rolled_back() {
    let (k, old) = fixture().await;
    let c = testkit::owner(&k);
    let mut j = begin(&c, Direction::Rollback, &old, vec![]);
    super::super::reconcile::apply(&c, INSTALLATION, &[old], &mut j).await.unwrap();
    let ws = c.workspace().unwrap();
    let failed = c.write(|tx| {
        j.finish(&c, tx, ws, |tx, _| {
            tx.execute("UPDATE market_installations SET version='0.9.0' WHERE id=?", [INSTALLATION])?;
            Err(Error::internal("synthetic failure before final commit"))
        })
    });
    assert!(failed.is_err());
    assert_eq!(state(&c).await["version"], "1.0.0");
    drop(c);
    let k = reopen(k).await;
    let c = testkit::owner(&k);
    let r = review(&c).await;
    assert_eq!(r["status"], "can_continue", "{r:#}");
    let applied = c
        .call(
            "playbooks.change_continue",
            json!({"installation": INSTALLATION, "fingerprint": r["fingerprint"]}),
        )
        .await
        .unwrap();
    assert_eq!(applied["outcome"], "rolled_back", "{applied:#}");
    assert_eq!(state(&c).await["version"], "0.9.0");
    assert_eq!(state(&c).await["state"], "active");
    k.shutdown().await;
}
