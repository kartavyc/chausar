//! The desktop shell submits the six saved sign-in operations here. The
//! ordinary owner token alone never admits one of these requests.

use crate::{Admitted, ApiError, App, guard::DirectHost};
use axum::body::to_bytes;
use axum::extract::{Path as OpPath, Request, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router, middleware::Next, routing::post};
use chausar_kernel::{Actor, Error, Result, saved_signins};
use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Sha256;
use std::io::Write;
use std::path::Path;

pub(crate) const PATH: &str = "/saved-signins";
const PROOF: &str = "x-chausar-saved-signins";
const MAX_BODY: usize = 32 * 1024;

#[derive(Clone)]
pub(crate) struct Grant([u8; 32]);

impl Grant {
    fn mac(token: &[u8]) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(b"Chausar saved browser sign-ins").expect("HMAC key");
        mac.update(token);
        mac
    }

    pub(crate) fn publish(home: &Path) -> Result<Self> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| Error::internal("desktop grant unavailable"))?;
        let token = hex::encode(bytes);
        let grant = Self(Self::mac(token.as_bytes()).finalize().into_bytes().into());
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
        let all = headers.get_all(PROOF);
        let mut values = all.iter();
        values.next().is_some_and(|value| {
            value.as_bytes().len() == 64
                && values.next().is_none()
                && Self::mac(value.as_bytes()).verify_slice(&self.0).is_ok()
        })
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
        .route(PATH, post(call))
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

async fn call(
    State((app, grant)): State<(App, Option<Grant>)>,
    request: Request,
) -> Result<impl IntoResponse, ApiError> {
    let headers = request.headers();
    if request.extensions().get::<DirectHost>().is_none()
        || request.uri().query().is_some()
        || headers.contains_key("x-chausar-relay")
        || headers.contains_key(header::ORIGIN)
        || !grant.as_ref().is_some_and(|grant| grant.accepts(headers))
    {
        return Err(saved_signins::denied().into());
    }
    let Admitted { actor: Actor::Owner, device: None } = app.admitted(headers)? else {
        return Err(saved_signins::denied().into());
    };
    // Parse only after admission, without logging parser errors. Their wording
    // can contain submitted values or field names.
    let invalid = || Error::invalid("Check the saved sign-in request and try again.");
    let media_type = headers.get(header::CONTENT_TYPE).and_then(|h| h.to_str().ok());
    if !media_type.is_some_and(|t| {
        t.split(';').next().is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
    }) {
        return Err(invalid().into());
    }
    let bytes = to_bytes(request.into_body(), MAX_BODY).await.map_err(|_| invalid())?;
    let Call { op, workspace, input } = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let output = app.k.ctx(Actor::Owner, workspace.as_deref()).call_saved_signins(&op, input).await?;
    Ok(Json(json!({ "ok": output })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Gate, Kernel};
    use axum::body::Body;
    use axum::http::StatusCode;
    use chausar_kernel::{Ctx, Empty, Module, Op, Role, Setup, testkit};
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
    #[async_trait::async_trait]
    impl Module for Fixture {
        fn name(&self) -> &'static str {
            "signins_http_test"
        }

        fn register(&self, s: &mut Setup) {
            s.ops.add(Op::read(SECRET_OP, "Fixture sign-ins").ui_only(), |ctx: Ctx, _: Empty| async move {
                assert!(ctx.is_direct_saved_signins());
                Ok(json!({"locked":true,"entries":[]}))
            });
        }
    }

    #[tokio::test]
    async fn saved_signin_request_requires_the_direct_unpaired_owner_and_desktop_proof() {
        let k = testkit::kernel(vec![Box::new(Fixture)]).await;
        let app = App { k, gate: Arc::new(TestGate) };
        let home = tempfile::tempdir().unwrap();
        let grant = Grant::publish(home.path()).unwrap();
        let proof = std::fs::read_to_string(home.path().join("saved-signins.token")).unwrap();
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
                .header(header::AUTHORIZATION, format!("Bearer {actor}"));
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
