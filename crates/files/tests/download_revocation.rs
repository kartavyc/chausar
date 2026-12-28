use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use chausar_files::http::{Served, Source, Sources};
use chausar_files::{FileRoutes, FilesModule, Store};
use chausar_kernel::{Actor, Error, Kernel, Result, Role, testkit};
use chausar_server::{Routes, ServerModule, devices::Sessions};
use futures::StreamExt;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use tokio::sync::Notify;
use tower::ServiceExt;

fn paired(k: &Kernel, id: &str, ws: &str, role: &str) -> String {
    let bearer = format!("cd_{}", uuid::Uuid::new_v4().simple());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?3,0,?4)",
                [id, role, &chausar_server::devices::hash(&bearer), &json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    bearer
}

async fn get(app: &Router, uri: &str, bearer: Option<&str>, range: Option<&str>) -> Response {
    let mut request = Request::builder().uri(uri);
    if let Some(bearer) = bearer {
        request = request.header(header::AUTHORIZATION, format!("Bearer {bearer}"));
    }
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap()
}

async fn attachment() -> (Kernel, Router, String, String, String, String) {
    let k = testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())]).await;
    let ws = testkit::first_workspace(&k);
    let contents = "Synthetic attachment chunk data.\n".repeat(32_768);
    let file = testkit::owner(&k)
        .call("files.write", json!({"path":"Attachments/sample.txt", "text":contents}))
        .await
        .unwrap();
    let id = file["id"].as_str().unwrap().to_owned();
    let uri = format!("/files/{id}?ws={ws}&v={}&download=1", file["version"]);
    let app = FileRoutes.routes(&k);
    (k, app, ws, id, uri, contents)
}

#[tokio::test]
async fn attachment_streams_stop_when_device_or_workspace_access_is_revoked() {
    let (k, app, ws, id, uri, contents) = attachment().await;
    let sessions = k.ext::<Sessions>().unwrap();
    let owner = testkit::owner(&k);
    let other = owner.call("workspaces.create", json!({"kind":"personal", "name":"Other"})).await.unwrap();
    let allowed = paired(&k, "still_allowed", &ws, "member");
    let owner_token = chausar_server::owner_token(&k).unwrap();

    for (device, operation, denied) in [
        ("removed_device", "devices.revoke", StatusCode::UNAUTHORIZED),
        ("removed_grant", "devices.set_workspaces", StatusCode::NOT_FOUND),
        ("limited_agents", "devices.set_agents", StatusCode::NOT_FOUND),
    ] {
        let bearer = paired(&k, device, &ws, "member");
        let link = k
            .ctx(Actor::Person { device_id: device.into(), role: Role::Member }, Some(&ws))
            .with_device(Some(device), true)
            .call("files.link", json!({"id":id, "download":true}))
            .await
            .unwrap();
        let link = link["url"].as_str().unwrap();

        // Poll the router bodies directly so no socket or client buffer can prefetch private bytes.
        let mut streams = Vec::new();
        for (path, auth) in [(&*uri, Some(bearer.as_str())), (link, None)] {
            let response = get(&app, path, auth, None).await;
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[header::CACHE_CONTROL], "private, no-store");
            let mut stream = response.into_body().into_data_stream();
            let chunk = stream.next().await.unwrap().unwrap();
            assert!(!chunk.is_empty() && chunk.len() < contents.len());
            assert_eq!(chunk.as_ref(), &contents.as_bytes()[..chunk.len()]);
            streams.push((stream, chunk.len()));
        }
        assert_eq!(sessions.count(device), 2);
        let input = match operation {
            "devices.revoke" => json!({"id":device}),
            "devices.set_workspaces" => json!({"id":device, "workspaces":[other["id"]]}),
            _ => json!({"id":device, "workspace_id":ws, "agents":{}}),
        };
        owner.call(operation, input).await.unwrap();

        for (mut stream, offset) in streams {
            assert!(matches!(stream.next().await, Some(Err(_))), "bytes after revocation at {offset}");
            assert!(stream.next().await.is_none());
        }
        assert_eq!(sessions.count(device), 0);
        assert_eq!(get(&app, &uri, Some(&bearer), Some("bytes=16-63")).await.status(), denied);
        assert_eq!(get(&app, link, None, Some("bytes=16-63")).await.status(), StatusCode::NOT_FOUND);
    }

    for (device, token) in [("still_allowed", &allowed), ("host", &owner_token)] {
        let response = get(&app, &uri, Some(token), Some("bytes=16-63")).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::CONTENT_RANGE], format!("bytes 16-63/{}", contents.len()));
        assert_eq!(response.headers()[header::CONTENT_LENGTH], "48");
        assert_eq!(response.headers()[header::CACHE_CONTROL], "private, no-store");
        assert_eq!(to_bytes(response.into_body(), 48).await.unwrap().as_ref(), &contents.as_bytes()[16..64]);
        assert_eq!(sessions.count(device), 0);
    }

    let abandoned = get(&app, &uri, Some(&allowed), None).await;
    assert_eq!(sessions.count("still_allowed"), 1);
    drop(abandoned);
    assert_eq!(sessions.count("still_allowed"), 0);
    k.shutdown().await;
}

#[tokio::test]
async fn signed_links_lose_paired_owner_authority_on_revoke_or_downgrade() {
    let (k, app, ws, id, _, contents) = attachment().await;
    let owner = testkit::owner(&k);
    let local = owner.call("files.link", json!({"id": id})).await.unwrap();
    assert!(owner.clone().with_paired(true).call("files.link", json!({"id":id})).await.is_err());
    let sessions = k.ext::<Sessions>().unwrap();

    for device in ["revoked_owner", "downgraded_owner"] {
        let bearer = paired(&k, device, &ws, "owner");
        let paired_owner = owner.clone().with_device(Some(device), true);
        let link = paired_owner.call("files.link", json!({"id":id, "latest":true})).await.unwrap();
        let preview = paired_owner.call("files.preview", json!({"id":id})).await.unwrap();
        let outside = paired_owner.call("files.link", json!({"id":id, "outside":true})).await.unwrap();
        let urls = [&link, &preview, &outside].map(|v| v["url"].as_str().unwrap());
        let mut streams = Vec::new();
        for url in urls {
            for (range, status) in
                [(None, StatusCode::OK), (Some("bytes=16-262159"), StatusCode::PARTIAL_CONTENT)]
            {
                let response = get(&app, url, None, range).await;
                assert_eq!(response.status(), status);
                let mut stream = response.into_body().into_data_stream();
                let first = stream.next().await.unwrap().unwrap();
                let start = if range.is_some() { 16 } else { 0 };
                assert!(!first.is_empty() && first.len() < 262_144);
                assert_eq!(first.as_ref(), &contents.as_bytes()[start..start + first.len()]);
                streams.push(stream);
            }
        }
        assert_eq!(sessions.count(device), streams.len());
        if device == "revoked_owner" {
            owner.call("devices.revoke", json!({"id":device})).await.unwrap();
        } else {
            // Change the stored role before notifying connections. The device
            // keeps its workspace and can still make a fresh link as a member.
            k.db()
                .write(|tx| {
                    tx.execute("UPDATE devices SET role='member' WHERE id=?", [device])?;
                    Ok(())
                })
                .unwrap();
            assert_eq!(sessions.count(device), streams.len());
            let direct = format!("/files/{id}?ws={ws}");
            assert_eq!(get(&app, &direct, Some(&bearer), None).await.status(), StatusCode::OK);
        }
        for mut stream in streams {
            assert!(matches!(stream.next().await, Some(Err(_))));
            assert!(stream.next().await.is_none());
        }
        assert_eq!(sessions.count(device), 0);
        for url in urls {
            for range in [None, Some("bytes=16-63")] {
                assert_eq!(get(&app, url, None, range).await.status(), StatusCode::NOT_FOUND);
            }
        }
    }
    let response = get(&app, local["url"].as_str().unwrap(), None, Some("bytes=16-63")).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(to_bytes(response.into_body(), 48).await.unwrap().as_ref(), &contents.as_bytes()[16..64]);
    k.shutdown().await;
}

#[tokio::test]
async fn a_download_rechecks_a_connected_devices_role_even_without_a_cancellation_signal() {
    let (k, app, ws, _, uri, contents) = attachment().await;
    let device = "paired_owner";
    let bearer = paired(&k, device, &ws, "owner");
    let mut body = get(&app, &uri, Some(&bearer), None).await.into_body().into_data_stream();
    assert!(body.next().await.unwrap().unwrap().len() < contents.len());
    let sessions = k.ext::<Sessions>().unwrap();

    let (resume, paused) = mpsc::channel();
    let opened = Arc::new(Notify::new());
    let path = Store::new(k.clone()).ws_dir(&ws).unwrap().join("Attachments/sample.txt");
    k.ext::<Sources>().unwrap().add(Arc::new(PausedSource {
        opened: opened.clone(),
        paused: Mutex::new(paused),
        path,
    }));
    let preparing = {
        let (app, bearer) = (app.clone(), bearer.clone());
        let uri = format!("/files/test_paused_attachment?ws={ws}");
        tokio::spawn(async move { get(&app, &uri, Some(&bearer), None).await })
    };
    tokio::time::timeout(Duration::from_secs(5), opened.notified()).await.unwrap();
    assert_eq!(sessions.count(device), 2);

    // Model the point between committing a grant change and notifying the live connections.
    k.db()
        .write(|tx| {
            tx.execute("UPDATE devices SET role='viewer',workspaces='[]' WHERE id=?", [device])?;
            Ok(())
        })
        .unwrap();
    assert_eq!(sessions.count(device), 2);
    resume.send(()).unwrap();
    let pending_response = preparing.await.unwrap();
    assert_eq!(pending_response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(pending_response.headers().get(header::CONTENT_DISPOSITION), None);
    assert!(matches!(body.next().await, Some(Err(_))));
    assert!(body.next().await.is_none());
    assert_eq!(sessions.count(device), 0);
    assert_eq!(get(&app, &uri, Some(&bearer), None).await.status(), StatusCode::NOT_FOUND);
    k.shutdown().await;
}

struct PausedSource {
    opened: Arc<Notify>,
    paused: Mutex<mpsc::Receiver<()>>,
    path: PathBuf,
}

impl Source for PausedSource {
    fn prefix(&self) -> &'static str {
        "test_paused_"
    }

    fn open(&self, _: &Kernel, ws: &str, _: &str, _: Option<u32>) -> Result<Served> {
        self.opened.notify_one();
        self.paused.lock().unwrap().recv_timeout(Duration::from_secs(5)).map_err(Error::internal)?;
        Ok(Served {
            workspace_id: ws.into(),
            live: true,
            path: self.path.clone(),
            mime: "text/plain".into(),
            name: "sample.txt".into(),
            attachment: true,
        })
    }
}
