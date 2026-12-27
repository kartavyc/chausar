use super::*;

fn reviewed(id: &str, review: &Value, action: &str) -> Value {
    json!({"id": id, "review_id": review["review_id"], "action": action})
}

async fn write_note(owner: &chausar_kernel::Ctx, agent: &str, text: &str, key: &str) {
    owner.call(WRITE, json!({"file":path(agent,"own","note.txt"),"text":text,"key":key})).await.unwrap();
}

async fn wait_recovery_error(k: &Kernel, id: &str, message: &str) {
    let ws = testkit::first_workspace(k);
    testkit::eventually("recovery waits for the provider", || {
        k.db()
            .read(|db| {
                Ok(get(db, &ws, id)?.error.as_deref().is_some_and(|error| error.contains(message))
                    && db
                        .prepare("SELECT 1 FROM jobs WHERE state='waiting' AND wait_for=?")?
                        .exists([format!("computer_machine:{id}")])?)
            })
            .unwrap()
    })
    .await;
}

#[tokio::test]
async fn repair_restarts_only_the_reviewed_computer_on_the_same_disk() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let id = assign(&k, A, "private").await;
    let other = assign(&k, B, "private").await;
    ready(&k, &id, A).await;
    ready(&k, &other, B).await;
    write_note(&owner, A, "original", "original").await;
    write_note(&owner, B, "separate", "separate").await;
    let before = {
        let disks = remote.disks.lock().unwrap();
        (disks[&id].generation, disks[&id].disk_incarnation, disks[&other].generation)
    };
    let review = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    assert_eq!(review["can_repair"], true);
    assert_eq!(
        owner.call(RECOVER, reviewed(&other, &review, "repair")).await.unwrap_err().code,
        Code::Conflict
    );
    let another_ws = k.ctx(Actor::Owner, Some("ws_remote_other"));
    assert_eq!(another_ws.call(REVIEW, json!({"id":id})).await.unwrap_err().code, Code::NotFound);

    owner.call(RECOVER, reviewed(&id, &review, "repair")).await.unwrap();
    wait_for(&k, &id, State::Running).await;
    wait_for_layout(&k, &id, A).await;
    assert!(owner.call(RECOVER, reviewed(&id, &review, "repair")).await.is_err());
    assert_eq!(owner.call(READ, path(A, "own", "note.txt")).await.unwrap()["text"], "original");
    assert_eq!(owner.call(READ, path(B, "own", "note.txt")).await.unwrap()["text"], "separate");
    {
        let disks = remote.disks.lock().unwrap();
        assert_eq!(disks[&id].generation, before.0 + 1);
        assert_eq!(disks[&id].disk_incarnation, before.1);
        assert_eq!(disks[&other].generation, before.2);
    }
    assert_eq!(*remote.recovery_attempts.lock().unwrap(), [(id, RecoveryAction::Repair)]);
    k.shutdown().await;
}

#[tokio::test]
async fn restore_rejects_a_new_snapshot_and_recovers_a_lost_reply_once() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let id = assign(&k, A, "private").await;
    ready(&k, &id, A).await;
    write_note(&owner, A, "old", "old").await;
    remote.disks.lock().unwrap().get_mut(&id).unwrap().save("saved-old", k.now());
    let existing = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    assert_eq!(existing["snapshot_saved_at"], k.now());
    assert_eq!(
        owner.call(RECOVER, reviewed(&id, &existing, "restore")).await.unwrap_err().code,
        Code::Conflict
    );
    write_note(&owner, A, "new", "new").await;
    let new_files = {
        let mut disks = remote.disks.lock().unwrap();
        let disk = disks.get_mut(&id).unwrap();
        let files = disk.files.clone();
        disk.lose_disk();
        files
    };
    let old_review = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    remote.disks.lock().unwrap().get_mut(&id).unwrap().snapshot =
        Some((Snapshot { id: "saved-new".into(), saved_at: k.now() + 1 }, new_files));
    assert_eq!(
        owner.call(RECOVER, reviewed(&id, &old_review, "restore")).await.unwrap_err().code,
        Code::Conflict
    );
    assert!(remote.recovery_attempts.lock().unwrap().is_empty());

    *remote.lose_recovery_reply.lock().unwrap() = true;
    let review = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    assert_eq!(review["snapshot_saved_at"], k.now() + 1);
    owner.call(RECOVER, reviewed(&id, &review, "restore")).await.unwrap();
    wait_recovery_error(&k, &id, "has not confirmed").await;
    k.clock().advance(MINUTE);
    wait_for(&k, &id, State::Stopped).await;
    assert_eq!(*remote.recovery_attempts.lock().unwrap(), [(id.clone(), RecoveryAction::Restore)]);
    assert!(!remote.disks.lock().unwrap()[&id].running);
    ready(&k, &id, A).await;
    assert_eq!(owner.call(READ, path(A, "own", "note.txt")).await.unwrap()["text"], "new");
    k.shutdown().await;
}

#[tokio::test]
async fn restore_cannot_overwrite_a_disk_that_reappears_at_dispatch() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let id = assign(&k, A, "private").await;
    ready(&k, &id, A).await;
    {
        let mut disks = remote.disks.lock().unwrap();
        let disk = disks.get_mut(&id).unwrap();
        disk.save("saved", k.now());
        disk.lose_disk();
    }
    let review = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    *remote.disk_reappears_on_recover.lock().unwrap() = true;
    owner.call(RECOVER, reviewed(&id, &review, "restore")).await.unwrap();
    wait_recovery_error(&k, &id, "changed since the review").await;
    owner.call(STOP, json!({"id":id})).await.unwrap();
    wait_for(&k, &id, State::Stopped).await;
    assert_eq!(*remote.recovery_attempts.lock().unwrap(), [(id.clone(), RecoveryAction::Restore)]);
    ready(&k, &id, A).await;
    assert_eq!(owner.call(READ, path(A, "own", "existing.txt")).await.unwrap()["text"], "existing");
    k.shutdown().await;
}

#[tokio::test]
async fn recovery_refuses_expired_reviews_and_unavailable_or_wrong_provider_identity() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let id = assign(&k, A, "private").await;
    ready(&k, &id, A).await;
    let review = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    k.clock().advance(5 * MINUTE);
    assert_eq!(owner.call(RECOVER, reviewed(&id, &review, "repair")).await.unwrap_err().code, Code::Conflict);
    *remote.disable_recovery.lock().unwrap() = true;
    let unsupported = owner.call(REVIEW, json!({"id":id})).await.unwrap_err();
    assert_eq!(unsupported.code, Code::Unavailable);
    assert!(unsupported.message.contains("does not support recovery"));
    *remote.disable_recovery.lock().unwrap() = false;
    *remote.return_wrong_target.lock().unwrap() = true;
    assert_eq!(owner.call(REVIEW, json!({"id":id})).await.unwrap_err().code, Code::Unavailable);
    assert!(remote.recovery_attempts.lock().unwrap().is_empty());
    k.shutdown().await;
}

#[tokio::test]
async fn repair_reviews_are_bound_to_membership_and_the_original_disk_incarnation() {
    let remote = Arc::new(Remote::default());
    let k = fixture(Some(remote.clone()), Autonomy::Autonomous).await;
    let owner = testkit::owner(&k);
    let id = assign(&k, A, "shared").await;
    assert_eq!(id, assign(&k, B, "shared").await);
    ready(&k, &id, A).await;
    let review = owner.call(REVIEW, json!({"id":id})).await.unwrap();

    owner.call(ASSIGN, json!({"agent_id":B,"scope":null})).await.unwrap();
    assert_eq!(id, assign(&k, B, "shared").await);
    assert_eq!(owner.call(RECOVER, reviewed(&id, &review, "repair")).await.unwrap_err().code, Code::Conflict);

    let review = owner.call(REVIEW, json!({"id":id})).await.unwrap();
    remote.disks.lock().unwrap().get_mut(&id).unwrap().disk_incarnation += 1;
    assert_eq!(owner.call(RECOVER, reviewed(&id, &review, "repair")).await.unwrap_err().code, Code::Conflict);
    assert!(remote.recovery_attempts.lock().unwrap().is_empty());
    k.shutdown().await;
}
