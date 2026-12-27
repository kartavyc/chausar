//! A reset belongs to one live document. Keep the review with its refs so navigation, hand-back,
//! or replacing the browser discards it. Neither operation restores a tab or opens a profile.
use crate::hub::{Hub, LiveTab};
use crate::ops::{check_turn, content_hash};
use crate::reader::frame;
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Op, Result, Setup, new_id};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use url::Url;

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SiteResetTarget {
    tab: String,
    profile_id: String,
    profile_name: String,
    /// Canonical HTTP(S) origin only, including any non-default port.
    origin: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SiteResetReview {
    target: SiteResetTarget,
    review_id: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConfirmSiteReset {
    review: SiteResetReview,
    confirmed: bool,
}

#[derive(Serialize, JsonSchema)]
struct SiteResetResult {
    reloaded: usize,
    /// Some tabs changed or Chrome could not refresh them.
    incomplete_refresh: bool,
}

pub(crate) struct Stamp {
    review: SiteResetReview,
    loader: String,
    cookies: Vec<Cookie>,
    generation: usize,
    issued: Instant,
}

fn stale() -> Error {
    Error::conflict("The tab, profile or site data changed, or the review expired.")
        .recovery("Check the site and profile again before clearing data.")
}

fn unsupported() -> Error {
    Error::unavailable("The browser could not isolate this site’s data.")
        .recovery("Wait for the page to finish loading and try again.")
}

fn partial() -> Error {
    Error::unavailable("The reset stopped. Some site data may already be gone.")
        .recovery("Check the site and profile again before clearing data.")
}

fn web_url(raw: &str) -> Option<Url> {
    Url::parse(raw).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https")
            && u.host().is_some()
            && u.username().is_empty()
            && u.password().is_none()
    })
}

impl SiteResetTarget {
    fn matches(&self, raw: &str) -> bool {
        web_url(raw).is_some_and(|url| url.origin().ascii_serialization() == self.origin)
    }

    fn current(&self, c: &Ctx) -> Result<Arc<LiveTab>> {
        if !matches!(c.actor, Actor::Owner) {
            return Err(Error::new(Code::Denied, "Only the owner can clear site data."));
        }
        let row = check_turn(c, &self.tab)?;
        let t = Hub::of(&c.k)?.live(&self.tab).ok_or_else(stale)?;
        if t.workspace_id != c.workspace()?
            || row.profile_id != self.profile_id
            || t.profile_id != self.profile_id
            || !self.matches(&row.url)
            || row.dialog.is_some()
            || !c.read(|db| {
                Ok(db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM browser_profiles WHERE workspace_id=? AND id=? AND name=?
                     AND kind IN ('shared','named','agent'))",
                    params![c.workspace()?, self.profile_id, self.profile_name],
                    |row| row.get::<_, bool>(0),
                )?)
            })?
        {
            return Err(stale());
        }
        Ok(t)
    }

    async fn document(&self, c: &Ctx, t: &Arc<LiveTab>) -> Result<String> {
        let (id, loader, url) = frame(t).await.map_err(|_| stale())?;
        if id != t.target || !self.matches(&url) || !Arc::ptr_eq(t, &self.current(c)?) {
            return Err(stale());
        }
        Ok(loader)
    }
}

// Keep only selectors and a transient fingerprint. Never send cookie values to the screen,
// put them in facts, or let a raw protocol error containing them reach the log.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Cookie {
    name: String,
    path: String,
    fingerprint: String,
}

fn host_cookies(reply: &Value, host: &str) -> Result<Vec<Cookie>> {
    let mut out = Vec::new();
    for cookie in reply["cookies"].as_array().ok_or_else(unsupported)? {
        // A leading dot is a domain cookie. Leave it, parent domains and partitions alone.
        if cookie["domain"] != host
            || cookie.get("partitionKey").is_some()
            || cookie["partitionKeyOpaque"] == true
        {
            continue;
        }
        let name = cookie["name"].as_str().filter(|s| !s.is_empty()).ok_or_else(unsupported)?;
        let path = cookie["path"].as_str().filter(|p| p.starts_with('/')).ok_or_else(unsupported)?;
        let value = cookie["value"].as_str().ok_or_else(unsupported)?;
        out.push(Cookie { name: name.into(), path: path.into(), fingerprint: content_hash(&[value]) });
    }
    out.sort();
    Ok(out)
}

async fn cookies(t: &LiveTab, host: &str) -> Result<Vec<Cookie>> {
    let reply = t.cdp.call(None, "Storage.getCookies", json!({})).await.map_err(|_| unsupported())?;
    host_cookies(&reply, host)
}

async fn inspect(
    c: &Ctx,
    target: &SiteResetTarget,
    t: &Arc<LiveTab>,
) -> Result<(String, String, Vec<Cookie>)> {
    let url = web_url(&target.origin).ok_or_else(unsupported)?;
    let host = url.host_str().ok_or_else(unsupported)?.to_string();
    let key = t
        .cdp
        .call(Some(&t.session), "Storage.getStorageKeyForFrame", json!({"frameId":t.target}))
        .await
        .map_err(|_| unsupported())?;
    // Opaque, embedded, partitioned and error pages cannot stand in for this origin.
    if key["storageKey"] != format!("{}/", target.origin) {
        return Err(unsupported());
    }
    let list = cookies(t, &host).await?;
    // Last protocol read before acting. The database can lag a redirect.
    let loader = target.document(c, t).await?;
    Ok((loader, host, list))
}

async fn review(c: Ctx, target: SiteResetTarget) -> Result<SiteResetReview> {
    let t = target.current(&c)?;
    let generation = t.view_generation.load(Ordering::SeqCst);
    let (loader, _, cookies) = inspect(&c, &target, &t).await?;
    let review = SiteResetReview { target, review_id: new_id("reset") };
    t.refs.lock().unwrap_or_else(|p| p.into_inner()).site_reset =
        Some(Stamp { review: review.clone(), loader, cookies, generation, issued: Instant::now() });
    Ok(review)
}

async fn reset(c: Ctx, input: ConfirmSiteReset) -> Result<SiteResetResult> {
    let target = &input.review.target;
    let t = target.current(&c)?;
    let stamp = {
        let mut refs = t.refs.lock().unwrap_or_else(|p| p.into_inner());
        refs.site_reset.take_if(|s| s.review == input.review).ok_or_else(stale)?
    };
    if !input.confirmed {
        return Err(stale());
    }
    let (loader, host, list) = inspect(&c, target, &t).await?;
    if stamp.loader != loader
        || stamp.cookies != list
        || stamp.generation != t.view_generation.load(Ordering::SeqCst)
        || stamp.issued.elapsed() > Duration::from_secs(120)
    {
        return Err(stale());
    }
    c.before_acting()?;
    // Never request "all" or "cookies": cookie scope does not follow the origin's port.
    let session = Some(t.session.as_str());
    let storage = json!({
        "storageKey": format!("{}/", target.origin),
        "storageTypes": "file_systems,indexeddb,local_storage,websql,service_workers,cache_storage,storage_buckets"
    });
    t.cdp.call(session, "Storage.clearDataForStorageKey", storage).await.map_err(|_| partial())?;
    for cookie in list {
        t.cdp
            .call(
                session,
                "Network.deleteCookies",
                json!({
                    "name":cookie.name,"domain":host,"path":cookie.path
                }),
            )
            .await
            .map_err(|_| partial())?;
    }
    if !cookies(&t, &host).await.map_err(|_| partial())?.is_empty() {
        return Err(partial());
    }
    let hub = Hub::of(&c.k)?;
    let mut result = SiteResetResult { reloaded: 0, incomplete_refresh: false };
    for other in hub.same_browser(&t) {
        let Ok((id, loader, url)) = frame(&other).await else {
            result.incomplete_refresh = true;
            continue;
        };
        if id != other.target || !target.matches(&url) {
            continue;
        }
        // Chrome itself refuses the reload if a different document won the race.
        if other
            .cdp
            .call(Some(&other.session), "Page.reload", json!({"loaderId":loader,"ignoreCache":true}))
            .await
            .is_ok()
        {
            result.reloaded += 1;
        } else {
            result.incomplete_refresh = true;
        }
    }
    Ok(result)
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::read("browser.site_reset_review", "Review site data to clear").ui_only(), review);
    s.ops.add(
        Op::new(Effect::Delete, "browser.site_reset", "Clear data for one site").ui_only().facts(|v| {
            let target = &v["review"]["target"];
            Facts {
                object_id: target["tab"].as_str().map(String::from),
                account: target["profile_id"].as_str().map(String::from),
                place: target["origin"].as_str().map(String::from),
                content: Some(content_hash(&[&target.to_string()])),
                ..Default::default()
            }
        }),
        reset,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cookie_selection_is_exact_and_never_widens_an_invalid_selector() {
        let reply = json!({"cookies":[
            {"name":"one","domain":"shop.example","path":"/account","value":"fixture"},
            {"name":"two","domain":".shop.example","path":"/","value":"fixture"},
            {"name":"three","domain":".example","path":"/","value":"fixture"},
            {"name":"four","domain":"news.shop.example","path":"/","value":"fixture"},
            {"name":"five","domain":"othershop.example","path":"/","value":"fixture"},
            {"name":"six","domain":"shop.example","path":"/","value":"fixture","partitionKey":{}},
            {"name":"seven","domain":"shop.example","path":"/","value":"fixture","partitionKeyOpaque":true}
        ]});
        let list = host_cookies(&reply, "shop.example").unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((&*list[0].name, &*list[0].path), ("one", "/account"));
        for bad in
            [json!({}), json!({"cookies":[{"domain":"shop.example","name":"a","path":"","value":"b"}]})]
        {
            assert!(host_cookies(&bad, "shop.example").is_err());
        }
    }
}
