use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use chausar_files::{FileRoutes, FilesModule, Store};
use chausar_kernel::{Actor, Ctx, Kernel, Role, testkit};
use chausar_server::{Routes, ServerModule};
use futures::{StreamExt, stream};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::sync::oneshot;
use tower::ServiceExt;

async fn kernel() -> Kernel {
    testkit::kernel(vec![Box::new(ServerModule::default()), Box::new(FilesModule::default())]).await
}

fn pair(k: &Kernel, ws: &str, id: &str, role: &str) -> String {
    let token = format!("cd_{}", uuid::Uuid::new_v4().simple());
    k.db()
        .write(|tx| {
            tx.execute(
                "INSERT INTO devices(id,name,role,token_hash,created_at,workspaces) VALUES(?1,?1,?2,?3,0,?4)",
                [id, role, &chausar_server::devices::hash(&token), &json!([ws]).to_string()],
            )?;
            Ok(())
        })
        .unwrap();
    token
}

async fn review(author: &Ctx) -> String {
    let result = author.call("people.audiences", json!({"for_post":true})).await.unwrap();
    result[0]["review"]["revision"].as_str().unwrap().to_owned()
}

fn upload_url(ws: &str, name: &str, expected: Option<&str>, multipart: bool) -> String {
    let target = if multipart { "Attachments".into() } else { format!("Attachments/{name}") };
    let mut url = format!("/files?ws={ws}&path={target}");
    if !multipart {
        url.push_str("&expect_version=0");
    }
    if let Some(revision) = expected {
        url.push_str(&format!("&expected_access={revision}"));
    }
    url
}

async fn upload(app: Router, url: String, token: String, mime: &'static str, body: Body) -> Response {
    app.oneshot(
        Request::builder()
            .method("POST")
            .uri(url)
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, mime)
            .body(body)
            .unwrap(),
    )
    .await
    .unwrap()
}

async fn pause(
    app: &Router,
    url: String,
    token: String,
    name: &str,
    text: &str,
    multipart: bool,
) -> (oneshot::Sender<()>, tokio::task::JoinHandle<Response>) {
    let (started, ready) = oneshot::channel();
    let (resume, waiting) = oneshot::channel();
    let (initial, remainder, mime) = if multipart {
        (
            Some(format!(
                "--fixture\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n{text}"
            )),
            "\r\n--fixture--\r\n".into(),
            "multipart/form-data; boundary=fixture",
        )
    } else {
        (None, text.to_owned(), "text/plain")
    };
    let chunks = stream::iter(initial.map(Ok::<_, std::io::Error>)).chain(stream::once(async move {
        started.send(()).unwrap();
        waiting.await.unwrap();
        Ok(remainder)
    }));
    let request = tokio::spawn(upload(app.clone(), url, token, mime, Body::from_stream(chunks)));
    tokio::time::timeout(Duration::from_secs(5), ready).await.unwrap().unwrap();
    (resume, request)
}

fn assert_unpublished(k: &Kernel, ws: &str, name: &str, text: &str) {
    let store = Store::new(k.clone());
    let path = format!("Attachments/{name}");
    assert!(!store.ws_dir(ws).unwrap().join(&path).exists());
    assert!(!store.blob_path(&hex::encode(Sha256::digest(text))).unwrap().exists());
    assert!(
        !k.db()
            .read(|db| Ok(db
                .prepare("SELECT 1 FROM files WHERE workspace_id=? AND path=?")?
                .exists((ws, &path))?))
            .unwrap()
    );
}

#[tokio::test]
async fn a_reader_added_mid_upload_requires_a_new_team_review() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let token = chausar_server::owner_token(&k).unwrap();
    let app = FileRoutes.routes(&k);
    pair(&k, &ws, "team_member", "member");

    for (reader, name, multipart) in
        [("raw_reader", "raw.txt", false), ("multipart_reader", "multipart.txt", true)]
    {
        let text = format!("Synthetic upload for {reader}");
        let seen = review(&owner).await;
        let url = upload_url(&ws, name, Some(&seen), multipart);
        let (resume, request) = pause(&app, url, token.clone(), name, &text, multipart).await;
        pair(&k, &ws, reader, "viewer");
        assert_ne!(review(&owner).await, seen);
        resume.send(()).unwrap();
        let response = request.await.unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let error: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 16_384).await.unwrap()).unwrap();
        assert_eq!(error["error"]["code"], "not_allowed_now");
        assert_unpublished(&k, &ws, name, &text);
        let viewer = k.ctx(Actor::Person { device_id: reader.into(), role: Role::Viewer }, Some(&ws));
        assert!(viewer.call("files.get", json!({"path":format!("Attachments/{name}")})).await.is_err());
    }

    let name = "reviewed.txt";
    let seen = review(&owner).await;
    let suffix = format!("&upload_id={}", uuid::Uuid::new_v4());
    let send = |expected: Option<&str>| {
        upload(
            app.clone(),
            upload_url(&ws, name, expected, false) + &suffix,
            token.clone(),
            "text/plain",
            Body::from("Synthetic reviewed upload"),
        )
    };
    let original = send(Some(&seen)).await;
    assert_eq!(original.status(), StatusCode::OK);
    let original = to_bytes(original.into_body(), 16_384).await.unwrap();
    pair(&k, &ws, "receipt_reader", "viewer");
    assert_eq!(send(Some(&seen)).await.status(), StatusCode::CONFLICT);
    let current = review(&owner).await;
    for expected in [Some(current.as_str()), None] {
        let retry = send(expected).await;
        assert_eq!(retry.status(), StatusCode::OK);
        assert_eq!(to_bytes(retry.into_body(), 16_384).await.unwrap(), original);
    }
    k.shutdown().await;
}

#[tokio::test]
async fn upload_commit_checks_the_device_even_when_the_request_started_as_owner() {
    let k = kernel().await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let app = FileRoutes.routes(&k);
    let member = pair(&k, &ws, "team_member", "member");
    for (device, change, name, token) in [
        ("revoked_owner", "devices.revoke", "revoked.txt", pair(&k, &ws, "revoked_owner", "owner")),
        ("former_owner", "devices.set_role", "downgraded.txt", pair(&k, &ws, "former_owner", "owner")),
        ("team_member", "devices.set_agents", "agent-scope.txt", member),
    ] {
        let text = format!("Synthetic upload from {device}");
        let seen = if change == "devices.revoke" { Some(review(&owner).await) } else { None };
        // The role and scope check also applies to uploads without a Team review.
        let url = upload_url(&ws, name, seen.as_deref(), false);
        let (resume, request) = pause(&app, url.clone(), token.clone(), name, &text, false).await;
        let input = match change {
            "devices.set_role" => json!({"id":device,"role":"member","workspaces":[ws]}),
            "devices.set_agents" => json!({"id":device,"workspace_id":ws,"agents":{}}),
            _ => json!({"id":device}),
        };
        owner.call(change, input).await.unwrap();
        resume.send(()).unwrap();
        assert_eq!(request.await.unwrap().status(), StatusCode::NOT_FOUND);
        assert_unpublished(&k, &ws, name, &text);
        if change == "devices.set_role" {
            let retry = upload(app.clone(), url, token, "text/plain", Body::from(text)).await;
            assert_eq!(retry.status(), StatusCode::OK);
        }
    }
    k.shutdown().await;
}
