//! OAuth 2.0 for a desktop app: authorization code with PKCE and a loopback redirect (RFC 8252),
//! the device authorization grant (RFC 8628), and refresh with one refresh at a time per
//! connection.

use crate::connection::{self, Connection, secret_name};
use crate::connector::Conn;
use crate::hub::Hub;
use crate::manifest::{OauthSpec, SignInKind};
use axum::extract::{Query, State};
use axum::response::Html;
use base64::Engine;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Ctx, Error, Ms, Result, SECOND, Secret};
use rand::Rng;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

/// How long a browser sign-in may take before the loopback listener gives up.
const SIGN_IN_WINDOW: Duration = Duration::from_secs(600);

pub fn spec_for(c: &Connection, base: &OauthSpec) -> OauthSpec {
    let mut s = base.clone();
    if c.connector == crate::adapters::teams::ID {
        return s;
    }
    if let Some(o) = c.config.get("oauth") {
        let pick = |k: &str| o.get(k).and_then(Value::as_str).map(str::to_string);
        if let Some(v) = pick("authorize_url") {
            s.authorize_url = v;
        }
        if let Some(v) = pick("token_url") {
            s.token_url = v;
        }
        if let Some(v) = pick("device_url") {
            s.device_url = Some(v);
        }
    }
    s
}

pub fn pkce() -> (String, String) {
    let verifier: String =
        rand::rng().sample_iter(rand::distr::Alphanumeric).take(64).map(char::from).collect();
    let challenge =
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}
fn random_state() -> String {
    rand::rng().sample_iter(rand::distr::Alphanumeric).take(32).map(char::from).collect()
}

/// A browser sign-in that has not come back yet. Lives in memory only: after a restart the owner
/// starts again.
pub struct Pending {
    pub connection_id: String,
    pub workspace_id: String,
    pub verifier: Secret,
    pub redirect_uri: String,
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// Open a loopback listener and return the URL the owner opens in their browser.
pub async fn begin_browser(ctx: &Ctx, hub: &Arc<Hub>, c: &Connection, spec: &OauthSpec) -> Result<String> {
    let client_id = c
        .config
        .get("client_id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::invalid("Paste your OAuth client id first."))?
        .to_string();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| Error::unavailable("Could not open a local port for the sign-in.").detail(e))?;
    let port = listener.local_addr()?.port();
    // Entra registers localhost for a public desktop client and accepts a dynamic port.
    let host = if c.connector == crate::adapters::teams::ID { "localhost" } else { "127.0.0.1" };
    let redirect_uri = format!("http://{host}:{port}/callback");
    let (verifier, challenge) = pkce();
    let state = random_state();
    // Reopening the same link is fine. Starting again invalidates the previous tab.
    hub.pending().retain(|_, pending| pending.connection_id != c.id);
    hub.pending().insert(
        state.clone(),
        Pending {
            connection_id: c.id.clone(),
            workspace_id: c.workspace_id.clone(),
            verifier: Secret::new(verifier),
            redirect_uri: redirect_uri.clone(),
        },
    );
    let mut url = url::Url::parse(&spec.authorize_url)
        .map_err(|e| Error::invalid("The sign-in address is not valid.").detail(e))?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("response_type", "code")
            .append_pair("client_id", &client_id)
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", &spec.scopes.join(" "))
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        for (k, v) in &spec.extra {
            q.append_pair(k, v);
        }
    }
    let app = axum::Router::new().route("/callback", axum::routing::get(callback)).with_state((
        ctx.clone(),
        hub.clone(),
        state.clone(),
        c.id.clone(),
    ));
    let stop = tokio_util::sync::CancellationToken::new();
    hub.listeners().insert(state.clone(), stop.clone());
    let cleanup = hub.clone();
    let k = ctx.k.stopping();
    tokio::spawn(async move {
        let serve = axum::serve(listener, app).with_graceful_shutdown(async move {
            tokio::select! {
                _ = stop.cancelled() => {}
                _ = k.cancelled() => {}
                _ = tokio::time::sleep(SIGN_IN_WINDOW) => {}
            }
        });
        let _ = serve.await;
        cleanup.pending().remove(&state);
        cleanup.listeners().remove(&state);
    });
    Ok(url.to_string())
}

/// The small page the browser shows when it comes back from signing in.
pub(crate) fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        "<!doctype html><meta charset=utf-8><title>{title}</title><body style=\"font-family:system-ui;margin:4rem auto;max-width:32rem\"><h1 style=\"font-size:1.4rem\">{title}</h1><p>{body}</p></body>"
    ))
}

async fn callback(
    State((ctx, hub, expected, id)): State<(Ctx, Arc<Hub>, String, String)>,
    Query(q): Query<Callback>,
) -> Html<String> {
    let Some(state) = q.state.filter(|s| s == &expected) else {
        return page(
            "Sign-in did not finish",
            "The answer from the provider was incomplete. Go back to Chausar and try again.",
        );
    };
    let lock = hub.sign_in_lock(&id);
    let _attempt = lock.lock().await;
    let Some(p) = hub.pending().remove(&state) else {
        return page(
            "Sign-in did not finish",
            "This sign-in link has already been used or has expired. Go back to Chausar and try again.",
        );
    };
    if let Some(stop) = hub.listeners().remove(&state) {
        // Stop listening after this answer has been sent.
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            stop.cancel();
        });
    }
    let ctx = Ctx::clone(&ctx);
    let ws_ctx = ctx.k.ctx(ctx.actor.clone(), Some(&p.workspace_id));
    if q.error.is_some() {
        // The provider's free-form error text can contain account or credential details.
        connection::mark_problem(&ws_ctx, &p.connection_id, "Sign-in was cancelled", false);
        return page("Sign-in was cancelled", "Nothing was connected. You can close this tab.");
    }
    let Some(code) = q.code else {
        return page("Sign-in did not finish", "No code came back. Go back to Chausar and try again.");
    };
    match finish_code(&ws_ctx, &hub, &p.connection_id, &code, &p.verifier, &p.redirect_uri).await {
        Ok(_) => page("Connected", "You can close this tab and go back to Chausar."),
        Err(_) => page("Sign-in did not finish", "Check the account in Chausar and try again."),
    }
}

/// Exchange an authorization code, store the tokens and check the account.
pub async fn finish_code(
    ctx: &Ctx,
    hub: &Arc<Hub>,
    connection_id: &str,
    code: &str,
    verifier: &Secret,
    redirect_uri: &str,
) -> Result<Connection> {
    let c = ctx.read(|db| connection::get(db, ctx.workspace()?, connection_id))?;
    if c.state != connection::ConnectionState::SigningIn {
        return Err(Error::new(Code::NotAllowedNow, "This connection is not waiting for a sign-in."));
    }
    let spec = hub.oauth_spec(&c)?;
    let client_id = c.config.get("client_id").and_then(Value::as_str).unwrap_or_default().to_string();
    let mut form = vec![
        ("grant_type", "authorization_code".to_string()),
        ("code", code.to_string()),
        ("redirect_uri", redirect_uri.to_string()),
        ("client_id", client_id),
        ("code_verifier", verifier.expose().to_string()),
    ];
    if let Some(s) = ctx.k.vault().get(&secret_name(&c.id, "client_secret"))? {
        form.push(("client_secret", s.expose().to_string()));
    }
    let tokens = token_request(hub, &c, &spec.token_url, &form).await;
    match tokens {
        Ok(t) => {
            store_tokens(ctx, &c, &t)?;
            crate::signin::complete(ctx, hub, &c.id).await
        }
        Err(e) => {
            connection::mark_problem(ctx, &c.id, &e.message, false);
            Err(e)
        }
    }
}

async fn token_request(hub: &Hub, c: &Connection, url: &str, form: &[(&str, String)]) -> Result<Value> {
    let svc = hub.service_name(&c.connector);
    chausar_net::secret::may_carry_text(url)?;
    let r = hub
        .http
        .post(url)
        .header("accept", "application/json")
        .form(form)
        .send()
        .await
        .map_err(|e| crate::http::transport(&svc, e))?;
    let code = r.status().as_u16();
    let retry_after = r.headers().get("retry-after").and_then(|h| h.to_str().ok()?.trim().parse().ok());
    let body = r.text().await.map_err(|e| crate::http::transport(&svc, e))?;
    // JSON from most providers; form-encoded from some older ones.
    let v: Value = serde_json::from_str(&body).unwrap_or_else(|_| {
        let map: HashMap<String, String> =
            url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
        serde_json::to_value(map).unwrap_or(Value::Null)
    });
    // A missing token endpoint is neither an expired Gmail history nor a vanished
    // message. Let the poll retry with its original position.
    if c.connector == "gmail" && matches!(code, 404 | 410) {
        return Err(Error::unavailable("Google sign-in is unavailable. Try again later."));
    }
    if code == 429 || code >= 500 {
        return Err(crate::http::status(&svc, &c.connector, code, &body, retry_after));
    }
    // Errors come as 400/401, or (GitHub) as 200 with an `error` field.
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(Error::new(Code::AuthRequired, format!("{svc} did not accept the sign-in."))
            .recovery("Start the sign-in again.")
            .data(json!({ "connector": c.connector, "error": err }))
            .detail(v.get("error_description").and_then(Value::as_str).unwrap_or(err).to_string()));
    }
    if !(200..300).contains(&code) {
        return Err(crate::http::status(&svc, &c.connector, code, &body, retry_after));
    }
    Ok(v)
}

fn store_tokens(ctx: &Ctx, c: &Connection, t: &Value) -> Result<()> {
    let access = t
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::new(Code::AuthRequired, "The provider did not send an access token."))?;
    let expires_in = t.get("expires_in").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok()));
    let scopes: Option<Vec<String>> = t
        .get("scope")
        .and_then(Value::as_str)
        .map(|s| s.split([' ', ',']).filter(|x| !x.is_empty()).map(str::to_string).collect());
    ctx.write(|tx| {
        let current = connection::get(tx, &c.workspace_id, &c.id)?;
        if current.state != c.state || current.state == connection::ConnectionState::Removed {
            return Err(Error::new(
                Code::Conflict,
                "This connection changed during the check. Review it again.",
            ));
        }
        let v = ctx.k.vault();
        v.put(tx, &secret_name(&c.id, "access_token"), &Secret::new(access))?;
        if let Some(r) = t.get("refresh_token").and_then(Value::as_str) {
            v.put(tx, &secret_name(&c.id, "refresh_token"), &Secret::new(r))?;
        }
        let exp: Option<Ms> = expires_in.map(|s| tx.now + s * SECOND);
        tx.execute("UPDATE connections SET expires_at=? WHERE id=?", params![exp, c.id])?;
        if let Some(s) = &scopes {
            tx.execute(
                "UPDATE connections SET scopes=? WHERE id=?",
                params![serde_json::to_string(s)?, c.id],
            )?;
        }
        Ok(())
    })
}

/// The current access token, refreshing it first when it has expired (or when `force`, after
/// the provider rejected it). Only one refresh runs per connection; others wait and reuse it.
pub async fn access_token(c: &Conn, force: bool) -> Result<Secret> {
    match c.row.method {
        SignInKind::Oauth | SignInKind::DeviceCode => {}
        _ => return c.secret("token"),
    }
    let lock = c.hub.refresh_lock(&c.row.id);
    let _held = lock.lock().await;
    let ctx = &c.ctx;
    let row = ctx.read(|db| connection::get_any(db, &c.row.id))?;
    let now = ctx.k.now();
    let fresh = row.expires_at.is_none_or(|t| t > now + 60 * SECOND);
    let recently = c.hub.refreshed_recently(&row.id, now);
    if (fresh && !force) || (force && recently) {
        return c.secret("access_token");
    }
    let Some(refresh) = ctx.k.vault().get(&secret_name(&row.id, "refresh_token"))? else {
        if force || !fresh {
            connection::mark_problem(ctx, &row.id, "The sign-in has expired.", true);
            return Err(expired(&row.connector, &c.manifest.name));
        }
        return c.secret("access_token");
    };
    let spec = c.hub.oauth_spec(&row)?;
    let mut form = vec![
        ("grant_type", "refresh_token".to_string()),
        ("refresh_token", refresh.expose().to_string()),
        ("client_id", row.config.get("client_id").and_then(Value::as_str).unwrap_or_default().to_string()),
    ];
    if let Some(s) = ctx.k.vault().get(&secret_name(&row.id, "client_secret"))? {
        form.push(("client_secret", s.expose().to_string()));
    }
    match token_request(&c.hub, &row, &spec.token_url, &form).await {
        Ok(t) => {
            store_tokens(ctx, &row, &t)?;
            c.hub.mark_refreshed(&row.id, now);
            c.secret("access_token")
        }
        Err(e) if matches!(e.code, Code::AuthRequired | Code::InvalidInput) => {
            connection::mark_problem(ctx, &row.id, "The sign-in has expired.", true);
            Err(expired(&row.connector, &c.manifest.name).detail(e.detail.unwrap_or_default()))
        }
        Err(e) => Err(e),
    }
}

fn expired(connector: &str, name: &str) -> Error {
    Error::new(Code::AuthRequired, format!("The sign-in to {name} has expired."))
        .recovery("Open Connections and sign in again.")
        .data(json!({ "connector": connector }))
}

/// Start the device flow. Returns (verification URI, user code, expires_at, interval seconds).
pub async fn begin_device(ctx: &Ctx, hub: &Arc<Hub>, c: &Connection) -> Result<(String, String, Ms, i64)> {
    let spec = hub.oauth_spec(c)?;
    let device_url =
        spec.device_url.clone().ok_or_else(|| Error::invalid("This service has no device sign-in."))?;
    let client_id = c
        .config
        .get("client_id")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::invalid("Paste your OAuth client id first."))?;
    let v = token_request(
        hub,
        c,
        &device_url,
        &[("client_id", client_id.into()), ("scope", spec.scopes.join(" "))],
    )
    .await?;
    let code = v["device_code"]
        .as_str()
        .ok_or_else(|| Error::unavailable("The provider did not send a device code."))?;
    let user = v["user_code"].as_str().unwrap_or_default().to_string();
    let uri =
        v["verification_uri"].as_str().or(v["verification_url"].as_str()).unwrap_or_default().to_string();
    let num =
        |k: &str, d: i64| v.get(k).and_then(|x| x.as_i64().or_else(|| x.as_str()?.parse().ok())).unwrap_or(d);
    let interval = num("interval", 5);
    let expires = ctx.k.now() + num("expires_in", 900) * SECOND;
    ctx.write(|tx| {
        ctx.k.vault().put(tx, &secret_name(&c.id, "device_code"), &Secret::new(code))?;
        tx.enqueue(
            chausar_kernel::NewJob::new(
                &c.workspace_id,
                crate::signin::DEVICE_JOB,
                json!({ "connection_id": c.id, "interval": interval, "until": expires }),
            )
            .at(tx.now + interval * SECOND)
            .dedupe(format!("device:{}", c.id)),
        )?;
        Ok(())
    })?;
    Ok((uri, user, expires, interval))
}

pub enum DevicePoll {
    Pending { slow_down: bool },
    Done,
    Refused(String),
}

pub async fn poll_device(ctx: &Ctx, hub: &Arc<Hub>, connection_id: &str) -> Result<DevicePoll> {
    let c = ctx.read(|db| connection::get_any(db, connection_id))?;
    let spec = hub.oauth_spec(&c)?;
    let code = ctx
        .k
        .vault()
        .get(&secret_name(&c.id, "device_code"))?
        .ok_or_else(|| Error::invalid("The device sign-in was not started."))?;
    let form = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code".to_string()),
        ("device_code", code.expose().to_string()),
        ("client_id", c.config.get("client_id").and_then(Value::as_str).unwrap_or_default().to_string()),
    ];
    match token_request(hub, &c, &spec.token_url, &form).await {
        Ok(t) => {
            store_tokens(ctx, &c, &t)?;
            crate::signin::complete(ctx, hub, &c.id).await?;
            Ok(DevicePoll::Done)
        }
        Err(e) => {
            let kind =
                e.data.as_ref().and_then(|d| d.get("error")).and_then(Value::as_str).map(str::to_string);
            match kind.as_deref() {
                Some("authorization_pending") => Ok(DevicePoll::Pending { slow_down: false }),
                Some("slow_down") => Ok(DevicePoll::Pending { slow_down: true }),
                Some(other) => Ok(DevicePoll::Refused(other.to_string())),
                None if e.code.is_transient() => Ok(DevicePoll::Pending { slow_down: true }),
                None => Ok(DevicePoll::Refused(e.message)),
            }
        }
    }
}
