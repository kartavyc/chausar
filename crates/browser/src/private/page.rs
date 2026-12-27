//! No webview visits the address. Only this session receives a bounded image
//! and the location from Chrome. No page scripts, expression or raw protocol
//! method can be supplied by the caller.
use super::{PrivateAction, PrivateFrame, unavailable};
use crate::{cdp::Cdp, chrome::Chrome, network, ops};
use chausar_kernel::{Error, Result};
use serde_json::{Value, json};
use std::sync::Arc;
use url::Url;

const WIDTH: u32 = 1160;
const HEIGHT: u32 = 720;

#[derive(Clone)]
pub(super) struct Page {
    cdp: Arc<dyn Cdp>,
    session: String,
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
        let page = Self { cdp, session };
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
