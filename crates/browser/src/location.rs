//! Chrome never gets a location override or native permission. A reading goes to
//! one waiting callback in one execution context, never into a profile or event.
use crate::hub::{Hub, LiveTab};
use crate::ops::{TabIn, check_turn};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Kernel, MINUTE, Ms, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, MutexGuard};
use url::Url;

const GRANT_DURATION: Ms = 5 * MINUTE;

#[derive(Eq, Hash, PartialEq)]
pub(crate) struct OriginScope {
    workspace: String,
    device: Option<String>,
    agent: String,
    origin: String,
}

impl OriginScope {
    fn of(c: &Ctx, t: &LiveTab, agent: Option<&str>, origin: &str) -> Option<Self> {
        Some(Self {
            workspace: t.workspace_id.clone(),
            device: c.protected_device().map(str::to_string),
            agent: agent?.into(),
            origin: origin.into(),
        })
    }
}

pub(crate) type OriginGrants = tokio::sync::Mutex<HashMap<OriginScope, Consent>>;

pub(crate) struct Consent {
    id: String,
    expires: Ms,
}

impl Consent {
    fn new(now: Ms) -> Self {
        Self { id: new_id("grant"), expires: now + GRANT_DURATION }
    }

    fn active(&self, now: Ms) -> bool {
        now < self.expires
    }
}

struct Document {
    id: i64,
    unique: String,
    origin: String,
}

struct Request {
    id: String,
    callback: String,
    expires: Ms,
}

struct Grant {
    consent: Consent,
    device: Option<String>,
    agent: Option<String>,
}

#[derive(Default)]
pub(crate) struct Location {
    document: Option<Document>,
    visit: Option<String>,
    generation: Arc<()>,
    request: Option<Request>,
    grant: Option<Grant>,
}

impl Location {
    fn clear(&mut self) {
        self.generation = Arc::new(());
        self.request = None;
        self.grant = None;
    }

    fn grant(&self, c: &Ctx, agent: Option<&str>) -> Option<&str> {
        self.grant
            .as_ref()
            .filter(|g| {
                g.consent.active(c.k.now())
                    && g.agent.as_deref() == agent
                    && g.device.as_deref() == c.protected_device()
            })
            .map(|g| g.consent.id.as_str())
    }
}

fn state(t: &LiveTab) -> MutexGuard<'_, Location> {
    t.location.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) fn clear(t: &LiveTab) {
    state(t).clear();
}

pub(crate) async fn install(t: &LiveTab) -> Result<()> {
    for (method, args) in [
        ("Runtime.enable", json!({})),
        ("Runtime.addBinding", json!({"name":"__chausarLocationRequest"})),
        ("Page.addScriptToEvaluateOnNewDocument", json!({"source":include_str!("location.js")})),
    ] {
        t.cdp.call(Some(&t.session), method, args).await?;
    }
    Ok(())
}

fn origin(raw: &str) -> Option<String> {
    let url = Url::parse(raw).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    match url.scheme() {
        "https" => {}
        "http" if matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) => {}
        _ => return None,
    }
    Some(url.origin().ascii_serialization())
}

// Use Chrome's frame and execution identity. Neither the request payload nor
// document script chooses the site displayed to the owner.
pub(crate) fn event(k: &Kernel, t: &LiveTab, method: &str, p: &Value) {
    let mut s = state(t);
    match method {
        "Runtime.executionContextCreated" => {
            let c = &p["context"];
            if c["auxData"]["frameId"] != t.target || c["auxData"]["isDefault"] != true {
                return;
            }
            *s = Location::default();
            if let (Some(id), Some(unique), Some(origin)) =
                (c["id"].as_i64(), c["uniqueId"].as_str(), c["origin"].as_str().and_then(origin))
            {
                s.document = Some(Document { id, unique: unique.into(), origin });
            }
        }
        "Runtime.executionContextsCleared" => *s = Location::default(),
        "Runtime.executionContextDestroyed" => {
            if s.document.as_ref().is_some_and(|d| p["executionContextId"] == d.id) {
                *s = Location::default();
            }
        }
        "Runtime.bindingCalled" if p["name"] == "__chausarLocationRequest" => {
            if !s.document.as_ref().is_some_and(|d| p["executionContextId"] == d.id) {
                return;
            }
            let Some((visit, callback)) = p["payload"].as_str().and_then(|v| v.split_once(':')) else {
                return;
            };
            if uuid::Uuid::try_parse(visit).is_err() {
                return;
            }
            if let Some(id) = callback.strip_prefix('-') {
                if s.visit.as_deref() != Some(visit) || s.request.as_ref().is_none_or(|r| r.callback != id) {
                    return;
                }
                s.request = None;
            } else {
                if !callback.is_empty() && uuid::Uuid::try_parse(callback).is_err() {
                    return;
                }
                // The bridge also marks visits when Chrome keeps the execution context. A new
                // request carries the marker even if the navigation event never reached us.
                if s.visit.as_deref() != Some(visit) {
                    s.clear();
                    s.visit = Some(visit.into());
                }
                if !callback.is_empty() && s.request.as_ref().is_none_or(|r| k.now() >= r.expires) {
                    s.request = Some(Request {
                        id: new_id("location"),
                        callback: callback.into(),
                        expires: k.now() + MINUTE,
                    });
                }
            }
            k.signal(Some(&t.workspace_id), &t.id, "location", json!({}));
        }
        _ => {}
    }
}

#[derive(Serialize, JsonSchema, Default)]
struct LocationStatus {
    origin: Option<String>,
    request: Option<String>,
    grant: Option<String>,
    /// Present only on a live page with an owning agent.
    origin_scope: Option<OriginLocationStatus>,
}

#[derive(Serialize, JsonSchema)]
struct OriginLocationStatus {
    grant: Option<String>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DevicePosition {
    latitude: f64,
    longitude: f64,
    accuracy: f64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum LocationChoice {
    Once,
    Remember,
    Reuse,
    Deny,
    Revoke,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct LocationAnswer {
    tab: String,
    origin: String,
    choice: LocationChoice,
    agent_id: Option<String>,
    request: Option<String>,
    grant: Option<String>,
    position: Option<DevicePosition>,
    /// Apply remember, reuse or revoke to this exact origin and owning agent on this device.
    across_tabs: Option<bool>,
}

fn stale() -> Error {
    Error::conflict("The page or location request changed or expired. Check the tab again.")
}

fn live(c: &Ctx, tab: &str) -> Result<(Arc<LiveTab>, Option<String>)> {
    if !matches!(c.actor, Actor::Owner) || !(c.is_host_owner() || c.protected_device().is_some()) {
        return Err(Error::new(Code::Denied, "Only the owner on a secure connection can share location."));
    }
    let row = check_turn(c, tab)?;
    let workspace = c.workspace()?;
    let t = Hub::of(&c.k)?
        .live(tab)
        .filter(|t| {
            t.workspace_id == workspace && t.profile_id == row.profile_id && !crate::checkout::private(t)
        })
        .ok_or_else(stale)?;
    Ok((t, row.agent_id))
}

async fn status(c: &Ctx, hub: &Hub, t: &LiveTab, agent: Option<&str>) -> LocationStatus {
    let mut grants = hub.location_grants.lock().await;
    let s = state(t);
    let Some(doc) = s.document.as_ref() else { return LocationStatus::default() };
    let now = c.k.now();
    grants.retain(|_, consent| consent.active(now));
    let request = s.request.as_ref().filter(|r| now < r.expires).map(|r| r.id.clone());
    let grant = s.grant(c, agent).map(str::to_string);
    let origin_scope = OriginScope::of(c, t, agent, &doc.origin)
        .map(|scope| OriginLocationStatus { grant: grants.get(&scope).map(|consent| consent.id.clone()) });
    LocationStatus { origin: Some(doc.origin.clone()), request, grant, origin_scope }
}

fn location_changed(c: &Ctx, t: &LiveTab, across_tabs: bool) {
    c.k.signal(Some(&t.workspace_id), &t.id, "location", json!({}));
    if across_tabs {
        c.k.signal(Some(&t.workspace_id), "browser.location", "location", json!({}));
    }
}

async fn answer(c: Ctx, i: LocationAnswer) -> Result<LocationStatus> {
    use LocationChoice::*;
    let (t, agent) = live(&c, &i.tab)?;
    let hub = Hub::of(&c.k)?;
    let _guard = t.control.lock().await;
    if agent != i.agent_id {
        return Err(stale());
    }
    let scope = if i.across_tabs == Some(true) {
        if !matches!(i.choice, Remember | Reuse | Revoke) {
            return Err(stale());
        }
        Some(OriginScope::of(&c, &t, agent.as_deref(), &i.origin).ok_or_else(stale)?)
    } else {
        None
    };
    if !matches!(i.choice, Revoke) {
        let deny = matches!(i.choice, Deny);
        if deny != i.position.is_none()
            || i.position.as_ref().is_some_and(|p| {
                !(-90.0..=90.0).contains(&p.latitude)
                    || !(-180.0..=180.0).contains(&p.longitude)
                    || !p.accuracy.is_finite()
                    || p.accuracy < 0.
            })
        {
            return Err(Error::invalid("Allow location on this device and try again."));
        }
        let (frame, _, url) = crate::reader::frame(&t).await.map_err(|_| stale())?;
        if frame != t.target || origin(&url).as_ref() != Some(&i.origin) {
            return Err(stale());
        }
    }
    // Order cross-tab revocation and delivery together so a revoked choice cannot
    // authorize a later callback in a different tab.
    let mut grants = if scope.is_some() { Some(hub.location_grants.lock().await) } else { None };
    let (current, owner) = live(&c, &i.tab)?;
    if !Arc::ptr_eq(&t, &current) || agent != owner {
        return Err(stale());
    }
    c.before_acting()?;
    let current_grant = |s: &Location, grants: Option<&HashMap<OriginScope, Consent>>| {
        if let (Some(grants), Some(scope)) = (grants, &scope) {
            grants.get(scope).filter(|consent| consent.active(c.k.now())).map(|g| g.id.clone())
        } else {
            s.grant(&c, agent.as_deref()).map(str::to_string)
        }
    };
    if matches!(i.choice, Revoke) {
        {
            let mut s = state(&t);
            if !s.document.as_ref().is_some_and(|d| d.origin == i.origin)
                || i.grant.is_none()
                || current_grant(&s, grants.as_deref()) != i.grant
            {
                return Err(stale());
            }
            if let (Some(grants), Some(scope)) = (&mut grants, &scope) {
                grants.remove(scope);
            } else {
                s.grant = None;
            }
        }
        drop(grants);
        location_changed(&c, &t, scope.is_some());
        return Ok(status(&c, &hub, &t, agent.as_deref()).await);
    }
    let (unique, visit, callback, generation) = {
        let mut s = state(&t);
        let d = s.document.as_ref().filter(|d| d.origin == i.origin).ok_or_else(stale)?;
        if matches!(i.choice, Reuse) && (i.grant.is_none() || current_grant(&s, grants.as_deref()) != i.grant)
        {
            return Err(stale());
        }
        let r = s
            .request
            .as_ref()
            .filter(|r| Some(&r.id) == i.request.as_ref() && c.k.now() < r.expires)
            .ok_or_else(stale)?;
        let target =
            (d.unique.clone(), s.visit.clone().ok_or_else(stale)?, r.callback.clone(), s.generation.clone());
        s.request = None;
        if !matches!(i.choice, Reuse) {
            s.grant = None;
        }
        target
    };
    // Even if navigation wins the race after the frame check, Chrome cannot
    // run this in a replacement document. Never surface protocol error details.
    let reply = t.cdp.call(Some(&t.session), "Runtime.callFunctionOn", json!({
        "uniqueContextId": unique,
        "functionDeclaration": "function(visit, id, origin, coords) { return this.__chausarLocationAnswer(visit, id, origin, coords); }",
        "arguments": [{"value":visit}, {"value":callback}, {"value":i.origin}, {"value":i.position}],
        "returnByValue": true, "silent":true, "timeout":2500
    })).await.map_err(|_| stale())?;
    if reply["result"]["value"] != true {
        return Err(stale());
    }
    let across_tabs = scope.is_some();
    if matches!(i.choice, Remember) {
        let mut s = state(&t);
        if Arc::ptr_eq(&generation, &s.generation) {
            let consent = Consent::new(c.k.now());
            if let (Some(grants), Some(scope)) = (&mut grants, scope) {
                grants.insert(scope, consent);
            } else {
                s.grant = Some(Grant {
                    consent,
                    agent: agent.clone(),
                    device: c.protected_device().map(str::to_string),
                });
            }
        }
    }
    drop(grants);
    location_changed(&c, &t, across_tabs && matches!(i.choice, Remember));
    Ok(status(&c, &hub, &t, agent.as_deref()).await)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("browser.location", "Check a page’s location request").ui_only(),
        |c: Ctx, i: TabIn| async move {
            let (t, agent) = live(&c, &i.tab)?;
            let hub = Hub::of(&c.k)?;
            Ok(status(&c, &hub, &t, agent.as_deref()).await)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "browser.location_answer", "Answer a page’s location request").ui_only(),
        answer,
    );
}
