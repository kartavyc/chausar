//! The desktop shell submits the six saved sign-in operations here. The
//! ordinary owner token alone never admits one of these requests.

use crate::{Admitted, ApiError, App, guard::DirectHost};
use axum::body::to_bytes;
use axum::extract::{Path as OpPath, Request, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, middleware::Next, routing::put};
use chausar_kernel::{Actor, Error, Result, saved_signins};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub(crate) const PATH: &str = "/saved-signins";
const PROOF: &str = "x-chausar-saved-signins";
const SESSION: &str = "x-chausar-saved-signins-session";
const MAX_BODY: usize = 32 * 1024;
// Allow for JSON escaping in a single 256 KiB file from the native picker.
const MAX_IMPORT_BODY: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Grant {
    proof: [u8; 32],
    attachment: Arc<Mutex<Option<Attachment>>>,
}

struct Attachment {
    proof: [u8; 32],
    session: saved_signins::Session,
}

fn token() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::internal("desktop grant unavailable"))?;
    Ok(hex::encode(bytes))
}

impl Grant {
    fn mac(token: &[u8]) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"Chausar saved browser sign-ins").expect("HMAC key");
        mac.update(token);
        mac
    }

    pub(crate) fn publish(home: &Path) -> Result<Self> {
        let token = token()?;
        let grant = Self {
            proof: Self::mac(token.as_bytes()).finalize().into_bytes().into(),
            attachment: Default::default(),
        };
        let temporary = home.join(format!(".chausar-saved-signins-{}", uuid::Uuid::new_v4()));
        let mut opts = std::fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut file = opts.open(&temporary)?;
        let written = file.write_all(token.as_bytes());
        drop(file);
        let result = written.and_then(|()| std::fs::rename(&temporary, home.join("saved-signins.token")));
        if result.is_err() {
            let _ = std::fs::remove_file(temporary);
        }
        result?;
        Ok(grant)
    }

    fn accepts(&self, headers: &HeaderMap) -> bool {
        Self::matches(headers, PROOF, &self.proof)
    }

    fn matches(headers: &HeaderMap, name: &'static str, proof: &[u8; 32]) -> bool {
        let all = headers.get_all(name);
        let mut values = all.iter();
        values.next().is_some_and(|value| {
            value.as_bytes().len() == 64
                && values.next().is_none()
                && Self::mac(value.as_bytes()).verify_slice(proof).is_ok()
        })
    }

    fn attach(&self) -> Result<String> {
        let token = token()?;
        let mut current = self.attachment.lock().map_err(|_| saved_signins::denied())?;
        if let Some(old) = current.take() {
            old.session.close();
        }
        *current = Some(Attachment {
            proof: Self::mac(token.as_bytes()).finalize().into_bytes().into(),
            session: saved_signins::Session::new(Instant::now()),
        });
        Ok(token)
    }

    fn session(&self, headers: &HeaderMap) -> Result<saved_signins::Session> {
        let current = self.attachment.lock().map_err(|_| saved_signins::denied())?;
        current
            .as_ref()
            .filter(|attachment| {
                Self::matches(headers, SESSION, &attachment.proof) && attachment.session.live()
            })
            .map(|attachment| attachment.session.clone())
            .ok_or_else(saved_signins::denied)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    op: String,
    workspace: Option<String>,
    input: Value,
}

pub(crate) fn routes(app: App, grant: Option<Grant>) -> Router {
    Router::new()
        .route(PATH, put(attach).delete(detach).post(call))
        .with_state((app, grant))
        .layer(axum::middleware::map_response(no_store))
}

async fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-store"));
    response
}

pub(crate) async fn ordinary_http(OpPath(name): OpPath<String>, request: Request, next: Next) -> Response {
    if saved_signins::is_operation(&name) {
        return ApiError(saved_signins::denied()).into_response();
    }
    next.run(request).await
}

fn admit(app: &App, grant: Option<&Grant>, request: &Request) -> Result<(), ApiError> {
    let headers = request.headers();
    if request.extensions().get::<DirectHost>().is_none()
        || request.uri().query().is_some()
        || headers.contains_key("x-chausar-relay")
        || headers.contains_key(header::ORIGIN)
        || !grant.is_some_and(|grant| grant.accepts(headers))
    {
        return Err(saved_signins::denied().into());
    }
    let Admitted { actor: Actor::Owner, device: None } = app.admitted(headers)? else {
        return Err(saved_signins::denied().into());
    };
    Ok(())
}

async fn attach(
    State((app, grant)): State<(App, Option<Grant>)>,
    request: Request,
) -> Result<Json<Value>, ApiError> {
    let grant = grant.ok_or_else(saved_signins::denied)?;
    tokio::task::spawn_blocking(move || {
        admit(&app, Some(&grant), &request)?;
        let headers = request.headers();
        let ok = if headers.contains_key(SESSION) {
            if !grant.session(headers)?.renew() {
                return Err(saved_signins::denied().into());
            }
            json!(true)
        } else {
            json!(grant.attach().map_err(|_| attachment_unavailable())?)
        };
        Ok(Json(json!({ "ok": ok })))
    })
    .await
    .map_err(|_| attachment_unavailable())?
}

async fn detach(
    State((app, grant)): State<(App, Option<Grant>)>,
    request: Request,
) -> Result<Json<Value>, ApiError> {
    let grant = grant.ok_or_else(saved_signins::denied)?;
    tokio::task::spawn_blocking(move || {
        admit(&app, Some(&grant), &request)?;
        grant.session(request.headers())?.close();
        Ok(Json(json!({ "ok": true })))
    })
    .await
    .map_err(|_| attachment_unavailable())?
}

fn attachment_unavailable() -> Error {
    Error::unavailable("Chausar could not complete the saved sign-in request.")
}

async fn call(
    State((app, grant)): State<(App, Option<Grant>)>,
    request: Request,
) -> Result<Json<Value>, ApiError> {
    let grant = grant.as_ref().ok_or_else(saved_signins::denied)?;
    admit(&app, Some(grant), &request)?;
    let headers = request.headers();
    let session = grant.session(headers)?;
    // Parse only after admission, without logging parser errors. Their wording
    // can contain submitted values or field names.
    let invalid = || Error::invalid("Check the saved sign-in request and try again.");
    let media_type = headers.get(header::CONTENT_TYPE).and_then(|h| h.to_str().ok());
    if !media_type.is_some_and(|t| {
        t.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
    }) {
        return Err(invalid().into());
    }
    let (parts, body) = request.into_parts();
    let bytes = to_bytes(body, MAX_IMPORT_BODY).await.map_err(|_| invalid())?;
    let admission = Request::from_parts(parts, axum::body::Body::empty());
    admit(&app, Some(grant), &admission)?;
    let Call { op, workspace, input } = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if bytes.len() > MAX_BODY && op != "browser.saved_signins_import" {
        return Err(invalid().into());
    }
    let output = app
        .k
        .ctx(Actor::Owner, workspace.as_deref())
        .call_saved_signins_rechecking(&session, &op, input, move || {
            admit(&app, Some(grant), &admission).map_err(|error| error.0)
        })
        .await?;
    Ok(Json(json!({ "ok": output })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Gate, Kernel};
    use axum::body::Body;
    use axum::http::StatusCode;
    use chausar_kernel::{Code, Ctx, Module, Op, Role, Setup, testkit};
    use std::sync::Arc;

    const OWNER: &str = "fixture-owner";
    const MARKER: &str = "synthetic-marker";
    const SECRET_OP: &str = "browser.saved_signins_list";

    struct TestGate;
    impl Gate for TestGate {
        fn admit(&self, _: &Kernel, token: &str) -> Option<Admitted> {
            match token {
                OWNER => Some(Admitted { actor: Actor::Owner, device: None }),
                "fixture-paired" => Some(Admitted { actor: Actor::Owner, device: Some("paired".into()) }),
                "fixture-member" => Some(Admitted {
                    actor: Actor::Person { device_id: "member".into(), role: Role::Member },
                    device: Some("member".into()),
                }),
                _ => None,
            }
        }
    }

    struct Fixture;
    #[derive(Default)]
    struct Pause {
        entered: tokio::sync::Notify,
        resume: tokio::sync::Notify,
    }
    #[async_trait::async_trait]
    impl Module for Fixture {
        fn name(&self) -> &'static str {
            "signins_http_test"
        }

        fn register(&self, s: &mut Setup) {
            s.ops.add(Op::read(SECRET_OP, "Fixture sign-ins").ui_only(), |ctx: Ctx, _: Value| async move {
                assert!(ctx.is_direct_saved_signins());
                if ctx.workspace_opt().as_deref() == Some("pause") {
                    let paused = ctx.k.ext::<Pause>().unwrap();
                    paused.entered.notify_one();
                    paused.resume.notified().await;
                    return Ok(json!({"locked":false,"entries":[MARKER]}));
                }
                Ok(json!({"locked":true,"entries":[]}))
            });
            s.provide(Arc::new(Pause::default()));
        }
    }

    #[tokio::test]
    async fn a_profile_reset_discards_a_pending_saved_signin_response() {
        let k = testkit::kernel(vec![Box::new(Fixture)]).await;
        let paused = k.ext::<Pause>().unwrap();
        let home = tempfile::tempdir().unwrap();
        let grant = Grant::publish(home.path()).unwrap();
        let proof = std::fs::read_to_string(home.path().join("saved-signins.token")).unwrap();
        let token = grant.attach().unwrap();
        let request = Request::post(PATH)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::AUTHORIZATION, format!("Bearer {OWNER}"))
            .header(PROOF, proof.as_str())
            .header(SESSION, token.as_str())
            .extension(DirectHost)
            .body(Body::from(
                json!({"op":SECRET_OP,"workspace":"pause","input":{"profile":"fixture"}}).to_string(),
            ))
            .unwrap();
        let state = State((App { k: k.clone(), gate: Arc::new(TestGate) }, Some(grant)));
        let reset = async {
            paused.entered.notified().await;
            k.db()
                .write(|tx| {
                    tx.invalidate_profile_saved_signins("pause", "fixture");
                    Ok(())
                })
                .unwrap();
            paused.resume.notify_one();
        };
        let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(call(state, request), reset)
        })
        .await
        .unwrap();
        let error = response.err().expect("the reply belongs to the old profile");
        assert_eq!(error.0.code, Code::NotAllowedNow);
        let body = to_bytes(error.into_response().into_body(), MAX_BODY).await.unwrap();
        assert!(!String::from_utf8_lossy(&body).contains(MARKER));
        k.shutdown().await;
    }

    #[tokio::test]
    async fn saved_signin_request_requires_the_direct_unpaired_owner_and_desktop_proof() {
        let k = testkit::kernel(vec![Box::new(Fixture)]).await;
        let app = App { k, gate: Arc::new(TestGate) };
        let home = tempfile::tempdir().unwrap();
        let grant = Grant::publish(home.path()).unwrap();
        let proof = std::fs::read_to_string(home.path().join("saved-signins.token")).unwrap();
        let session = grant.attach().unwrap();
        let ok_input = json!({"op":SECRET_OP,"input":{}}).to_string();
        let malformed = json!({"op":SECRET_OP,"input":{},"unknown":MARKER}).to_string();
        for (actor, direct, key, extra, body, status) in [
            (OWNER, true, Some(proof.as_str()), None::<(&str, &str)>, &ok_input, StatusCode::OK),
            (OWNER, false, Some(proof.as_str()), None, &malformed, StatusCode::FORBIDDEN),
            (OWNER, true, None, None, &malformed, StatusCode::FORBIDDEN),
            (OWNER, true, Some(MARKER), None, &malformed, StatusCode::FORBIDDEN),
            ("fixture-paired", true, Some(proof.as_str()), None, &malformed, StatusCode::FORBIDDEN),
            ("fixture-member", true, Some(proof.as_str()), None, &malformed, StatusCode::FORBIDDEN),
            ("fixture-invalid", true, Some(proof.as_str()), None, &malformed, StatusCode::UNAUTHORIZED),
            (
                OWNER,
                true,
                Some(proof.as_str()),
                Some(("x-chausar-relay", "local")),
                &malformed,
                StatusCode::FORBIDDEN,
            ),
            (
                OWNER,
                true,
                Some(proof.as_str()),
                Some(("origin", "tauri://localhost")),
                &malformed,
                StatusCode::FORBIDDEN,
            ),
            (OWNER, true, Some(proof.as_str()), None, &malformed, StatusCode::BAD_REQUEST),
        ] {
            let mut request = Request::post(PATH)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {actor}"))
                .header(SESSION, session.as_str());
            if direct {
                request = request.extension(DirectHost);
            }
            if let Some(proof) = key {
                request = request.header(PROOF, proof);
            }
            if let Some((key, value)) = extra {
                request = request.header(key, value);
            }
            let request = request.body(Body::from(body.as_str().to_owned())).unwrap();
            let response = match call(State((app.clone(), Some(grant.clone()))), request).await {
                Ok(ok) => ok.into_response(),
                Err(e) => e.into_response(),
            };
            assert_eq!(response.status(), status, "{actor} {direct} {extra:?}");
            let output = to_bytes(response.into_body(), MAX_BODY).await.unwrap();
            assert!(!String::from_utf8_lossy(&output).contains(MARKER));
        }
    }

    #[tokio::test]
    async fn replacing_an_attachment_discards_its_in_flight_result_and_retires_its_proof() {
        let k = testkit::kernel(vec![Box::new(Fixture)]).await;
        let paused = k.ext::<Pause>().unwrap();
        let app = App { k, gate: Arc::new(TestGate) };
        let home = tempfile::tempdir().unwrap();
        let grant = Grant::publish(home.path()).unwrap();
        let proof = std::fs::read_to_string(home.path().join("saved-signins.token")).unwrap();
        let state = || State((app.clone(), Some(grant.clone())));
        let request = |method, session: Option<&str>, workspace| {
            let mut builder = Request::builder()
                .method(method)
                .uri(PATH)
                .extension(DirectHost)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::AUTHORIZATION, format!("Bearer {OWNER}"))
                .header(PROOF, proof.as_str());
            if let Some(session) = session {
                builder = builder.header(SESSION, session);
            }
            builder
                .body(Body::from(json!({"op":SECRET_OP,"workspace":workspace,"input":{}}).to_string()))
                .unwrap()
        };
        assert!(call(state(), request("POST", None, None::<&str>)).await.is_err());

        let Json(first) = attach(state(), request("PUT", None, None)).await.ok().unwrap();
        let first = first["ok"].as_str().unwrap();
        let mut pending = tokio::spawn(call(state(), request("POST", Some(first), Some("pause"))));
        tokio::select! {
            _ = paused.entered.notified() => {}
            _ = &mut pending => panic!("fixture did not enter the operation"),
        }

        let Json(next) = attach(state(), request("PUT", None, None)).await.ok().unwrap();
        let next = next["ok"].as_str().unwrap();
        assert_ne!(first, next);
        assert!(attach(state(), request("PUT", Some(first), None)).await.is_err());
        assert!(detach(state(), request("DELETE", Some(first), None)).await.is_err());
        paused.resume.notify_one();
        let result = pending.await.unwrap();
        assert!(matches!(result, Err(ApiError(error)) if error.code == chausar_kernel::Code::Denied));

        let Json(result) = call(state(), request("POST", Some(next), None)).await.ok().unwrap();
        assert_eq!(result, json!({"ok":{"locked":true,"entries":[]}}));
        assert!(detach(state(), request("DELETE", Some(next), None)).await.is_ok());
        assert!(call(state(), request("POST", Some(next), None)).await.is_err());
        assert!(attach(state(), request("PUT", Some(next), None)).await.is_err());
    }

    #[test]
    fn an_expired_attachment_cannot_be_renewed() {
        let home = tempfile::tempdir().unwrap();
        let grant = Grant::publish(home.path()).unwrap();
        let token = grant.attach().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(SESSION, token.parse().unwrap());
        assert!(grant.session(&headers).is_ok());
        let expired = saved_signins::Session::new(Instant::now() - std::time::Duration::from_secs(60));
        grant.attachment.lock().unwrap().as_mut().unwrap().session = expired.clone();
        assert!(grant.session(&headers).is_err());
        assert!(!expired.renew());
    }

    #[test]
    fn desktop_proof_is_rotated_and_uses_owner_only_mode() {
        let home = tempfile::tempdir().unwrap();
        let token = home.path().join("saved-signins.token");
        let old = Grant::publish(home.path()).unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(PROOF, std::fs::read_to_string(&token).unwrap().parse().unwrap());
        assert!(old.accepts(&headers));
        let current = Grant::publish(home.path()).unwrap();
        assert!(!current.accepts(&headers));
        headers.insert(PROOF, std::fs::read_to_string(&token).unwrap().parse().unwrap());
        assert!(!old.accepts(&headers));
        assert!(current.accepts(&headers));
        headers.append(PROOF, header::HeaderValue::from_static(MARKER));
        assert!(!current.accepts(&headers));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(token).unwrap().permissions().mode() & 0o777, 0o600);
        }
    }
}
