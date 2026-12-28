use super::*;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};
use tokio::{sync::Notify, time::timeout};

const DEADLINE: Duration = Duration::from_secs(10);
static GATES: Mutex<Vec<(String, Arc<WaitPoint>)>> = Mutex::new(Vec::new());

#[derive(Default)]
struct WaitPoint {
    calls: AtomicUsize,
    arrived: Notify,
    opened: Mutex<bool>,
    resume: Condvar,
}

struct Gate {
    key: String,
    point: Arc<WaitPoint>,
}

impl Gate {
    fn pause(key: &str) -> Self {
        let key = key.to_owned();
        let point = Arc::<WaitPoint>::default();
        GATES.lock().unwrap().push((key.clone(), point.clone()));
        Self { key, point }
    }

    async fn arrived(&self) {
        timeout(DEADLINE, self.point.arrived.notified()).await.unwrap();
    }

    fn calls(&self) -> usize {
        self.point.calls.load(Relaxed)
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        GATES.lock().unwrap().retain(|(key, _)| key != &self.key);
        *self.point.opened.lock().unwrap() = true;
        self.point.resume.notify_all();
    }
}

pub(in crate::conversation::folders) fn wait_at(key: &str) {
    let point = GATES.lock().unwrap().iter().find(|(k, _)| k == key).map(|(_, p)| p.clone());
    if let Some(point) = point {
        point.calls.fetch_add(1, Relaxed);
        point.arrived.notify_one();
        let _opened = point.resume.wait_timeout_while(point.opened.lock().unwrap(), DEADLINE, |open| !*open);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn offline_roots_are_reported_and_can_be_removed_without_probing_them_again() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, _, _) = team(&owner).await;
    let projects = Projects::new();
    let offline = projects.dir("offline");
    let healthy = projects.dir("healthy");
    let read = json!({"id":id});
    let before = call(&owner, GET, read.clone()).await;
    let add = reviewed_edit(&owner, &id, &before["revision"], json!([offline, healthy])).await;
    let saved = call(&owner, SET, add).await;

    let offline_gate = Gate::pause(offline.to_str().unwrap());
    let listing = tokio::spawn({
        let owner = owner.clone();
        async move { call(&owner, GET, read).await }
    });
    offline_gate.arrived().await;
    let listed = timeout(DEADLINE, listing).await.unwrap().unwrap();
    assert_eq!(listed["folders"][0]["available"], false);
    assert_eq!(listed["folders"][1]["available"], true);
    assert_ne!(listed["revision"], saved["revision"]);

    // A review from before the mount blocked still applies to the healthy folder.
    let remove_offline = reviewed_edit(&owner, &id, &saved["revision"], json!([healthy])).await;
    let kept = call(&owner, SET, remove_offline).await;
    assert_eq!(kept["folders"], json!([saved["folders"][1]]));
    assert_eq!(offline_gate.calls(), 1);

    // Clearing needs only the saved generation, even if every remaining mount would block.
    let healthy_gate = Gate::pause(healthy.to_str().unwrap());
    let clear = edit(&id, &kept["revision"], json!([]));
    assert_eq!(call(&owner, SET, clear.clone()).await["folders"], json!([]));
    assert_eq!(healthy_gate.calls(), 0);
    assert_eq!(owner.call(SET, clear).await.unwrap_err().code, Code::Conflict);

    drop(healthy_gate);
    drop(offline_gate);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_validated_save_cannot_restore_folders_after_a_concurrent_revoke() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, a, _) = team(&owner).await;
    let projects = Projects::new();
    let saved_path = projects.dir("original");
    let added = projects.dir("added");
    let before = call(&owner, GET, json!({"id":id})).await;
    let add = reviewed_edit(&owner, &id, &before["revision"], json!([saved_path])).await;
    let saved = call(&owner, SET, add).await;
    let pending = reviewed_edit(&owner, &id, &saved["revision"], json!([saved_path, added])).await;

    // An unrelated write can complete while the save is still resolving the retained directory.
    let disk = Gate::pause(saved_path.to_str().unwrap());
    let checking = tokio::spawn({
        let owner = owner.clone();
        async move { call(&owner, SET, pending).await }
    });
    disk.arrived().await;
    timeout(DEADLINE, call(&owner, "agents.update", json!({"id":a,"name":"Mira updated"}))).await.unwrap();
    drop(disk);
    let saved = timeout(DEADLINE, checking).await.unwrap().unwrap();
    let pending = reviewed_edit(&owner, &id, &saved["revision"], json!([saved_path, added])).await;

    // Pause after a successful disk check so a timeout cannot explain the conflict.
    let committing = Gate::pause(id.as_str().unwrap());
    let save = tokio::spawn({
        let owner = owner.clone();
        async move { owner.call(SET, pending).await }
    });
    committing.arrived().await;

    let clear = edit(&id, &saved["revision"], json!([]));
    let revoked = timeout(DEADLINE, call(&owner, SET, clear)).await.unwrap();
    assert_eq!(revoked["folders"], json!([]));
    drop(committing);

    let error = timeout(DEADLINE, save).await.unwrap().unwrap().unwrap_err();
    assert_eq!(error.code, Code::Conflict);
    assert_eq!(call(&owner, GET, json!({"id":id})).await, revoked);
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_added_after_validation_prevents_the_save() {
    let k = testkit::kernel(modules()).await;
    let owner = testkit::owner(&k);
    let (id, _, _) = team(&owner).await;
    let projects = Projects::new();
    let path = projects.dir("project");
    let linked = projects.dir("project/linked");
    let before = call(&owner, GET, json!({"id":id})).await;
    let pending = reviewed_edit(&owner, &id, &before["revision"], json!([path])).await;

    let committing = Gate::pause(id.as_str().unwrap());
    let save = tokio::spawn({
        let owner = owner.clone();
        async move { owner.call(SET, pending).await }
    });
    committing.arrived().await;
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO file_links VALUES('another-workspace','fixture',?,0)",
                [linked.to_str().unwrap()],
            )?;
            Ok(())
        })
        .unwrap();
    drop(committing);

    assert_eq!(timeout(DEADLINE, save).await.unwrap().unwrap().unwrap_err().code, Code::Conflict);
    assert_eq!(call(&owner, GET, json!({"id":id})).await, before);
    k.shutdown().await;
}
