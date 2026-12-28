//! No webview visits the address. Only this session receives a bounded image
//! and the location from Chrome. No page scripts, expression or raw protocol
//! method can be supplied by the caller.
use super::{PrivateAction, PrivateFrame, unavailable};
use crate::{cdp::Cdp, chrome::Chrome, network, ops};
use chausar_kernel::{Error, Result};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use url::Url;

const WIDTH: u32 = 1160;
const HEIGHT: u32 = 720;

#[derive(Clone)]
pub(crate) struct Page {
    cdp: Arc<dyn Cdp>,
    session: String,
    contact: Arc<tokio::sync::Mutex<()>>,
}

pub(super) fn address(raw: &str) -> Result<String> {
    let reject = || Error::invalid("Enter a web address without a username or password.");
    if raw.len() > 8192 || raw.chars().any(char::is_control) || raw.contains('\\') {
        return Err(reject());
    }
    let parsed = Url::parse(&ops::normalise_url(raw)?).map_err(|_| reject())?;
    if !matches!(parsed.scheme(), "https" | "http")
        || parsed.host().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err(reject());
    }
    Ok(parsed.to_string())
}

fn value(v: &Value, key: &str) -> Result<String> {
    v[key].as_str().filter(|s| !s.is_empty()).map(str::to_owned).ok_or_else(unavailable)
}

impl Page {
    pub(super) async fn start(chrome: &Chrome) -> Result<Self> {
        let cdp = chrome.cdp.clone();
        let context = value(
            &cdp.call(None, "Target.createBrowserContext", json!({"disposeOnDetach":true})).await?,
            "browserContextId",
        )?;
        cdp.call(None, "Browser.setDownloadBehavior", json!({"browserContextId":context,"behavior":"deny"}))
            .await?;
        cdp.call(None, "Browser.grantPermissions", json!({"browserContextId":context,"permissions":[]}))
            .await?;
        let target = value(
            &cdp.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":context}))
                .await?,
            "targetId",
        )?;
        let info = cdp.call(None, "Target.getTargetInfo", json!({"targetId":target})).await?;
        if info["targetInfo"]["browserContextId"] != context {
            return Err(unavailable());
        }
        let session = value(
            &cdp.call(None, "Target.attachToTarget", json!({"targetId":target,"flatten":true})).await?,
            "sessionId",
        )?;
        let page = Self { cdp, session, contact: Default::default() };
        page.call(
            "Emulation.setDeviceMetricsOverride",
            json!({"width":WIDTH,"height":HEIGHT,"deviceScaleFactor":1,"mobile":false}),
        )
        .await?;
        page.call("Page.setInterceptFileChooserDialog", json!({"enabled":true})).await?;
        Ok(page)
    }

    async fn call(&self, method: &str, params: Value) -> Result<Value> {
        self.cdp.call(Some(&self.session), method, params).await.map_err(|_| unavailable())
    }

    pub(super) async fn navigate(&self, url: &str) -> Result<()> {
        let answer = self.call("Page.navigate", json!({"url":url})).await?;
        if let Some(reason) = answer["errorText"].as_str() {
            return Err(if network::failed(reason) { network::unavailable() } else { unavailable() });
        }
        Ok(())
    }

    async fn location(&self) -> Result<(String, String)> {
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let frame = &tree["frameTree"]["frame"];
        let raw = value(frame, "url")?;
        let url = if raw == "about:blank" { raw } else { address(&raw)? };
        Ok((url, value(frame, "loaderId")?))
    }

    pub(super) async fn frame(&self) -> Result<Option<PrivateFrame>> {
        let before = self.location().await?;
        let image = self
            .call(
                "Page.captureScreenshot",
                json!({"format":"jpeg","quality":72,"captureBeyondViewport":false}),
            )
            .await?;
        if self.location().await? != before {
            return Ok(None);
        }
        let data = value(&image, "data")?;
        if data.len() > 3 * 1024 * 1024 {
            return Err(unavailable());
        }
        Ok(Some(PrivateFrame { url: before.0, document: before.1, width: WIDTH, height: HEIGHT, data }))
    }

    pub(super) async fn act(&self, action: PrivateAction) -> Result<()> {
        match action {
            PrivateAction::Navigate { url } => self.navigate(&address(&url)?).await?,
            PrivateAction::Reload => {
                self.call("Page.reload", json!({})).await?;
            }
            PrivateAction::Back | PrivateAction::Forward => {
                let h = self.call("Page.getNavigationHistory", json!({})).await?;
                let index = h["currentIndex"].as_i64().ok_or_else(unavailable)?
                    + if matches!(action, PrivateAction::Back) { -1 } else { 1 };
                if let Ok(i) = usize::try_from(index)
                    && let Some(id) = h["entries"][i]["id"].as_i64()
                {
                    self.call("Page.navigateToHistoryEntry", json!({"entryId":id})).await?;
                }
            }
            PrivateAction::Input { document, event } => {
                if event.to_string().len() > 32768 || self.location().await?.1 != document {
                    return Err(Error::conflict("The page changed. Check the new page before continuing."));
                }
                let (method, params) = ops::input_event(&event).map_err(|_| unavailable())?;
                self.call(method, params).await?;
            }
        }
        Ok(())
    }
}

const CONTACT_ACTION: &str = include_str!("contact.js");
const CONTACT_GROUP: &str = "chausar-contact";

impl Page {
    pub(crate) fn contact_lock(&self) -> &tokio::sync::Mutex<()> {
        &self.contact
    }

    pub(crate) async fn focused_contact(&self, document: &str, origin: &str, field: &str) -> Result<String> {
        let changed = || Error::conflict("Select an empty visible contact field on the confirmed site.");
        // Release the previous handle, including after a lost reply.
        self.call("Runtime.releaseObjectGroup", json!({"objectGroup":CONTACT_GROUP})).await?;
        let tree = self.call("Page.getFrameTree", json!({})).await?;
        let top = &tree["frameTree"]["frame"];
        if top["loaderId"].as_str() != Some(document)
            || Url::parse(&value(top, "url")?)
                .ok()
                .is_none_or(|url| url.origin().ascii_serialization() != origin)
        {
            return Err(changed());
        }
        let world = self
            .call(
                "Page.createIsolatedWorld",
                json!({"frameId":value(top, "id")?, "worldName":"chausar-contact"}),
            )
            .await?;
        let context = world["executionContextId"].as_i64().ok_or_else(unavailable)?;
        let args = json!([origin, field]);
        let expression = format!("({CONTACT_ACTION})(...{args})");
        let response = self
            .call(
                "Runtime.evaluate",
                json!({
                    "expression": expression,
                    "contextId": context,
                    "objectGroup": CONTACT_GROUP,
                    "silent": true,
                }),
            )
            .await?;
        let object = value(&response["result"], "objectId").map_err(|_| changed())?;
        if response.get("exceptionDetails").is_some() || self.location().await?.1 != document {
            return Err(changed());
        }
        Ok(object)
    }

    pub(crate) fn queue_contact(
        &self,
        object: &str,
        origin: &str,
        field: &str,
        value: &chausar_kernel::Secret,
        until: Instant,
    ) -> Result<futures::future::BoxFuture<'_, Result<Value>>> {
        // The remote object is tied to the isolated world's document and actual
        // node. Recheck it synchronously before assigning the one selected field.
        let remaining = until.saturating_duration_since(Instant::now()).min(Duration::from_secs(1));
        if remaining.is_zero() {
            return Err(unavailable());
        }
        let expires = (SystemTime::now() + remaining)
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| unavailable())?
            .as_millis() as u64;
        self.cdp
            .queue_call(
                Some(&self.session),
                "Runtime.callFunctionOn",
                json!({
                    "objectId": object,
                    "functionDeclaration": CONTACT_ACTION,
                    "arguments": [{"value":origin}, {"value":field}, {"value":value.expose()}, {"value":expires}],
                    "returnByValue": true,
                    "silent": true,
                }),
            )
            .map_err(|_| unavailable())
    }
}
