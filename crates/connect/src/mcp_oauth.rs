//! Signing in to a remote MCP server the way the MCP authorization rules say:
//! the server names its authorization server (protected resource metadata, RFC 9728), the
//! authorization server describes itself (RFC 8414), Chausar registers itself there (RFC 7591),
//! the owner signs in in their browser with PKCE (RFC 7636) and a loopback return address
//! (RFC 8252), and the token is tied to this server (`resource`, RFC 8707).
//!
//! Everything the server says about where to go is outside text: every address is checked
//! (`chausar_net`: public places only, or the server's own host the owner typed), must be
//! encrypted unless it is that same host, and nothing secret goes anywhere else. Tokens live in
//! the vault only; the database keeps the client id and when the token expires.

pub(crate) mod device;
pub(crate) mod event_grant;

use crate::hub::Hub;
use crate::mcp::{self, McpServer, Transport, restrictions::Live};
use axum::extract::{Query, State};
use axum::response::Html;
use base64::Engine;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Ctx, Error, Ms, Result, SECOND, Secret};
use rand::Rng;
use reqwest::Method;
use reqwest::header::{ACCEPT, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// How long the owner has to sign in before the return address stops listening.
const WINDOW: Duration = Duration::from_secs(600);

/// What is kept in the database about a sign-in. Nothing here is secret.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Stored {
    pub client_id: String,
    pub token_endpoint: String,
    /// The server the token is for.
    pub resource: String,
    pub expires_at: Option<Ms>,
}

fn vault_key(id: &str, what: &str) -> String {
    format!("mcp:{id}:{what}")
}

fn stored(ctx: &Ctx, id: &str) -> Result<Option<Stored>> {
    let raw: Option<String> =
        ctx.read(|c| Ok(c.query_row("SELECT oauth FROM mcp_servers WHERE id=?", [id], |r| r.get(0))?))?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()))
}

pub fn signed_in(c: &chausar_kernel::rusqlite::Connection, id: &str) -> bool {
    c.query_row("SELECT oauth IS NOT NULL FROM mcp_servers WHERE id=?", [id], |r| r.get(0)).unwrap_or(false)
}

fn guard(ctx: &Ctx, server: &Url) -> chausar_net::Guard {
    // The host the owner typed is theirs to reach; anything else must be public.
    let host = server.host_str().unwrap_or_default();
    let named = match server.port() {
        Some(p) => format!("{host}:{p}"),
        None => host.to_string(),
    };
    let allow_private =
        ctx.k.ext::<Hub>().is_some_and(|h| h.allow_private.load(std::sync::atomic::Ordering::Relaxed));
    chausar_net::Guard { allowed_hosts: vec![named], allow_private }
}

fn same_place(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// An address the server named: encrypted, or the server's own place.
fn named(raw: &str, server: &Url, what: &str) -> Result<Url> {
    let u = Url::parse(raw).map_err(|_| refuse(what))?;
    if u.scheme() != "https" && !(u.scheme() == "http" && same_place(&u, server)) {
        return Err(refuse(what));
    }
    // A code, token or client secret goes there: never over plain http beyond this computer.
    chausar_net::secret::may_carry(&u)?;
    Ok(u)
}
fn refuse(what: &str) -> Error {
    Error::new(Code::Denied, format!("The server sent an unsafe {what}, so nothing was sent there."))
        .recovery("Sign-in only goes to encrypted addresses, or to the server's own address.")
}

async fn fetch(ctx: &Ctx, live: &Live, server: &Url, r: chausar_net::Request) -> Result<chausar_net::Answer> {
    live.check()?;
    chausar_net::send(r, &guard(ctx, server)).await
}

async fn get_json(ctx: &Ctx, live: &Live, server: &Url, url: Url) -> Result<Option<Value>> {
    let mut r = chausar_net::Request::get(url);
    r.headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    r.max_bytes = 256 * 1024;
    let a = fetch(ctx, live, server, r).await?;
    Ok((a.status == 200).then(|| serde_json::from_slice(&a.body).ok()).flatten())
}

async fn post_form(
    ctx: &Ctx,
    live: &Live,
    server: &Url,
    url: Url,
    form: &[(&str, &str)],
) -> Result<(u16, Value)> {
    let body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
    post(ctx, live, server, url, "application/x-www-form-urlencoded", body).await
}
async fn post(
    ctx: &Ctx,
    live: &Live,
    server: &Url,
    url: Url,
    kind: &'static str,
    body: String,
) -> Result<(u16, Value)> {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
    let r = chausar_net::Request {
        method: Method::POST,
        url,
        headers,
        body: Some(body.into_bytes()),
        timeout: Duration::from_secs(30),
        max_bytes: 256 * 1024,
    };
    let a = fetch(ctx, live, server, r).await?;
    Ok((a.status, serde_json::from_slice(&a.body).unwrap_or(Value::Null)))
}

/// Where to sign in, learned from the server.
struct Found {
    authorize: Url,
    token: Url,
    register: Option<Url>,
    scopes: Vec<String>,
}

async fn discover(ctx: &Ctx, live: &Live, server: &Url, legacy_sse: bool) -> Result<Found> {
    // 1. An unauthenticated call: a server that wants a sign-in answers 401 and may say where its
    //    metadata is.
    let timeout = Duration::from_secs(20);
    let (status, headers) = if legacy_sse {
        let addresses = chausar_net::resolve(server, &guard(ctx, server)).await?;
        live.check()?;
        let answer = chausar_net::pinned(server, &addresses, timeout)?
            .get(server.clone())
            .header(ACCEPT, "text/event-stream")
            .send()
            .await
            .map_err(|_| {
                Error::unavailable(format!("Could not reach {}.", server.host_str().unwrap_or_default()))
            })?;
        // A public SSE stream may never end. The challenge is in the response headers.
        (answer.status().as_u16(), answer.headers().clone())
    } else {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/event-stream"));
        let probe = chausar_net::Request {
            method: Method::POST,
            url: server.clone(),
            headers,
            body: Some(br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#.to_vec()),
            timeout,
            max_bytes: 64 * 1024,
        };
        let answer = fetch(ctx, live, server, probe).await?;
        (answer.status, answer.headers)
    };
    let hint = headers
        .get("www-authenticate")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.split("resource_metadata=\"").nth(1))
        .and_then(|h| h.split('"').next())
        .map(str::to_string);
    let origin = server.origin().ascii_serialization();
    let mut candidates: Vec<String> = hint.into_iter().collect();
    candidates.push(format!(
        "{origin}/.well-known/oauth-protected-resource{}",
        server.path().trim_end_matches('/')
    ));
    candidates.push(format!("{origin}/.well-known/oauth-protected-resource"));
    let mut resource = None;
    for c in candidates {
        let Ok(u) = named(&c, server, "address for the server's details") else { continue };
        if let Some(v) = get_json(ctx, live, server, u).await? {
            resource = Some(v);
            break;
        }
    }
    if resource.is_none() && status != 401 {
        return Err(Error::invalid("This server does not ask for a sign-in.")
            .recovery("Add it with a key in a header instead, or check the address."));
    }
    // 2. The authorization server: the one the server names, else the server's own place.
    let issuer = resource
        .as_ref()
        .and_then(|r| r["authorization_servers"].as_array())
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .map(|s| named(s, server, "sign-in server"))
        .transpose()?
        .unwrap_or_else(|| Url::parse(&origin).unwrap_or_else(|_| server.clone()));
    let base = issuer.origin().ascii_serialization();
    let path = issuer.path().trim_end_matches('/');
    let mut meta = None;
    for c in [
        format!("{base}/.well-known/oauth-authorization-server{path}"),
        format!("{base}/.well-known/openid-configuration{path}"),
    ] {
        if let Some(v) =
            get_json(ctx, live, server, Url::parse(&c).map_err(|_| refuse("sign-in server"))?).await?
        {
            meta = Some(v);
            break;
        }
    }
    let meta = meta.ok_or_else(|| {
        Error::unavailable("The server's sign-in service did not describe itself.")
            .recovery("Try again later, or ask whoever runs the server.")
    })?;
    if let Some(m) = meta["code_challenge_methods_supported"].as_array()
        && !m.iter().any(|x| x == "S256")
    {
        return Err(Error::invalid("The server's sign-in does not support the safe way Chausar signs in.")
            .recovery("Ask whoever runs the server to allow PKCE with S256."));
    }
    let pick = |k: &str, what: &str| -> Result<Url> {
        named(
            meta[k]
                .as_str()
                .ok_or_else(|| Error::unavailable("The sign-in service is missing an address."))?,
            server,
            what,
        )
    };
    let scopes = resource
        .as_ref()
        .and_then(|r| r["scopes_supported"].as_array())
        .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    Ok(Found {
        authorize: pick("authorization_endpoint", "sign-in address")?,
        token: pick("token_endpoint", "token address")?,
        register: meta["registration_endpoint"]
            .as_str()
            .map(|r| named(r, server, "registration address"))
            .transpose()?,
        scopes,
    })
}

fn random(n: usize) -> String {
    rand::rng().sample_iter(rand::distr::Alphanumeric).take(n).map(char::from).collect()
}

/// What the browser comes back with.
#[derive(Deserialize)]
struct Back {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

struct Flow {
    ctx: Ctx,
    // A local display request, independent of everything sent to the browser.
    return_id: Option<String>,
    started: std::time::Instant,
    server_id: String,
    live: Live,
    server: Url,
    state: String,
    verifier: Secret,
    redirect: String,
    client_id: String,
    client_secret: Option<Secret>,
    token: Url,
    used: std::sync::atomic::AtomicBool,
    stop: tokio_util::sync::CancellationToken,
}

/// Start a sign-in. Returns the address the owner opens in their browser; the server becomes
/// ready by itself when they come back.
pub async fn begin(ctx: &Ctx, hub: &Arc<Hub>, id: &str) -> Result<String> {
    begin_with_return(ctx, hub, id, None).await
}

pub(crate) async fn begin_with_return(
    ctx: &Ctx,
    hub: &Arc<Hub>,
    id: &str,
    return_id: Option<String>,
) -> Result<String> {
    let ws = ctx.workspace()?.to_string();
    let s = ctx.read(|db| mcp::get(db, &ws, id))?;
    s.ensure_enabled()?;
    s.check_login_method()?;
    let Transport::Http { url, legacy_sse, .. } = &s.transport else {
        return Err(Error::invalid("Only a remote server (an address) can be signed in to.")
            .recovery("A program on this computer takes its key in its environment."));
    };
    let server = Url::parse(url).map_err(|_| Error::invalid("That server address is not a web address."))?;
    let live = Live::new(ctx, &s);
    let found = discover(ctx, &live, &server, *legacy_sse).await?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| Error::unavailable("Could not open a local port for the sign-in.").detail(e))?;
    let redirect = format!("http://127.0.0.1:{}/callback", listener.local_addr()?.port());
    // An app the owner registered by hand wins; otherwise Chausar signs itself up.
    let own: Option<String> =
        ctx.read(|c| Ok(c.query_row("SELECT client_id FROM mcp_servers WHERE id=?", [id], |r| r.get(0))?))?;
    let client_id = match own {
        Some(c) => c,
        None => {
            let Some(register) = found.register.clone() else {
                return Err(Error::new(
                    Code::Missing,
                    format!("{} cannot sign Chausar up by itself.", s.title),
                )
                .recovery("Register an app with it, then paste its client id here.")
                .data(json!({ "need": "client_registration", "mcp_server": id })));
            };
            let body = json!({
                "client_name": "Chausar",
                "redirect_uris": [redirect],
                "grant_types": ["authorization_code", "refresh_token"],
                "response_types": ["code"],
                "token_endpoint_auth_method": "none",
            });
            let (status, reg) =
                post(ctx, &live, &server, register, "application/json", body.to_string()).await?;
            reg["client_id"]
                .as_str()
                .filter(|_| (200..300).contains(&status))
                .map(str::to_string)
                .ok_or_else(|| {
                    Error::unavailable(format!("{} did not accept Chausar's sign-up.", s.title))
                        .recovery("Try again later, or ask whoever runs the server.")
                })?
        }
    };
    let client_id = client_id.as_str();
    let client_secret = ctx.k.vault().get(&vault_key(id, "client_secret"))?;
    let verifier = random(64);
    let challenge =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random(32);
    let mut open = found.authorize.clone();
    {
        let mut q = open.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", client_id)
            .append_pair("redirect_uri", &redirect)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("resource", server.as_str());
        if !found.scopes.is_empty() {
            q.append_pair("scope", &found.scopes.join(" "));
        }
    }
    live.check()?;
    let stop = device::Login::replace(hub, id);
    let flow = Arc::new(Flow {
        ctx: ctx.clone(),
        return_id,
        started: std::time::Instant::now(),
        server_id: id.to_string(),
        live,
        server,
        state,
        verifier: Secret::new(verifier),
        redirect,
        client_id: client_id.to_string(),
        client_secret,
        token: found.token,
        used: Default::default(),
        stop: stop.clone(),
    });
    let app =
        axum::Router::new().route("/callback", axum::routing::get(callback)).with_state((flow, hub.clone()));
    let k = ctx.k.stopping();
    tokio::spawn(async move {
        let serve = axum::serve(listener, app).with_graceful_shutdown(async move {
            tokio::select! {
                _ = stop.cancelled() => {}
                _ = k.cancelled() => {}
                _ = tokio::time::sleep(WINDOW) => {}
            }
        });
        let _ = serve.await;
    });
    Ok(open.to_string())
}

async fn callback(State((f, hub)): State<(Arc<Flow>, Arc<Hub>)>, Query(q): Query<Back>) -> Html<String> {
    let page = crate::oauth::page;
    // Only the sign-in this owner began, once.
    if q.state.as_deref() != Some(f.state.as_str()) {
        return page(
            "Sign-in did not finish",
            "This link is not the one Chausar started. Go back to Chausar and try again.",
        );
    }
    if f.used.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return page(
            "Sign-in did not finish",
            "This sign-in link has already been used. Go back to Chausar and try again.",
        );
    }
    let _close = f.stop.clone().drop_guard();
    if f.stop.is_cancelled() {
        return page("Sign-in was cancelled", "Nothing was connected. You can close this tab.");
    }
    if q.error.is_some() {
        return page("Sign-in was cancelled", "Nothing was connected. You can close this tab.");
    }
    let Some(code) = q.code else {
        return page("Sign-in did not finish", "No code came back. Go back to Chausar and try again.");
    };
    match exchange(&f, &hub, &code).await {
        Ok(()) => page("Connected", "You can close this tab and go back to Chausar."),
        Err(e) => {
            page("Sign-in did not finish", &format!("{} {}", e.message, e.recovery.unwrap_or_default()))
        }
    }
}

async fn exchange(f: &Flow, hub: &Arc<Hub>, code: &str) -> Result<()> {
    let mut form = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", f.redirect.as_str()),
        ("client_id", f.client_id.as_str()),
        ("code_verifier", f.verifier.expose()),
        ("resource", f.server.as_str()),
    ];
    if let Some(s) = &f.client_secret {
        form.push(("client_secret", s.expose()));
    }
    let (status, v) = post_form(&f.ctx, &f.live, &f.server, f.token.clone(), &form).await?;
    let row = Stored {
        client_id: f.client_id.clone(),
        token_endpoint: f.token.to_string(),
        resource: f.server.to_string(),
        expires_at: None,
    };
    keep(&f.ctx, &f.server_id, row, SignIn::Browser(&f.stop), status, &v)?;
    // Start from a clean connection, then see what it offers: that is what makes it ready.
    hub.mcp.stop(&f.server_id).await;
    hub.mcp.retry_now(&f.server_id);
    let ready = mcp::refresh(&f.ctx, hub, &f.server_id).await?;
    // Only a completed browser request may bring its waiting desk forward.
    // A later check, reconnect or replay of the event history must never do so.
    if let Some(request) = &f.return_id
        && ready.signed_in
        && !f.stop.is_cancelled()
        && f.started.elapsed() < WINDOW
    {
        f.ctx.k.signal(
            Some(&ready.workspace_id),
            &ready.id,
            "mcp_signed_in",
            json!({ "return_id": request, "updated_at": ready.updated_at }),
        );
    }
    Ok(())
}

enum SignIn<'a> {
    Refresh(i64),
    Browser(&'a tokio_util::sync::CancellationToken),
    Device(&'a device::Session),
}

/// Store a token answer: the secrets in the vault, the rest in the row.
fn keep(ctx: &Ctx, id: &str, mut row: Stored, sign_in: SignIn<'_>, status: u16, v: &Value) -> Result<()> {
    let access = v["access_token"].as_str().filter(|_| (200..300).contains(&status)).ok_or_else(|| {
        Error::new(Code::AuthRequired, "The server did not accept the sign-in.")
            .recovery("Start the sign-in again.")
    })?;
    let expires = v["expires_in"].as_i64().or_else(|| v["expires_in"].as_str()?.parse().ok());
    ctx.write(|tx| {
        let server = mcp::get(tx, ctx.workspace()?, id)?;
        server.ensure_enabled()?;
        if let SignIn::Device(session) = &sign_in {
            session.check(&server, tx.now)?;
        }
        if !matches!(&server.transport, Transport::Http { url, .. } if Url::parse(url).is_ok_and(|u| u.as_str() == row.resource))
            || matches!(sign_in, SignIn::Browser(flow) if flow.is_cancelled())
            || matches!(sign_in, SignIn::Refresh(epoch) if !server.signed_in || server.event_epoch != epoch)
        {
            return Err(Error::new(Code::AuthRequired, "The server did not accept the sign-in."));
        }
        let vault = ctx.k.vault();
        let fresh = !matches!(sign_in, SignIn::Refresh(_));
        let previous = if fresh { None } else { event_grant::source(ctx, tx, id)? };
        vault.put(tx, &vault_key(id, "token"), &Secret::new(access))?;
        if let Some(r) = v["refresh_token"].as_str() {
            vault.put(tx, &vault_key(id, "refresh"), &Secret::new(r))?;
        } else if fresh {
            // A new account cannot inherit the previous account's refresh token.
            vault.remove_prefix(tx, &vault_key(id, "refresh"))?;
        }
        event_grant::bind(ctx, tx, id, previous)?;
        // A fresh login may represent a different account. Token refresh
        // retains its tool grants, but a new sign-in must rediscover them.
        if fresh {
            server.check_login_method()?;
            tx.execute("UPDATE mcp_servers SET event_epoch=event_epoch+1 WHERE id=?", [id])?;
            if server.account_of.is_some() {
                // A fresh sign-in cannot prove it is the same account. Old
                // steps must stop until the owner selects this login again.
                tx.execute(
                    "UPDATE mcp_servers SET name=?, tools='[]', effects='{}' WHERE id=?",
                    params![mcp::accounts::namespace(), id],
                )?;
            } else {
                reset_access(tx, server)?;
            }
        }
        row.expires_at = expires.map(|s| tx.now.saturating_add(s.saturating_mul(SECOND)));
        tx.execute("UPDATE mcp_servers SET oauth=? WHERE id=?", params![serde_json::to_string(&row)?, id])?;
        Ok(())
    })
}

/// The access token to use now, and when it runs out. After a sign-in an expired token is
/// refreshed first; a server never signed in to has only what the owner stored by hand.
pub async fn token(ctx: &Ctx, s: &McpServer) -> Result<Option<(Secret, Option<Ms>)>> {
    let live = Live::new(ctx, s);
    live.check()?;
    let vault = ctx.k.vault();
    let Some(row) = stored(ctx, &s.id)? else {
        return Ok(vault.get(&vault_key(&s.id, "token"))?.map(|t| (t, None)));
    };
    if !matches!(&s.transport, Transport::Http { url, .. } if Url::parse(url).is_ok_and(|u| u.as_str() == row.resource))
    {
        return Err(s.require_sign_in());
    }
    let access = vault.get(&vault_key(&s.id, "token"))?;
    let now = ctx.k.now();
    if let (Some(a), true) = (&access, row.expires_at.is_none_or(|t| t > now + 60 * SECOND)) {
        return Ok(Some((a.clone(), row.expires_at)));
    }
    let again = || {
        Error::new(Code::AuthRequired, format!("The sign-in to {} has expired.", s.title))
            .recovery("Use sign in on this server in Connections.")
            .data(json!({ "mcp_server": s.id }))
    };
    let Some(refresh) = vault.get(&vault_key(&s.id, "refresh"))? else {
        return Err(mcp::reconnect::record(ctx, s, again(), true)?);
    };
    let Transport::Http { url, .. } = &s.transport else { return Err(again()) };
    let server = Url::parse(url).map_err(|_| again())?;
    let endpoint = named(&row.token_endpoint, &server, "token address")?;
    let secret = vault.get(&vault_key(&s.id, "client_secret"))?;
    let mut form = vec![
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh.expose()),
        ("client_id", row.client_id.as_str()),
        ("resource", row.resource.as_str()),
    ];
    if let Some(s) = &secret {
        form.push(("client_secret", s.expose()));
    }
    let (status, v) = post_form(ctx, &live, &server, endpoint.clone(), &form).await?;
    if !(200..300).contains(&status) || v["access_token"].as_str().is_none() {
        // A broken response, rate limit or network problem must not erase a grant.
        if status == 401
            || (status == 400 && matches!(v["error"].as_str(), Some("invalid_grant" | "invalid_client")))
        {
            return Err(mcp::reconnect::record(ctx, s, again(), true)?);
        }
        return Err(Error::unavailable(format!("{} could not refresh the sign-in.", s.title)));
    }
    keep(ctx, &s.id, row, SignIn::Refresh(s.event_epoch), status, &v)?;
    let after = stored(ctx, &s.id)?.and_then(|r| r.expires_at);
    Ok(vault.get(&vault_key(&s.id, "token"))?.map(|t| (t, after)))
}

// Keep the owner's description of what an unchanged tool does. Forget grants
// tied to an account. Discovery will assign new IDs once access is restored.
fn reset_access(tx: &chausar_kernel::db::Tx, mut s: McpServer) -> Result<()> {
    // Tools the owner did not choose or offer are remembered too.
    s.tools.append(&mut s.withheld);
    s.tools.append(&mut s.not_offered);
    for tool in &mut s.tools {
        tool.access_id = None;
    }
    tx.execute("UPDATE mcp_servers SET tools=? WHERE id=?", params![mcp::catalog::checked(&s.tools)?, s.id])?;
    Ok(())
}

pub(crate) fn forget_tokens(ctx: &Ctx, tx: &chausar_kernel::Tx, s: McpServer) -> Result<()> {
    ctx.k.vault().remove_prefix(tx, &vault_key(&s.id, "token"))?;
    ctx.k.vault().remove_prefix(tx, &vault_key(&s.id, "refresh"))?;
    if s.signed_in {
        tx.execute("UPDATE mcp_servers SET oauth=NULL WHERE id=?", [&s.id])?;
        reset_access(tx, s)?;
    }
    Ok(())
}

/// Forget the sign-in: tokens and what the row remembers.
pub fn sign_out(ctx: &Ctx, id: &str) -> Result<()> {
    ctx.write(|tx| {
        let s = mcp::get(tx, ctx.workspace()?, id)?;
        s.ensure_policy()?;
        if s.signed_in {
            let why = format!("{} needs you to sign in.", s.title);
            let saved = mcp::reconnect::diagnostic(&why, s.reconnect_epoch.as_deref())?;
            tx.execute("UPDATE mcp_servers SET last_error=? WHERE id=?", params![saved, id])?;
            tx.advance::<mcp::McpServerMachine>(id, mcp::McpServerEvent::Fail, Some(&why))?;
        }
        forget_tokens(ctx, tx, s)
    })
}

/// Use an app the owner registered with the server: its id is kept in the row, its secret only
/// in the vault. Signing in again afterwards uses it. An empty id goes back to signing up by itself.
pub fn set_client(ctx: &Ctx, id: &str, client_id: &str, client_secret: Option<&str>) -> Result<()> {
    let client_id = client_id.trim();
    ctx.write(|tx| {
        mcp::get(tx, ctx.workspace()?, id)?.ensure_policy()?;
        let v = ctx.k.vault();
        v.remove_prefix(tx, &vault_key(id, "client_secret"))?;
        if client_id.is_empty() {
            tx.execute("UPDATE mcp_servers SET client_id=NULL WHERE id=?", [id])?;
            return Ok(());
        }
        if let Some(s) = client_secret.map(str::trim).filter(|s| !s.is_empty()) {
            v.put(tx, &vault_key(id, "client_secret"), &Secret::new(s))?;
        }
        tx.execute("UPDATE mcp_servers SET client_id=? WHERE id=?", params![client_id, id])?;
        Ok(())
    })
}
