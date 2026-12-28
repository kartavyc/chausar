use super::Store;
use crate::{FilesModule, model::File, paths::TEMP_PREFIX};
use chausar_kernel::approval::{self, ApprovalState, TOOL_DISPATCHED, TOOL_REVOKED_WHILE_RUNNING};
use chausar_kernel::{Autonomy, Code, Error, Kernel, Module, NewEvent, Setup, base, testkit};
use rusqlite::params;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};

const PATH: &str = "notes/sample.txt";
const ORIGINAL: &str = "Original sample.";
const REPLACEMENT: &str = "Replacement sample.";
const WITHDRAWN: &str = "test.files_write.withdrawn";
const DENIAL: &str = "This piece of work may not use that tool.";

type Revoke = Box<dyn FnOnce(&Kernel) + Send>;

#[derive(Default)]
struct BeforePlacement(Mutex<Option<Revoke>>);

pub(super) fn before_placement(k: &Kernel) {
    let Some(hook) = k.ext::<BeforePlacement>() else { return };
    let revoke = hook.0.lock().unwrap().take();
    if let Some(revoke) = revoke {
        // The hook runs on the blocking worker after both copies are staged. A real DB
        // transaction can now withdraw authority before placement takes the writer lock.
        revoke(k);
    }
}

struct Fixture(Autonomy);

#[async_trait::async_trait]
impl Module for Fixture {
    fn name(&self) -> &'static str {
        "file_write_revocation_fixture"
    }

    fn register(&self, s: &mut Setup) {
        let level = self.0;
        s.autonomy(move |_, _, _| Ok(level));
        s.provide(Arc::new(BeforePlacement::default()));
    }
}

async fn start(level: Autonomy) -> (Kernel, File) {
    let k = testkit::kernel(vec![Box::new(FilesModule::default()), Box::new(Fixture(level))]).await;
    let seed = testkit::owner(&k).call("files.write", json!({"path": PATH, "text": ORIGINAL})).await.unwrap();
    (k, serde_json::from_value(seed).unwrap())
}

fn revoke_before_placement(k: &Kernel, revoke: impl FnOnce(&Kernel) + Send + 'static) {
    let hook = k.ext::<BeforePlacement>().unwrap();
    *hook.0.lock().unwrap() = Some(Box::new(revoke));
}

fn assert_unchanged(k: &Kernel, original: &File) {
    let store = Store::new(k.clone());
    let ws = &original.workspace_id;
    let location = store.locate(ws, PATH).unwrap();
    assert_eq!(std::fs::read(&location.disk).unwrap(), ORIGINAL.as_bytes());
    let current = store.by_path(ws, &location.rel).unwrap().unwrap();
    assert_eq!(
        (current.id, current.version, current.sha256),
        (original.id.clone(), 1, original.sha256.clone())
    );
    let versions = store.versions(ws, &original.id).unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!((versions[0].version, &versions[0].sha256), (1, &original.sha256));

    let sha = hex::encode(Sha256::digest(REPLACEMENT));
    let blob = store.blob_path(&sha).unwrap();
    assert!(!blob.exists());
    for dir in [location.disk.parent().unwrap(), blob.parent().unwrap()] {
        assert!(
            std::fs::read_dir(dir)
                .unwrap()
                .all(|entry| { !entry.unwrap().file_name().to_string_lossy().starts_with(TEMP_PREFIX) })
        );
    }
}

#[tokio::test]
async fn approved_write_revoked_after_dispatch_leaves_the_file_and_history_unchanged() {
    let (k, original) = start(Autonomy::Suggest).await;
    let agent = testkit::agent(&k, "sample_agent");
    let owner = testkit::owner(&k);
    let err = agent.call("files.write", json!({"path": PATH, "text": REPLACEMENT})).await.unwrap_err();
    assert_eq!(err.code, Code::ApprovalRequired);
    let id = err.data.unwrap()["approval_id"].as_str().unwrap().to_owned();
    let request = k.db().read(|db| approval::get(db, &id)).unwrap();
    revoke_before_placement(&k, move |k| {
        k.db().write(|tx| {
            let dispatched: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM events WHERE workspace_id=? AND topic='approvals' AND entity_id=? AND kind=?)",
                params![request.workspace_id, request.id, TOOL_DISPATCHED],
                |row| row.get(0),
            )?;
            assert!(dispatched);
            tx.emit(NewEvent::new(&request.workspace_id, "approvals", TOOL_REVOKED_WHILE_RUNNING, &request.id, json!({})))?;
            Ok(())
        }).unwrap();
    });
    owner
        .call("approvals.answer", json!({"id": id, "approve": true, "seen": testkit::seen(&id)}))
        .await
        .unwrap();
    let saved = || k.db().read(|db| approval::get(db, &id)).unwrap();
    testkit::eventually("the revoked write settles", || saved().state != ApprovalState::Approved).await;
    let settled = saved();
    assert_eq!(settled.state, ApprovalState::Failed);
    let error: Error = serde_json::from_value(settled.result.unwrap()).unwrap();
    assert_eq!(error.code, Code::Denied);
    assert_eq!(error.message, DENIAL);
    assert_unchanged(&k, &original);
    k.shutdown().await;
}

#[tokio::test]
async fn directly_allowed_write_rechecks_its_grant_at_placement() {
    let (k, original) = start(Autonomy::Prepare).await;
    let agent = testkit::agent(&k, "sample_agent").with_write_check(|db| {
        if base::setting(db, WITHDRAWN)? == Some(json!(true)) {
            return Err(Error::new(Code::Denied, DENIAL));
        }
        Ok(())
    });
    revoke_before_placement(&k, |k| {
        k.db().write(|tx| base::set_setting(tx, WITHDRAWN, &json!(true))).unwrap()
    });
    let input = json!({"path": PATH, "text": REPLACEMENT, "expect_id": original.id, "expect_version": 1});
    let error = agent.call("files.write", input.clone()).await.unwrap_err();
    assert_eq!(error.code, Code::Denied);
    assert_eq!(error.message, DENIAL);
    assert_unchanged(&k, &original);

    k.db().write(|tx| base::set_setting(tx, WITHDRAWN, &json!(false))).unwrap();
    let written = agent.call("files.write", input).await.unwrap();
    assert_eq!(written["id"], original.id);
    assert_eq!(written["version"], 2);
    k.shutdown().await;
}
