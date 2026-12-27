//! RFC 8628 for the GitHub MCP preset. Only the verification code reaches the
//! screen. A random handle identifies one panel's attempt. No poll runs on its
//! own, and closing the panel or restarting the engine forgets the device code.

use super::{SignIn, Stored, keep, post_form, random};
use crate::hub::Hub;
use crate::mcp::{self, McpServer, Transport};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Ms, Op, Result, SECOND, Secret, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use url::Url;

const RESOURCE: &str = "https://api.githubcopilot.com/mcp/";
const VERIFY: &str = "https://github.com/login/device";
const LIMIT: Ms = 900;
const TIMEOUT: Duration = Duration::from_secs(15);

pub(crate) struct Login {
    pub stop: CancellationToken,
    device: Option<Arc<Session>>,
}

impl Login {
    pub(super) fn replace(hub: &Hub, id: &str) -> CancellationToken {
        let stop = CancellationToken::new();
        let login = Self { stop: stop.clone(), device: None };
        if let Some(old) = hub.mcp.flows().insert(id.to_string(), login) {
            old.stop.cancel();
        }
        stop
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpDeviceStart {
    id: String,
    client_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpDeviceAttempt {
    id: String,
    attempt: String,
}

#[derive(Serialize, JsonSchema)]
struct McpDevicePrompt {
    attempt: String,
    verification_uri: String,
    user_code: String,
    expires_in: Ms,
    interval: Ms,
}

#[derive(Serialize, JsonSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
enum McpDeviceStatus {
    Pending { interval: Ms },
    Denied,
    Expired,
    Authorized,
}

struct Rate {
    next: Ms,
    interval: Ms,
}

pub(super) struct Session {
    attempt: String,
    workspace: String,
    namespace: String,
    parent: Option<String>,
    resource: String,
    endpoint: Url,
    client: String,
    code: Secret,
    expires: Ms,
    stop: CancellationToken,
    rate: tokio::sync::Mutex<Rate>,
}

fn changed() -> Error {
    Error::conflict("The tool server changed. Open it again.")
}

fn failed() -> Error {
    Error::unavailable("GitHub could not finish the device sign-in.")
        .recovery("Check the app client ID and try again.")
}

fn eligible(s: &McpServer) -> Result<&str> {
    s.ensure_enabled()?;
    s.check_login_method()?;
    if let Transport::Http { url, headers, legacy_sse: false } = &s.transport
        && headers.is_empty()
        && s.asking.is_none()
        && !s.signed_in
    {
        return Ok(url);
    }
    Err(changed())
}

impl Session {
    // Recheck inside the vault transaction as well as before each request.
    pub(super) fn check(&self, s: &McpServer, now: Ms) -> Result<()> {
        if self.stop.is_cancelled()
            || self.expires <= now
            || self.workspace != s.workspace_id
            || self.namespace != s.name
            || self.parent != s.account_of
            || eligible(s)? != self.resource
        {
            return Err(changed());
        }
        Ok(())
    }
}

fn owner(ctx: &Ctx, id: &str) -> Result<(Arc<Hub>, McpServer)> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can sign in to GitHub."));
    }
    let ws = ctx.workspace()?;
    Ok((crate::poll::hub(ctx)?, ctx.read(|db| mcp::get(db, ws, id))?))
}

// Neither an MCP server, a client field nor discovered metadata chooses an issuer.
// The in-process fixture override pairs *both* endpoints with a loopback MCP server.
fn issuer(hub: &Hub, resource: &str) -> Result<Url> {
    if let Some(base) = hub.base_override("github_mcp_fixture") {
        let url = Url::parse(&base).map_err(|_| changed())?;
        if url.scheme() == "http"
            && url.host_str() == Some("127.0.0.1")
            && url.origin().ascii_serialization() == base
            && resource == format!("{base}/mcp/")
        {
            return Ok(url);
        }
        return Err(changed());
    }
    if resource != RESOURCE && resource != RESOURCE.trim_end_matches('/') {
        return Err(changed());
    }
    Url::parse("https://github.com").map_err(|_| failed())
}

fn bounded(v: &Value, max: usize) -> Result<&str> {
    v.as_str()
        .filter(|s| !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_graphic()))
        .ok_or_else(failed)
}

fn seconds(v: &Value) -> Result<Ms> {
    v.as_i64().filter(|n| *n > 0).ok_or_else(failed)
}

async fn request(
    ctx: &Ctx,
    live: &super::Live,
    stop: &CancellationToken,
    resource: &str,
    url: &Url,
    form: &[(&str, &str)],
) -> Result<(u16, Value)> {
    let server = Url::parse(resource).map_err(|_| changed())?;
    tokio::select! {
        _ = stop.cancelled() => Err(changed()),
        reply = tokio::time::timeout(TIMEOUT, post_form(ctx, live, &server, url.clone(), form)) =>
            reply.map_err(|_| failed())?.map_err(|err| if err.code == Code::Denied { err } else { failed() }),
    }
}

async fn start(ctx: Ctx, input: McpDeviceStart) -> Result<McpDevicePrompt> {
    let (hub, s) = owner(&ctx, &input.id)?;
    let resource = eligible(&s)?;
    let base = issuer(&hub, resource)?;
    let client = input.client_id.trim();
    if client.is_empty()
        || client.len() > 128
        || !client.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(Error::invalid("Enter the client ID of a GitHub app with device flow enabled."));
    }
    let stop = Login::replace(&hub, &s.id);
    let guard = stop.clone().drop_guard();
    let started = ctx.k.now();
    let code_url = base.join("/login/device/code").map_err(|_| failed())?;
    let (status, v) = request(
        &ctx,
        &super::Live::new(&ctx, &s),
        &stop,
        resource,
        &code_url,
        &[("client_id", client), ("scope", "repo read:org")],
    )
    .await?;
    if status != 200 || v["verification_uri"] != VERIFY || v.get("error").is_some() {
        return Err(failed());
    }
    let user_code = bounded(&v["user_code"], 9)?;
    if user_code.len() != 9
        || !user_code
            .bytes()
            .enumerate()
            .all(|(i, b)| if i == 4 { b == b'-' } else { b.is_ascii_uppercase() || b.is_ascii_digit() })
    {
        return Err(failed());
    }
    let expires = started + seconds(&v["expires_in"])?.min(LIMIT) * SECOND;
    let interval = v.get("interval").map(seconds).transpose()?.unwrap_or(5).max(5);
    let now = ctx.k.now();
    let expires_in = (expires - now) / SECOND;
    if expires_in <= interval {
        return Err(failed());
    }
    let attempt = random(32);
    let session = Session {
        attempt: attempt.clone(),
        workspace: s.workspace_id.clone(),
        namespace: s.name.clone(),
        parent: s.account_of.clone(),
        resource: resource.to_string(),
        endpoint: base.join("/login/oauth/access_token").map_err(|_| failed())?,
        client: client.into(),
        code: Secret::new(bounded(&v["device_code"], 1024)?),
        expires,
        stop: stop.clone(),
        rate: tokio::sync::Mutex::new(Rate { next: now + interval * SECOND, interval }),
    };
    session.check(&ctx.read(|db| mcp::get(db, &s.workspace_id, &s.id))?, now)?;
    {
        let mut flows = hub.mcp.flows();
        let login = flows.get_mut(&s.id).filter(|_| !stop.is_cancelled()).ok_or_else(changed)?;
        login.device = Some(Arc::new(session));
    }
    // Release abandoned codes even when the screen disconnected without cancelling.
    let hub = Arc::downgrade(&hub);
    let stop = guard.disarm();
    tokio::spawn(async move {
        tokio::select! {
            _ = stop.cancelled() => return,
            _ = tokio::time::sleep(Duration::from_millis((expires - now) as u64)) => {}
        }
        if let Some(hub) = hub.upgrade() {
            let mut flows = hub.mcp.flows();
            if !stop.is_cancelled() {
                stop.cancel();
                flows.remove(&s.id);
            }
        }
    });
    Ok(McpDevicePrompt {
        attempt,
        verification_uri: VERIFY.into(),
        user_code: user_code.into(),
        expires_in,
        interval,
    })
}

fn find(hub: &Hub, s: &McpServer, attempt: &str) -> Option<Arc<Session>> {
    hub.mcp
        .flows()
        .get(&s.id)?
        .device
        .as_ref()
        .filter(|f| f.workspace == s.workspace_id && f.attempt == attempt)
        .cloned()
}

fn finish(hub: &Hub, id: &str, session: &Session) {
    let mut flows = hub.mcp.flows();
    if !session.stop.is_cancelled() {
        session.stop.cancel();
        flows.remove(id);
    }
}

async fn poll(ctx: Ctx, input: McpDeviceAttempt) -> Result<McpDeviceStatus> {
    let (hub, s) = owner(&ctx, &input.id)?;
    let Some(session) = find(&hub, &s, &input.attempt) else {
        return Ok(McpDeviceStatus::Expired);
    };
    let mut rate = session.rate.lock().await;
    let now = ctx.k.now();
    if session.expires <= now || session.stop.is_cancelled() {
        finish(&hub, &s.id, &session);
        return Ok(McpDeviceStatus::Expired);
    }
    if let Err(error) = session.check(&s, now) {
        finish(&hub, &s.id, &session);
        return Err(error);
    }
    if rate.next > now {
        return Ok(McpDeviceStatus::Pending { interval: (rate.next - now + SECOND - 1) / SECOND });
    }
    // Reserve the slot before the await. Even a client dropping a request
    // cannot make the next poll arrive early.
    rate.next = now + rate.interval * SECOND;
    let reply = request(
        &ctx,
        &super::Live::new(&ctx, &s),
        &session.stop,
        &session.resource,
        &session.endpoint,
        &[
            ("client_id", &session.client),
            ("device_code", session.code.expose()),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ],
    )
    .await;
    let now = ctx.k.now();
    if now >= session.expires || session.stop.is_cancelled() {
        finish(&hub, &s.id, &session);
        return Ok(McpDeviceStatus::Expired);
    }
    if let Ok((200 | 400, v)) = &reply
        && matches!(v["error"].as_str(), Some("authorization_pending" | "slow_down"))
    {
        if v["error"] == "slow_down" {
            let interval = v["interval"].as_i64().unwrap_or(0);
            rate.interval = (rate.interval + 5).max(interval).min(LIMIT);
        }
        rate.next = now + rate.interval * SECOND;
        return Ok(McpDeviceStatus::Pending { interval: rate.interval });
    }
    let result = reply.and_then(|(status, v)| match v["error"].as_str() {
        Some("access_denied") => Ok(McpDeviceStatus::Denied),
        Some("expired_token") => Ok(McpDeviceStatus::Expired),
        _ if status == 200 && v.get("error").is_none() => {
            let access = bounded(&v["access_token"], 8192)?;
            if v.get("token_type").is_some()
                && !v["token_type"].as_str().is_some_and(|t| t.eq_ignore_ascii_case("bearer"))
            {
                return Err(failed());
            }
            let row = Stored {
                client_id: session.client.clone(),
                token_endpoint: session.endpoint.to_string(),
                resource: session.resource.clone(),
                expires_at: None,
            };
            // Only the bearer grant is requested. Never combine it with a prior
            // account's refresh token or a manually registered app's secret.
            let mut token = json!({"access_token": access});
            if let Some(ttl) = v.get("expires_in") {
                let ttl = seconds(ttl)?;
                // MCP refreshes a minute early. Such a grant is already stale.
                if ttl <= 60 {
                    return Err(failed());
                }
                token["expires_in"] = ttl.into();
            }
            // A cancel that wins this lock prevents the vault transaction.
            let _flows = hub.mcp.flows();
            keep(&ctx, &s.id, row, Some(SignIn::Device(&session)), status, &token)?;
            Ok(McpDeviceStatus::Authorized)
        }
        _ => Err(failed()),
    });
    finish(&hub, &s.id, &session);
    drop(rate);
    if matches!(result, Ok(McpDeviceStatus::Authorized)) {
        hub.mcp.stop(&s.id).await;
        // A failed tools check is recorded separately from the saved grant.
        let _ = mcp::refresh(&ctx, &hub, &s.id).await;
        if !ctx.read(|db| mcp::get(db, &s.workspace_id, &s.id))?.signed_in {
            return Err(changed());
        }
    }
    result
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(Op::new(Effect::Admin, "mcp.device_start", "Request a GitHub device code").ui_only(), start);
    s.ops.add(Op::new(Effect::Admin, "mcp.device_poll", "Check GitHub device sign-in").ui_only(), poll);
    s.ops.add(
        Op::new(Effect::Admin, "mcp.device_cancel", "Cancel GitHub device sign-in").ui_only(),
        |ctx: Ctx, input: McpDeviceAttempt| async move {
            let (hub, s) = owner(&ctx, &input.id)?;
            if let Some(session) = find(&hub, &s, &input.attempt) {
                finish(&hub, &s.id, &session);
            }
            Ok::<_, Error>(chausar_kernel::DONE)
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_exact_preset_can_use_github_authorization() {
        let hub = Hub::new(Vec::new());
        assert_eq!(issuer(&hub, RESOURCE).unwrap().as_str(), "https://github.com/");
        for other in [
            "https://api.githubcopilot.com.example.invalid/mcp/",
            "https://api.githubcopilot.com:444/mcp/",
            "https://github.com@api.githubcopilot.com/mcp/",
            "https://api.githubcopilot.com/mcp/?tenant=someone",
            "http://api.githubcopilot.com/mcp/",
        ] {
            assert!(issuer(&hub, other).is_err());
        }
    }
}
