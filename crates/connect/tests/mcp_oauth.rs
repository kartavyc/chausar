//! Signing in to a remote MCP server, against a local stand-in that wants a token: it names its
//! sign-in server, registers clients, checks PKCE and the `resource`, issues short-lived tokens
//! and refreshes them. Nothing leaves this machine.

mod common;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine;
use chausar_kernel::{Code, Effect, testkit};
use common::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

#[derive(Default)]
struct Stand {
    base: String,
    codes: HashMap<String, (String, String, String)>,
    access: Vec<String>,
    refresh: Vec<String>,
    n: u32,
    registered: Vec<Value>,
    /// Bearer tokens the tool endpoint saw, and how many calls had none.
    seen: Vec<String>,
    unauthenticated: u32,
    /// Seconds the next access tokens live.
    lifetime: i64,
    /// Where metadata says the sign-in server is (for the hostile test).
    authorization_server: Option<String>,
    token_resource_seen: Vec<String>,
    /// No sign-up endpoint: only the app registered by hand (id `mine`, secret `s3cret`) works.
    by_hand: bool,
    client_ids: Vec<String>,
    /// Pause one token exchange so the owner can cancel while it is in flight.
    pause: Option<(Arc<Notify>, Arc<Notify>)>,
}
type S = Arc<Mutex<Stand>>;

async fn tools(State(s): State<S>, h: HeaderMap, body: String) -> Response {
    let tok = h
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::to_string);
    {
        let mut st = s.lock().unwrap();
        match &tok {
            Some(t) if st.access.contains(t) => st.seen.push(t.clone()),
            _ => {
                st.unauthenticated += 1;
                let meta = format!("{}/.well-known/oauth-protected-resource", st.base);
                return (
                    StatusCode::UNAUTHORIZED,
                    [(header::WWW_AUTHENTICATE, format!("Bearer resource_metadata=\"{meta}\""))],
                )
                    .into_response();
            }
        }
    }
    let v: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
    let id = v["id"].clone();
    let result = match v["method"].as_str() {
        Some("initialize") => {
            json!({ "protocolVersion": v["params"]["protocolVersion"], "capabilities": { "tools": {} }, "serverInfo": { "name": "stand", "version": "1" } })
        }
        Some("tools/list") => {
            json!({ "tools": [{ "name": "lookup", "description": "Look a word up.", "inputSchema": { "type": "object", "properties": { "word": { "type": "string" } } }, "annotations": { "readOnlyHint": true } }] })
        }
        Some("tools/call") => {
            json!({ "content": [{ "type": "text", "text": format!("meaning of {}", v["params"]["arguments"]["word"].as_str().unwrap_or("")) }] })
        }
        Some("ping") => json!({}),
        _ => return StatusCode::ACCEPTED.into_response(),
    };
    Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
}

async fn resource(State(s): State<S>) -> Json<Value> {
    let st = s.lock().unwrap();
    Json(
        json!({ "resource": format!("{}/mcp", st.base), "authorization_servers": [st.authorization_server.clone().unwrap_or(st.base.clone())], "scopes_supported": ["notes"] }),
    )
}
async fn as_meta(State(s): State<S>) -> Json<Value> {
    let (b, by_hand) = {
        let st = s.lock().unwrap();
        (st.base.clone(), st.by_hand)
    };
    let mut v = json!({ "issuer": b, "authorization_endpoint": format!("{b}/authorize"), "token_endpoint": format!("{b}/token"), "code_challenge_methods_supported": ["S256"] });
    if !by_hand {
        v["registration_endpoint"] = json!(format!("{b}/register"));
    }
    Json(v)
}
async fn register(State(s): State<S>, Json(v): Json<Value>) -> Json<Value> {
    let mut st = s.lock().unwrap();
    st.registered.push(v);
    Json(json!({ "client_id": format!("client-{}", st.registered.len()) }))
}
async fn authorize(State(s): State<S>, Query(q): Query<HashMap<String, String>>) -> Redirect {
    let mut st = s.lock().unwrap();
    if !st.by_hand {
        // A client registered for another loopback listener cannot receive this login.
        let registered = st.registered.iter().enumerate().any(|(i, registration)| {
            q["client_id"] == format!("client-{}", i + 1)
                && registration["redirect_uris"] == json!([q["redirect_uri"]])
        });
        assert!(registered, "authorization must use the registered callback address");
    }
    st.client_ids.push(q["client_id"].clone());
    st.n += 1;
    let code = format!("code{}", st.n);
    st.codes.insert(
        code.clone(),
        (
            q["code_challenge"].clone(),
            q["redirect_uri"].clone(),
            q.get("resource").cloned().unwrap_or_default(),
        ),
    );
    Redirect::to(&format!("{}?code={code}&state={}", q["redirect_uri"], q["state"]))
}
async fn token(State(s): State<S>, Form(f): Form<HashMap<String, String>>) -> Response {
    let pause = s.lock().unwrap().pause.take();
    if let Some((started, resume)) = pause {
        started.notify_one();
        resume.notified().await;
    }
    let mut st = s.lock().unwrap();
    st.token_resource_seen.push(f.get("resource").cloned().unwrap_or_default());
    let bad = || (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" }))).into_response();
    if st.by_hand
        && (f["client_id"] != "mine" || f.get("client_secret").map(String::as_str) != Some("s3cret"))
    {
        return bad();
    }
    match f["grant_type"].as_str() {
        "authorization_code" => {
            let Some((challenge, redirect, res)) = st.codes.remove(&f["code"]) else { return bad() };
            let made = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(Sha256::digest(f["code_verifier"].as_bytes()));
            if made != challenge || redirect != f["redirect_uri"] || res != f["resource"] {
                return bad();
            }
        }
        "refresh_token" => {
            if !st.refresh.contains(&f["refresh_token"]) {
                return bad();
            }
            let old = f["refresh_token"].clone();
            st.refresh.retain(|r| *r != old);
        }
        _ => return bad(),
    }
    st.n += 1;
    let (a, r) = (format!("access{}", st.n), format!("refresh{}", st.n));
    st.access.push(a.clone());
    st.refresh.push(r.clone());
    Json(json!({ "access_token": a, "refresh_token": r, "token_type": "Bearer", "expires_in": st.lifetime }))
        .into_response()
}

async fn stand(lifetime: i64) -> (S, String) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let s: S = Arc::new(Mutex::new(Stand { base: base.clone(), lifetime, ..Default::default() }));
    let app = Router::new()
        .route(
            "/mcp",
            post(tools)
                .get(|| async { StatusCode::METHOD_NOT_ALLOWED })
                .delete(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route("/.well-known/oauth-authorization-server", get(as_meta))
        .route("/register", post(register))
        .route("/authorize", get(authorize))
        .route("/token", post(token))
        .with_state(s.clone());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (s, base)
}

/// What the owner's browser does: open the address, follow the redirect back to Chausar.
async fn browse(url: &str) -> String {
    let c = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
    let r = c.get(url).send().await.unwrap();
    let back = r.headers()["location"].to_str().unwrap().to_string();
    reqwest::get(&back).await.unwrap().text().await.unwrap()
}

async fn ready(ctx: &chausar_kernel::Ctx, id: &str) -> bool {
    for _ in 0..100 {
        let l = ctx.call("mcp.list", json!({})).await.unwrap();
        if l.as_array().unwrap().iter().any(|s| s["id"] == id && s["state"] == "ready") {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_wants_a_sign_in_asks_for_one_then_works() {
    let (st, base) = stand(3600).await;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({ "name": "notes", "transport": { "kind": "http", "url": format!("{base}/mcp") } }),
        )
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    let e = ctx.call("mcp.test", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    assert_eq!(e.data.as_ref().unwrap()["mcp_server"], id);

    let r = ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap();
    let open = r["open_url"].as_str().unwrap().to_string();
    assert!(open.starts_with(&format!("{base}/authorize?")), "{open}");
    assert!(open.contains("code_challenge_method=S256") && open.contains("resource="), "{open}");
    {
        let reg = &st.lock().unwrap().registered;
        assert_eq!(reg.len(), 1);
        assert_eq!(reg[0]["token_endpoint_auth_method"], "none");
    }
    let page = browse(&open).await;
    assert!(page.contains("Connected"), "{page}");
    assert!(ready(&ctx, &id).await);

    // The token is used, and lives in the vault, not the database.
    let agent = testkit::agent(&k, "agent_n");
    ctx.call("mcp.classify", json!({ "id": id, "tool": "mcp.notes.lookup", "effect": "fetch" }))
        .await
        .unwrap();
    let r = agent.call("mcp.notes.lookup", json!({ "word": "dosa" })).await.unwrap();
    assert!(r["text"].as_str().unwrap().contains("meaning of dosa"), "{r}");
    let access = st.lock().unwrap().access.clone();
    assert!(st.lock().unwrap().seen.iter().all(|t| access.contains(t)));
    let list = ctx.call("mcp.list", json!({})).await.unwrap().to_string();
    for t in access.iter().chain(st.lock().unwrap().refresh.iter()) {
        assert!(!list.contains(t.as_str()), "token in the listing");
        assert!(!in_db(&k, t), "token in the database");
    }
    assert_eq!(st.lock().unwrap().token_resource_seen[0], format!("{base}/mcp"));

    let original = ctx.call("mcp.list", json!({})).await.unwrap();
    let removal = json!({"id":id, "review":original[0]["removal_review"]});
    let before = original[0]["tools"][0]["access_id"].clone();
    assert!(before.is_string());
    // Signing out removes the tokens; it needs a sign-in again.
    ctx.call("mcp.sign_out", json!({ "id": id })).await.unwrap();
    assert!(agent.tool("mcp.notes.lookup").await.is_err());
    let e = ctx.call("mcp.test", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired);
    assert!(agent.tool("mcp.notes.lookup").await.is_err());
    let open = ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap();
    browse(open["open_url"].as_str().unwrap()).await;
    assert!(ready(&ctx, &id).await);
    {
        let server = st.lock().unwrap();
        assert_eq!(server.registered.len(), 2);
        assert_eq!(server.client_ids, ["client-1", "client-2"]);
    }
    let after = ctx.call("mcp.list", json!({})).await.unwrap()[0]["tools"][0]["access_id"].clone();
    assert!(after.is_string());
    assert_ne!(before, after);
    assert_eq!(ctx.call("mcp.remove", removal).await.unwrap_err().code, Code::Conflict);
    assert_eq!(agent.tool("mcp.notes.lookup").await.unwrap().effect, Effect::Fetch);
    let changed = ctx.call("mcp.client_set", json!({"id": id, "client_id": "different"})).await.unwrap();
    assert_eq!(changed["signed_in"], false);
    assert!(agent.tool("mcp.notes.lookup").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_expired_token_is_refreshed_once_and_a_refused_refresh_asks_to_sign_in_again() {
    let (st, base) = stand(600).await;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({ "name": "notes", "transport": { "kind": "http", "url": format!("{base}/mcp") } }),
        )
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    let open =
        ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap()["open_url"].as_str().unwrap().to_string();
    browse(&open).await;
    assert!(ready(&ctx, &id).await);
    let first = st.lock().unwrap().access.clone();
    assert_eq!(first.len(), 1);

    k.clock().advance(11 * 60 * 1000);
    let t = ctx.call("mcp.test", json!({ "id": id })).await.unwrap();
    assert_eq!(t["state"], "ready", "{t}");
    {
        let s = st.lock().unwrap();
        assert_eq!(s.access.len(), 2, "one refresh");
        assert_eq!(s.seen.last().unwrap(), s.access.last().unwrap(), "the new token is the one used");
    }

    // The server forgets the refresh token: the owner must sign in again, nothing else is tried.
    st.lock().unwrap().refresh.clear();
    k.clock().advance(11 * 60 * 1000);
    let e = ctx.call("mcp.test", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, Code::AuthRequired, "{e:?}");
    assert!(e.message.contains("expired"), "{}", e.message);
    assert_eq!(ctx.call("mcp.list", json!({})).await.unwrap()[0]["signed_in"], false);
    assert!(testkit::agent(&k, "agent_n").tool("mcp.notes.lookup").await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_return_with_the_wrong_state_or_a_second_time_does_nothing() {
    let (st, base) = stand(3600).await;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({ "name": "notes", "transport": { "kind": "http", "url": format!("{base}/mcp") } }),
        )
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    let mut signals = k.signals();
    let reply = ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap();
    let request = reply["return_id"].as_str().unwrap();
    let open = reply["open_url"].as_str().unwrap().to_string();
    assert!(request.starts_with("return_") && !open.contains(request));
    let u = url::Url::parse(&open).unwrap();
    let q: HashMap<_, _> = u.query_pairs().into_owned().collect();
    let back = &q["redirect_uri"];
    let page = reqwest::get(format!("{back}?code=forged&state=nope")).await.unwrap().text().await.unwrap();
    assert!(page.contains("did not finish"), "{page}");
    assert!(st.lock().unwrap().access.is_empty());
    assert!(!std::iter::from_fn(|| signals.try_recv().ok()).any(|s| s.kind == "mcp_signed_in"));
    // The real one still works, once.
    let page = browse(&open).await;
    assert!(page.contains("Connected"), "{page}");
    let replay = reqwest::get(format!("{back}?code=code1&state={}", q["state"])).await;
    if let Ok(r) = replay {
        assert!(!r.text().await.unwrap().contains("Connected"));
    }
    assert!(ready(&ctx, &id).await);
    assert_eq!(st.lock().unwrap().access.len(), 1);
    let returns: Vec<_> =
        std::iter::from_fn(|| signals.try_recv().ok()).filter(|s| s.kind == "mcp_signed_in").collect();
    assert_eq!(returns.len(), 1);
    assert_eq!(returns[0].channel, id);
    assert_eq!(returns[0].workspace_id.as_deref(), Some(ctx.workspace().unwrap()));
    let list = ctx.call("mcp.list", json!({})).await.unwrap();
    assert_eq!(returns[0].data, json!({"return_id":request, "updated_at":list[0]["updated_at"]}));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_points_the_sign_in_somewhere_unsafe_gets_nothing() {
    let (st, base) = stand(3600).await;
    // The server says its sign-in server is a plain-http address somewhere else.
    st.lock().unwrap().authorization_server = Some("http://169.254.169.254".into());
    let k = kernel(None).await;
    hub(&k).allow_private.store(false, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({ "name": "notes", "transport": { "kind": "http", "url": format!("{base}/mcp") } }),
        )
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    let e = ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, Code::Denied, "{e:?}");
    assert!(st.lock().unwrap().registered.is_empty() && st.lock().unwrap().access.is_empty());
    let l = ctx.call("mcp.list", json!({})).await.unwrap().to_string();
    assert!(!l.contains("access"), "{l}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_on_this_computer_cannot_be_signed_in_to() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let s = ctx
        .call("mcp.add", json!({ "name": "local", "transport": { "kind": "stdio", "command": "true" } }))
        .await
        .unwrap();
    let e = ctx.call("mcp.sign_in", json!({ "id": s["id"] })).await.unwrap_err();
    assert_eq!(e.code, Code::InvalidInput);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_with_no_sign_up_uses_the_app_the_owner_registered_and_keeps_its_secret_in_the_vault() {
    let (st, base) = stand(3600).await;
    st.lock().unwrap().by_hand = true;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call(
            "mcp.add",
            json!({ "name": "notes", "transport": { "kind": "http", "url": format!("{base}/mcp") } }),
        )
        .await
        .unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    let e = ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, Code::Missing, "{e:?}");
    assert_eq!(e.data.as_ref().unwrap()["need"], "client_registration");

    let s = ctx
        .call("mcp.client_set", json!({ "id": id, "client_id": "mine", "client_secret": "s3cret" }))
        .await
        .unwrap();
    assert_eq!(s["own_client"], true);
    assert!(!s.to_string().contains("s3cret"));
    assert!(!in_db(&k, "s3cret"), "the secret is only in the vault");
    let open =
        ctx.call("mcp.sign_in", json!({ "id": id })).await.unwrap()["open_url"].as_str().unwrap().to_string();
    assert!(browse(&open).await.contains("Connected"));
    assert!(ready(&ctx, &id).await);
    assert_eq!(st.lock().unwrap().client_ids, ["mine"]);
    // Refresh carries the secret too.
    k.clock().advance(2 * 3_600_000);
    let t = ctx.call("mcp.test", json!({ "id": id })).await.unwrap();
    assert_eq!(t["state"], "ready", "{t}");
    assert_eq!(t["signed_in"], true);
    assert!(!ctx.call("mcp.list", json!({})).await.unwrap().to_string().contains("s3cret"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_switched_off_is_not_started_and_its_tools_are_not_offered() {
    let k = kernel(None).await;
    let ctx = testkit::owner(&k);
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/mcp_server.py");
    let s = ctx.call("mcp.add", json!({ "name": "notes", "transport": { "kind": "stdio", "command": "python3", "args": [script] } })).await.unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    ctx.call("mcp.test", json!({ "id": id })).await.unwrap();
    let agent = testkit::agent(&k, "agent_n");
    assert!(agent.tool("mcp.notes.lookup").await.is_ok());
    let off = ctx.call("mcp.set_enabled", json!({ "id": id, "enabled": false })).await.unwrap();
    assert_eq!(off["enabled"], false);
    assert_eq!(ctx.call("mcp.sign_in", json!({"id": id})).await.unwrap_err().code, Code::NotAllowedNow);
    assert!(agent.tool("mcp.notes.lookup").await.is_err());
    assert!(agent.call("mcp.notes.lookup", json!({ "word": "x" })).await.is_err());
    let e = ctx.call("mcp.test", json!({ "id": id })).await.unwrap_err();
    assert_eq!(e.code, Code::NotAllowedNow, "{e:?}");
    ctx.call("mcp.set_enabled", json!({ "id": id, "enabled": true })).await.unwrap();
    assert_eq!(ctx.call("mcp.test", json!({ "id": id })).await.unwrap()["state"], "ready");
    assert!(agent.tool("mcp.notes.lookup").await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn late_sign_in_cannot_reconnect_a_server_after_it_was_switched_off_and_on() {
    let (st, base) = stand(3600).await;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let s = ctx
        .call("mcp.add", json!({"name":"notes","transport":{"kind":"http","url":format!("{base}/mcp")}}))
        .await
        .unwrap();
    let id = &s["id"];
    let start = Arc::new(Notify::new());
    let resume = Arc::new(Notify::new());
    st.lock().unwrap().pause = Some((start.clone(), resume.clone()));
    let mut signals = k.signals();
    let open = ctx.call("mcp.sign_in", json!({"id":id})).await.unwrap();
    let browser = tokio::spawn(async move { browse(open["open_url"].as_str().unwrap()).await });
    tokio::time::timeout(std::time::Duration::from_secs(5), start.notified()).await.unwrap();
    for enabled in [false, true] {
        ctx.call("mcp.set_enabled", json!({"id":id,"enabled":enabled})).await.unwrap();
    }
    resume.notify_one();
    assert!(!browser.await.unwrap().contains("Connected"));
    assert!(!std::iter::from_fn(|| signals.try_recv().ok()).any(|s| s.kind == "mcp_signed_in"));
    assert_eq!(ctx.call("mcp.list", json!({})).await.unwrap()[0]["signed_in"], false);
    assert!(testkit::agent(&k, "agent_n").tool("mcp.notes.lookup").await.is_err());
    k.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn named_accounts_keep_separate_credentials_receipts_and_workflow_targets() {
    let (st, base) = stand(3600).await;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let parent = ctx
        .call(
            "mcp.add",
            json!({"name":"Notes","transport":{
                "kind":"http","url":format!("{base}/mcp"), "headers":{"Authorization":"Bearer parent-only"}
            }}),
        )
        .await
        .unwrap();
    let account = |label: &str, token: &str| json!({"id":parent["id"],"label":label,"token":token});
    let first = account("Team", "first-only");
    let second = account("Personal", "second-only");
    st.lock().unwrap().access = vec!["first-only".into(), "second-only".into(), "new-only".into()];
    assert!(testkit::agent(&k, "worker").call("mcp.add_account", first.clone()).await.is_err());
    let a = ctx.call("mcp.add_account", first).await.unwrap();
    assert_eq!(a["account_of"], parent["id"]);
    assert_eq!(a["title"], "Notes · Team");
    assert!(ctx.call("mcp.add_account", account("team", "new-only")).await.is_err());
    assert!(ctx.call("mcp.add_account", json!({"id":a["id"],"label":"Other"})).await.is_err());
    let b = ctx.call("mcp.add_account", second).await.unwrap();
    let id = json!({"id":a["id"]});
    for op in ["mcp.sign_in", "mcp.sign_out"] {
        assert!(ctx.call(op, id.clone()).await.is_err());
    }
    let a = ctx.call("mcp.test", id.clone()).await.unwrap();
    let b = ctx.call("mcp.test", json!({"id":b["id"]})).await.unwrap();
    let old = a["tools"][0]["tool"].as_str().unwrap();
    let personal = b["tools"][0]["tool"].as_str().unwrap();
    assert_ne!(old, personal);
    assert_ne!(a["tools"][0]["access_id"], b["tools"][0]["access_id"]);
    let args = json!({"word":"example"});
    for (tool, token, title) in
        [(old, "first-only", "Notes · Team"), (personal, "second-only", "Notes · Personal")]
    {
        let (_, facts) = ctx.facts(tool, &args).await.unwrap();
        assert_eq!(facts.summary, Some(format!("Use lookup on {title}")));
        let result = ctx.call(tool, args.clone()).await.unwrap();
        assert_eq!(result["server"], title);
        assert_eq!(st.lock().unwrap().seen.last().unwrap(), token);
        assert!(in_db(&k, &format!("Use lookup on {title}")));
        assert!(!in_db(&k, token));
        assert!(!ctx.call("mcp.list", json!({})).await.unwrap().to_string().contains(token));
    }
    ctx.call("mcp.set_enabled", json!({"id":a["id"],"enabled":false})).await.unwrap();
    assert!(ctx.call(old, args.clone()).await.is_err());
    ctx.call("mcp.remove", id).await.unwrap();
    // Neither a reused label nor typing the old machine name as an ordinary server can
    // reconnect an old workflow. The second account stays independent.
    let fresh = ctx.call("mcp.add_account", account("Team", "new-only")).await.unwrap();
    let fresh = ctx.call("mcp.test", json!({"id":fresh["id"]})).await.unwrap();
    let replacement = fresh["tools"][0]["tool"].as_str().unwrap();
    assert_ne!(replacement, old);
    let ordinary = ctx
        .call("mcp.add", json!({"name":a["name"],"transport":{"kind":"http","url":format!("{base}/mcp")}}))
        .await
        .unwrap();
    assert_ne!(ordinary["name"], a["name"]);
    assert!(ctx.call(old, args.clone()).await.is_err());
    ctx.call(replacement, args).await.unwrap();
    assert_eq!(st.lock().unwrap().seen.last().unwrap(), "new-only");
    ctx.call(personal, json!({"word":"another"})).await.unwrap();
    let state = st.lock().unwrap();
    assert_eq!(state.seen.last().unwrap(), "second-only");
    assert_eq!(state.unauthenticated, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn named_account_never_runs_anonymously_or_rebinds_after_a_fresh_login() {
    let (st, base) = stand(3600).await;
    let k = kernel(None).await;
    hub(&k).allow_private.store(true, std::sync::atomic::Ordering::Relaxed);
    let ctx = testkit::owner(&k);
    let parent = ctx
        .call("mcp.add", json!({"name":"Notes","transport":{"kind":"http","url":format!("{base}/mcp")}}))
        .await
        .unwrap();
    let account = ctx.call("mcp.add_account", json!({"id":parent["id"],"label":"Team"})).await.unwrap();
    let id = account["id"].as_str().unwrap();
    let input = json!({"id":id});
    assert_eq!(ctx.call("mcp.test", input.clone()).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(st.lock().unwrap().unauthenticated, 0);
    let login = || async {
        let r = ctx.call("mcp.sign_in", input.clone()).await.unwrap();
        assert!(browse(r["open_url"].as_str().unwrap()).await.contains("Connected"));
        assert!(ready(&ctx, id).await);
        ctx.call("mcp.test", input.clone()).await.unwrap()
    };
    let first = login().await;
    let old = first["tools"][0]["tool"].as_str().unwrap();
    ctx.call("mcp.classify", json!({"id":id,"tool":old,"effect":"fetch"})).await.unwrap();
    assert!(ctx.call("mcp.sign_in", input.clone()).await.is_err());
    ctx.call("mcp.sign_out", input.clone()).await.unwrap();
    let count = st.lock().unwrap().unauthenticated;
    assert_eq!(ctx.call("mcp.test", input.clone()).await.unwrap_err().code, Code::AuthRequired);
    assert_eq!(st.lock().unwrap().unauthenticated, count);
    let second = login().await;
    assert_ne!(second["tools"][0]["tool"], old);
    assert_eq!(second["tools"][0]["classified"], false);
    assert!(ctx.call(old, json!({"word":"example"})).await.is_err());
}

#[tokio::test]
async fn adding_an_account_is_reserved_for_the_owner_at_every_level() {
    use chausar_kernel::{Actor, Autonomy, Reach, Role};
    let k = kernel(None).await;
    let ws = testkit::first_workspace(&k);
    let owner = testkit::owner(&k);
    let parent = owner
        .call(
            "mcp.add",
            json!({"name":"Notes","transport":{"kind":"http","url":"https://example.invalid/mcp"}}),
        )
        .await
        .unwrap();
    let input = json!({"id":parent["id"],"label":"Team","token":"made-up-value"});
    for level in [Autonomy::Suggest, Autonomy::Prepare, Autonomy::WithinLimits, Autonomy::Autonomous] {
        let by = Actor::Workflow {
            workflow_id: "wfl_1".into(),
            run_id: "run_1".into(),
            step: None,
            reach: Some(Reach { autonomy: level, agents: vec!["worker".into()], tools: None, author: None }),
        };
        let person = Actor::Person { device_id: "dev_1".into(), role: Role::Member };
        for actor in [k.ctx(by, Some(&ws)), k.ctx(person, Some(&ws)), testkit::agent(&k, "worker")] {
            let err = actor.call("mcp.add_account", input.clone()).await.unwrap_err();
            assert!(matches!(err.code, Code::NotFound | Code::Denied), "{err:?}");
        }
    }
    assert_eq!(owner.call("mcp.list", json!({})).await.unwrap().as_array().unwrap().len(), 1);
    assert!(!in_db(&k, "made-up-value"));
}
