use super::*;
use chausar_kernel::Code;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

fn revoked() -> Error {
    Error::new(Code::NotAllowedNow, "Synthetic approval revoked.")
}

fn peer() -> Peer<'static> {
    Peer {
        id: "fixture",
        name: "Fixture",
        place: Place::Here,
        model: None,
        private: false,
        native_openrouter: false,
    }
}

#[tokio::test]
async fn revoked_after_preflight_keeps_the_http_body_private() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let client = builder(true).retry(reqwest::retry::never()).build().unwrap();
    let request = client.post(format!("http://{address}/prompt"));
    let allowed = AtomicBool::new(true);
    let guard: PromptGuard = Arc::new(move || {
        // The initial check succeeds. The check when reqwest polls the body must refuse it.
        if allowed.swap(false, Ordering::Relaxed) { Ok(()) } else { Err(revoked()) }
    });

    let limit = Duration::from_secs(5);
    let result = send(request, &json!({ "text": "synthetic approval" }), Some(&guard), limit, peer()).await;
    let Err(trouble) = result else { panic!("the revoked upload was accepted") };
    assert_eq!(trouble.error.code, Code::NotAllowedNow);
    assert!(trouble.again.is_none());
    assert!(trouble.said.is_none());

    let (mut socket, _) = tokio::time::timeout(limit, listener.accept()).await.unwrap().unwrap();
    let mut received = Vec::new();
    tokio::time::timeout(limit, socket.read_to_end(&mut received)).await.unwrap().unwrap();
    // The HTTP stack may have buffered the headers when the body was refused.
    let end_of_headers = received.windows(4).position(|bytes| bytes == b"\r\n\r\n");
    assert!(end_of_headers.is_none_or(|end| end + 4 == received.len()));
    let prompt = b"synthetic approval";
    assert!(!received.windows(prompt.len()).any(|bytes| bytes == prompt));
}

#[tokio::test]
async fn revocation_between_http_body_polls_aborts_the_remainder() {
    let allowed = Arc::new(AtomicBool::new(true));
    let gate = allowed.clone();
    let guard: PromptGuard =
        Arc::new(move || if gate.load(Ordering::Relaxed) { Ok(()) } else { Err(revoked()) });
    let body = serde_json::to_vec(&json!({ "text": "a".repeat(BODY_CHUNK * 2) })).unwrap();
    let (stream, mut checked) = guarded_body(body.clone(), guard);
    let mut stream = std::pin::pin!(stream);
    let prefix = stream.next().await.unwrap().unwrap();
    assert_eq!(prefix.as_slice(), &body[..BODY_CHUNK]);
    assert!(matches!(checked.try_recv(), Err(oneshot::error::TryRecvError::Empty)));

    allowed.store(false, Ordering::Relaxed);
    assert!(stream.next().await.unwrap().is_err());
    assert_eq!(checked.await.unwrap().unwrap_err().code, Code::NotAllowedNow);
    assert!(stream.next().await.is_none());
}

#[tokio::test]
async fn authorized_http_upload_keeps_json_and_content_length() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let client = builder(true).retry(reqwest::retry::never()).build().unwrap();
    let request = client.post(format!("http://{address}/prompt"));
    let body = json!({ "text": "अच्छा".repeat(BODY_CHUNK) });
    let expected_length = serde_json::to_vec(&body).unwrap().len();
    let router = axum::Router::new().route(
        "/prompt",
        axum::routing::post(|headers: HeaderMap, axum::Json(sent): axum::Json<Value>| async move {
            axum::Json(json!({
                "body": sent,
                "length": headers[CONTENT_LENGTH].to_str().unwrap(),
                "content_type": headers[CONTENT_TYPE].to_str().unwrap()
            }))
        }),
    );
    let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let guard: PromptGuard = Arc::new(|| Ok(()));
    let result = send(request, &body, Some(&guard), Duration::from_secs(5), peer()).await;
    let result = result.unwrap_or_else(|trouble| panic!("{}", trouble.error));
    let received = result.json::<Value>().await.unwrap();
    server.abort();
    assert_eq!(
        received,
        json!({ "body": body, "length": expected_length.to_string(), "content_type": "application/json" })
    );
}
