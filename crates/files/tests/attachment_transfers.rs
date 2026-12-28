//! Exercise the HTTP endpoint in process. Even the declared oversize requests
//! carry tiny bodies, and the streaming fixture reuses one chunk at a time.
use axum::body::{Body, Bytes, to_bytes};
use axum::http::{Request, StatusCode, header};
use chausar_files::{FileRoutes, FilesModule, Store};
use chausar_kernel::{Clock, Kernel, testkit};
use chausar_server::{Routes, ServerModule};
use futures::{StreamExt, stream};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::PathBuf;
use tokio::sync::oneshot;
use tower::ServiceExt;

fn post(k: &Kernel, target: &str) -> axum::http::request::Builder {
    Request::post(format!("/files?ws={}&path={target}", testkit::first_workspace(k)))
        .header(header::AUTHORIZATION, format!("Bearer {}", chausar_server::owner_token(k).unwrap()))
}

async fn send(k: &Kernel, request: Request<Body>) -> (StatusCode, Value) {
    let response = FileRoutes.routes(k).oneshot(request).await.unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 16_384).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

fn staged(k: &Kernel) -> Option<PathBuf> {
    fs::read_dir(k.home().dir("tmp").unwrap())
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with(".chausar-up-"))
        .map(|entry| entry.path())
}

#[tokio::test]
async fn streamed_bytes_match_the_manifest_and_receipt_after_restart_but_damaged_history_is_refused() {
    let home = testkit::temp_home();
    let open = || {
        testkit::open(
            home.clone(),
            Clock::manual(testkit::START),
            vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())],
        )
    };
    let k = open();
    k.start().await.unwrap();
    let block = Bytes::from(vec![71; 8192]);
    let chunks = || {
        stream::iter((0..65).map({
            let block = block.clone();
            move |_| Ok::<_, std::io::Error>(block.clone())
        }))
    };
    let mut hash = Sha256::new();
    for _ in 0..65 {
        hash.update(&block);
    }
    let digest = hex::encode(hash.finalize());
    let target = format!(
        "Attachments/stream.bin&expect_version=0&upload_id={}&expected_sha256={digest}",
        uuid::Uuid::new_v4()
    );
    let (resume, paused) = oneshot::channel::<()>();
    let stream = chunks().chain(stream::once(async move {
        paused.await.unwrap();
        Ok(Bytes::new())
    }));
    let request = post(&k, &target).body(Body::from_stream(stream)).unwrap();
    let worker = k.clone();
    let pending = tokio::spawn(async move { send(&worker, request).await });
    testkit::eventually("first chunks reach disk before EOF", || {
        staged(&k).and_then(|p| fs::metadata(p).ok()).is_some_and(|m| m.len() > 256 * 1024)
    })
    .await;
    let ws = testkit::first_workspace(&k);
    assert_eq!(Store::new(k.clone()).usage(&ws).unwrap().files, 0);
    resume.send(()).unwrap();
    let (status, manifest) = pending.await.unwrap();
    assert_eq!(status, StatusCode::OK, "{manifest}");
    let file = &manifest["ok"][0];
    assert_eq!(file["size"], 65 * 8192);
    assert_eq!(file["sha256"], digest);
    assert_eq!(file["version"], 1);
    assert_eq!(file["path"], "Attachments/stream.bin");
    assert!(staged(&k).is_none());
    k.shutdown().await;
    drop(k);

    let k = open();
    k.start().await.unwrap();
    let retry = || post(&k, &target).body(Body::from_stream(chunks())).unwrap();
    let (status, repeated) = send(&k, retry()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(manifest, repeated);
    let store = Store::new(k.clone());
    let revisions = store.versions(&ws, file["id"].as_str().unwrap()).unwrap();
    assert_eq!(revisions.len(), 1);
    assert_eq!(revisions[0].sha256, digest);
    let blob = store.blob_path(&digest).unwrap();
    assert_eq!(chausar_files::store::hash_file(&blob).unwrap(), (digest, 65 * 8192));
    // Same size, different bytes. Neither a retry nor a new name may reuse this blob.
    fs::write(&blob, vec![72; 65 * 8192]).unwrap();
    assert_eq!(send(&k, retry()).await.0, StatusCode::CONFLICT);
    let new = post(&k, "Attachments/new.bin&expect_version=0").body(Body::from_stream(chunks())).unwrap();
    assert_eq!(send(&k, new).await.0, StatusCode::CONFLICT);
    assert_eq!(store.usage(&ws).unwrap().files, 1);
    assert!(staged(&k).is_none());
    k.shutdown().await;
}

#[tokio::test]
async fn rejected_lengths_digests_paths_and_chunked_overflow_leave_no_file_or_receipt() {
    let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())]).await;
    let ws = testkit::first_workspace(&k);
    let store = Store::new(k.clone());
    let target = format!("Attachments/check.bin&expect_version=0&upload_id={}", uuid::Uuid::new_v4());
    let bad_digest = format!("{target}&expected_sha256={}", "0".repeat(64));
    for request in [
        post(&k, &target).header(header::CONTENT_LENGTH, 100 * 1024 * 1024 + 1).body(Body::from("tiny")),
        post(&k, &target).header(header::CONTENT_LENGTH, 6).body(Body::from("tiny")),
        post(&k, &bad_digest).body(Body::from("tiny")),
        post(&k, &target).body(Body::empty()),
        post(&k, "Attachments/../escape").body(Body::from("tiny")),
    ] {
        let (status, error) = send(&k, request.unwrap()).await;
        assert!(!status.is_success(), "{error}");
        assert!(staged(&k).is_none());
    }
    // A tiny synthetic quota exercises the same per-chunk counter without a huge fixture.
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO file_quotas(workspace_id,bytes,updated_at) VALUES(?,6,0)", [&ws])?;
            Ok(())
        })
        .unwrap();
    let chunks = stream::iter([Ok::<_, std::io::Error>("four"), Ok("more")]);
    let raw = post(&k, &target).body(Body::from_stream(chunks)).unwrap();
    assert_eq!(send(&k, raw).await.1["error"]["code"], "budget_exceeded");
    assert!(staged(&k).is_none());
    assert_eq!(store.usage(&ws).unwrap().files, 0);
    let valid = post(&k, &target).body(Body::from("abcdef")).unwrap();
    assert_eq!(send(&k, valid).await.0, StatusCode::OK);
    assert_eq!(store.usage(&ws).unwrap().stored_bytes, 6);
    k.shutdown().await;
}

#[tokio::test]
async fn incomplete_or_over_budget_multipart_does_not_publish_the_first_part() {
    let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())]).await;
    let ws = testkit::first_workspace(&k);
    let store = Store::new(k.clone());
    k.db()
        .write(|tx| {
            tx.execute("INSERT INTO file_quotas(workspace_id,bytes,updated_at) VALUES(?,6,0)", [&ws])?;
            Ok(())
        })
        .unwrap();
    let part = |name: &str| {
        format!("--x\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n")
    };
    let prefix = format!("{}abc\r\n{}", part("a.txt"), part("b.txt"));
    for end in ["cut", "over\r\n--x--\r\n", "xyz\r\n--x--\r\n"] {
        let request = post(&k, "Attachments")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=x")
            .body(Body::from(format!("{prefix}{end}")))
            .unwrap();
        let (status, result) = send(&k, request).await;
        let valid = end.starts_with("xyz");
        assert_eq!(status.is_success(), valid, "{result}");
        assert_eq!(store.usage(&ws).unwrap().files, if valid { 2 } else { 0 });
        assert!(staged(&k).is_none());
    }
    k.shutdown().await;
}

#[cfg(unix)]
#[tokio::test]
async fn interrupted_upload_cleanup_retries_only_the_original_temporary_file() {
    let home = testkit::temp_home();
    let clock = Clock::manual(testkit::START);
    let open = || {
        testkit::open(
            home.clone(),
            clock.clone(),
            vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())],
        )
    };
    let k = open();
    let spool = k.home().dir("tmp").unwrap();
    let held = home.root().join("held");
    let mut paths = Vec::new();
    for _ in 0..2 {
        let chunks = stream::iter([Ok::<_, std::io::Error>("incomplete")]).chain(stream::pending());
        let request = post(&k, "Attachments/partial.bin").body(Body::from_stream(chunks)).unwrap();
        let worker = k.clone();
        let pending = tokio::spawn(async move { send(&worker, request).await });
        testkit::eventually("partial file written", || {
            fs::read_dir(&spool).unwrap().flatten().any(|entry| {
                let path = entry.path();
                if !paths.contains(&path)
                    && entry.file_name().to_string_lossy().starts_with(".chausar-up-")
                    && entry.metadata().is_ok_and(|m| m.len() == 10)
                {
                    paths.push(path);
                    true
                } else {
                    false
                }
            })
        })
        .await;
        fs::rename(&spool, &held).unwrap();
        std::os::unix::fs::symlink(&held, &spool).unwrap();
        pending.abort();
        assert!(pending.await.unwrap_err().is_cancelled());
        fs::remove_file(&spool).unwrap();
        fs::rename(&held, &spool).unwrap();
    }
    assert!(paths.iter().all(|p| p.exists()));
    // Hold the old node open under another name so its number cannot be reused.
    fs::rename(&paths[1], home.root().join("moved")).unwrap();
    fs::write(&paths[1], b"new writer").unwrap();
    k.shutdown().await;
    drop(k);
    let k = open();
    k.start().await.unwrap();
    testkit::eventually("both failed unlinks are settled", || {
        k.db()
            .read(|db| {
                Ok(db.query_row(
                    "SELECT count(*) FROM jobs WHERE kind='files.cleanup' AND state='done'",
                    [],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .unwrap()
            == 2
    })
    .await;
    assert!(!paths[0].exists());
    assert_eq!(fs::read(&paths[1]).unwrap(), b"new writer");
    assert_eq!(fs::read(home.root().join("moved")).unwrap(), b"incomplete");
    k.shutdown().await;
}
