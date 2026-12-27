//! Chat drafts and sharing meet at the file upload boundary.
use chausar_files::{FileRoutes, FilesModule, Store};
use chausar_kernel::{Actor, Kernel, Role, testkit};
use chausar_server::{Routes, ServerModule};
use serde_json::json;
use sha2::{Digest, Sha256};

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())]).await
}

fn member(k: &Kernel, ws: &str) -> String {
    let token = format!("cd_{}", uuid::Uuid::new_v4().simple());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
            VALUES('dev_one','One','member',?,0,?)",
                [chausar_server::devices::hash(&token), json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    token
}

#[tokio::test]
async fn audience_uses_current_grants_and_never_reveals_another_workspace() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let hidden =
        owner.call("workspaces.create", json!({"kind":"personal","name":"Hidden notebook"})).await.unwrap();
    member(&k, &ws);
    let actor = Actor::Person { device_id: "dev_one".into(), role: Role::Member };
    let c = k.ctx(actor.clone(), Some(&ws));
    let list = || c.call("people.audiences", json!({}));
    assert!(k.ctx(actor, hidden["id"].as_str()).call("people.audiences", json!({})).await.is_err());
    assert!(testkit::agent(&k, "agent_out").call("people.audiences", json!({})).await.is_err());
    owner
        .call("devices.pair_start", json!({"name":"Other", "role":"viewer","workspaces":[hidden["id"]]}))
        .await
        .unwrap();
    let own = json!([{"workspace_id":ws,"other_devices":0,"pending_invite":false}]);
    assert_eq!(list().await.unwrap(), own);
    let all = owner.call("people.audiences", json!({})).await.unwrap();
    assert!(
        all.as_array()
            .unwrap()
            .contains(&json!({"workspace_id":ws,"other_devices":1,"pending_invite":false}))
    );
    assert!(
        all.as_array()
            .unwrap()
            .contains(&json!({"workspace_id":hidden["id"],"other_devices":0,"pending_invite":true}))
    );
    for role in ["owner", "viewer", "member"] {
        owner.call("devices.pair_start", json!({"role":role,"every":true,"minutes":1})).await.unwrap();
        assert_eq!(
            list().await.unwrap(),
            json!([{"workspace_id":ws,"other_devices":0,"pending_invite":true}])
        );
        k.clock().advance(2 * chausar_kernel::MINUTE);
        assert_eq!(list().await.unwrap(), own);
    }
    k.db().write(|tx| {
        tx.execute("INSERT INTO devices(id,name,role,token_hash,created_at,workspaces)
        VALUES('old','Old device','viewer','a',0,NULL),('all','All','member','b',0,'*'),('admin','Owner','owner','c',0,NULL)",[])?;
        Ok(())
    }).unwrap();
    assert_eq!(list().await.unwrap(), json!([{"workspace_id":ws,"other_devices":2,"pending_invite":false}]));
    owner.call("devices.revoke", json!({"id":"dev_one"})).await.unwrap();
    assert!(list().await.is_err());
    k.shutdown().await;
}

#[tokio::test]
async fn a_grant_change_during_upload_does_not_publish_a_draft_or_a_revoked_members_file() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = FileRoutes.routes(&k);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let token = chausar_server::owner_token(&k).unwrap();
    let upload = |name: &str, draft: bool| {
        http.post(format!(
            "http://{addr}/files?ws={ws}&path=Attachments/{name}.txt&expect_version=0&owner_draft={draft}"
        ))
    };
    let owner = testkit::owner(&k);
    assert!(
        upload("durable", true).bearer_auth(&token).body("owner").send().await.unwrap().status().is_success()
    );
    for draft in [true, false] {
        let body = if draft { "unposted owner copy" } else { "former member copy" };
        let auth = if draft { token.clone() } else { member(&k, &ws) };
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let stream = futures::stream::once(async move {
            rx.await.unwrap();
            Ok::<_, std::io::Error>(body)
        });
        let pending = upload("held", draft).bearer_auth(auth).body(reqwest::Body::wrap_stream(stream));
        let req = tokio::spawn(pending.send());
        let spool = k.home().dir("tmp").unwrap();
        testkit::eventually("upload admitted before changing permissions", || {
            std::fs::read_dir(&spool)
                .unwrap()
                .flatten()
                .any(|e| e.file_name().to_string_lossy().starts_with(".chausar-up-"))
        })
        .await;
        if draft {
            owner.call("devices.pair_start", json!({"role":"viewer","workspaces":[ws]})).await.unwrap();
        } else {
            owner.call("devices.revoke", json!({"id":"dev_one"})).await.unwrap();
        }
        tx.send(()).unwrap();
        assert_eq!(req.await.unwrap().unwrap().status(), if draft { 403 } else { 404 });
        let store = Store::new(k.clone());
        assert!(!store.ws_dir(&ws).unwrap().join("Attachments/held.txt").exists());
        assert!(!store.blob_path(&hex::encode(Sha256::digest(body))).unwrap().exists());
    }
    assert!(
        upload("shared", false)
            .bearer_auth(&token)
            .body("approved")
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    server.abort();
    k.shutdown().await;
}

#[tokio::test]
async fn draft_path_imports_require_the_local_owner_and_no_outstanding_access() {
    let k = kernel().await;
    let owner = testkit::owner(&k);
    let ws = testkit::first_workspace(&k);
    let dir = std::env::temp_dir().join(format!("chausar-drop-audience-{}", uuid::Uuid::new_v4().simple()));
    std::fs::create_dir(&dir).unwrap();
    let note = dir.join("menu.txt");
    std::fs::write(&note, "test menu").unwrap();
    let input = |p: &std::path::Path| json!({"disk_path":p, "into":"Attachments","owner_draft":true});
    assert!(testkit::owner(&k).with_paired(true).call("files.bring_in", input(&note)).await.is_err());
    assert!(owner.call("files.bring_in", input(&k.home().root().join("chausar.sqlite"))).await.is_err());
    #[cfg(unix)]
    {
        let link = dir.join("menu-link");
        std::os::unix::fs::symlink(&note, &link).unwrap();
        assert!(owner.call("files.bring_in", input(&link)).await.is_err());
    }
    assert_eq!(
        owner.call("files.bring_in", input(&note)).await.unwrap()["file"]["path"],
        "Attachments/menu.txt"
    );
    owner.call("devices.pair_start", json!({"role":"member","workspaces":[ws]})).await.unwrap();
    assert!(owner.call("files.bring_in", input(&note)).await.is_err());
    assert!(!Store::new(k.clone()).ws_dir(&ws).unwrap().join("Attachments/menu 2.txt").exists());
    assert!(note.exists());
    std::fs::remove_dir_all(dir).unwrap();
    k.shutdown().await;
}

#[tokio::test]
async fn lost_upload_receipts_recover_one_original_file_for_the_same_workspace_and_device() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let other = owner.call("workspaces.create", json!({"kind":"personal","name":"Other"})).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = FileRoutes.routes(&k);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let token = chausar_server::owner_token(&k).unwrap();
    let nonce = uuid::Uuid::new_v4();
    let upload = |space: &str, name: &str, bearer: &str| {
        http.post(format!(
            "http://{addr}/files?ws={space}&path=Attachments/{name}.bin&expect_version=0&upload_id={nonce}"
        ))
        .bearer_auth(bearer)
    };
    // This is deliberately larger than the native drag-and-drop bridge's 32 MiB limit.
    let body = || {
        reqwest::Body::wrap_stream(futures::stream::iter(
            (0..33).map(|_| Ok::<_, std::io::Error>(vec![3u8; 1 << 20])),
        ))
    };
    let retry = || upload(&ws, "sample", &token).body(body()).send();
    let (one, two) = tokio::join!(retry(), retry());
    let first = one.unwrap().error_for_status().unwrap().json::<serde_json::Value>().await.unwrap();
    let repeat = two.unwrap().error_for_status().unwrap().json::<serde_json::Value>().await.unwrap();
    assert_eq!(first["ok"][0]["size"], 33 << 20);
    assert_eq!(first, repeat);
    assert!(!first.to_string().contains("upload_key"));
    assert!(!upload(&ws, "sample", &token).body("changed").send().await.unwrap().status().is_success());
    assert!(!upload(&ws, "different", &token).body("different").send().await.unwrap().status().is_success());
    assert_eq!(
        k.db()
            .read(|db| Ok(db
                .query_row("SELECT count(*) FROM files WHERE workspace_id=?", [&ws], |r| r
                    .get::<_, i64>(0))?))
            .unwrap(),
        1
    );
    let second = upload(other["id"].as_str().unwrap(), "sample", &token)
        .body("different")
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_ne!(first["ok"][0]["id"], second["ok"][0]["id"]);
    let other_device = member(&k, &ws);
    assert!(
        upload(&ws, "different", &other_device).body("different").send().await.unwrap().status().is_success()
    );
    assert_eq!(
        upload(&ws, "sample", &token)
            .query(&[("owner_draft", true)])
            .body("changed")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    server.abort();
    k.shutdown().await;
}

#[tokio::test]
async fn a_partial_upload_leaves_no_temporary_bytes() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = FileRoutes.routes(&k);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let http = reqwest::Client::new();
    let token = chausar_server::owner_token(&k).unwrap();
    let spool = k.home().dir("tmp").unwrap();
    let pending = || {
        std::fs::read_dir(&spool)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with(".chausar-up-"))
    };
    for multipart in [false, true] {
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let stream = futures::stream::unfold((false, rx), |(sent, rx)| async move {
            if sent {
                let _ = rx.await;
                return None;
            }
            Some((
                Ok::<_, std::io::Error>(
                    "--test\r\nContent-Disposition: form-data; name=\"file\"; filename=\"test.txt\"\r\n\r\ncut short",
                ),
                (true, rx),
            ))
        });
        let req = http
            .post(format!("http://{addr}/files?ws={ws}&path=Attachments/test.txt"))
            .bearer_auth(&token)
            .header(
                "Content-Type",
                if multipart { "multipart/form-data; boundary=test" } else { "text/plain" },
            )
            .body(reqwest::Body::wrap_stream(stream));
        let task = tokio::spawn(req.send());
        testkit::eventually("staged bytes", pending).await;
        if multipart {
            tx.send(()).unwrap();
            assert!(!task.await.unwrap().unwrap().status().is_success());
        } else {
            task.abort();
            let _ = task.await;
        }
        testkit::eventually("removed interrupted upload", || !pending()).await;
    }
    server.abort();
    k.shutdown().await;
}
