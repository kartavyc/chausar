use super::*;
use chausar_kernel::{Clock, Home, mark};

#[tokio::test]
async fn restoring_a_copy_from_before_a_member_joined_cannot_reopen_their_invitation() {
    let (k, url, _) = engine().await;
    let c = testkit::owner(&k);
    let team = c.call("devices.team_create", team_request()).await.unwrap();
    let input = json!({"team_id":team["id"], "name":"Mina", "role":"member",
        "workspaces":[team["shared_id"],team["first_id"]]});
    let invite = c.call("devices.pair_start", input).await.unwrap();
    let code = invite["code"].as_str().unwrap();
    let root = k.home().root().to_path_buf();
    let backup = root.join("before.sqlite");
    k.db().backup_to(&backup).unwrap();
    let (status, reply) = pair(&url, code).await;
    assert_eq!(status, 200);
    let token = reply["ok"]["token"].as_str().unwrap();
    let (status, review) = call(&url, token, "devices.preview_leave_server", json!({})).await;
    assert_eq!(status, 200);
    let request = json!({"revision":review["ok"]["revision"]});
    assert_eq!(call(&url, token, "devices.leave_server", request).await.0, 200);
    mark::write(&k).unwrap();
    k.shutdown().await;
    assert!(k.db().close(std::time::Duration::from_secs(30)));
    for sidecar in ["chausar.sqlite-wal", "chausar.sqlite-shm"] {
        let _ = std::fs::remove_file(root.join(sidecar));
    }
    std::fs::copy(backup, root.join("chausar.sqlite")).unwrap();

    // The clock has not advanced, so the invitation's original expiry has
    // not been reached. Check actual redemption through the local server.
    let restored = testkit::open(
        Home::new(root),
        Clock::manual(testkit::START),
        vec![Box::new(ServerModule::default()), Box::new(Origin)],
    );
    assert!(restored.is_held(team["shared_id"].as_str().unwrap()));
    restored.start().await.unwrap();
    let (k, url, _) = serve_kernel(restored).await;
    assert_eq!(call(&url, token, "people.me", json!({})).await.0, 401);
    assert_eq!(pair(&url, code).await.0, 404);
    assert_eq!(testkit::owner(&k).call("devices.pairings", json!({})).await.unwrap(), json!([]));
    k.shutdown().await;
}
