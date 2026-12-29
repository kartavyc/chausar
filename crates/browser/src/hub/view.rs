//! A picture belongs to a particular visit, even on reload or a same-address history change.
//! Keep this separate from element refs, which also expire on every change of driver.
use super::*;

type Source = (String, String, String); // target, loader and full URL

pub(crate) struct ViewDocument {
    pub(super) id: String,
    source: Option<Source>,
    pub(super) since: i64,
    pub(super) last_cast: f64,
    pub(super) latest: Option<(u64, Value)>,
}

impl Default for ViewDocument {
    fn default() -> Self {
        Self { id: new_id("document"), source: None, since: wall(), last_cast: 0., latest: None }
    }
}

impl LiveTab {
    pub(crate) fn protected(&self) -> bool {
        self.suppress_capture.load(Ordering::SeqCst) || crate::checkout::private(self)
    }

    pub(crate) fn public_dialog(&self) -> Option<Dialog> {
        let dialog = lock(&self.dialog).clone();
        dialog.filter(|_| !self.protected())
    }

    pub(crate) fn protect(&self) {
        self.suppress_capture.store(true, Ordering::SeqCst);
        self.reset_view();
        lock(&self.refs).invalidate();
        crate::location::clear(self);
    }

    // Only a newly created blank target can be released. Outstanding captures
    // and queued casts from the old session stay suppressed forever.
    pub(crate) fn release_blank(&self) {
        self.suppress_capture.store(false, Ordering::SeqCst);
    }

    // A screencast JPEG can already be in flight at navigation. Chrome gives us a
    // capture timestamp but no loader. Accept it only after establishing the new
    // document with a still, and never relabel an older image with the new ID.
    pub(super) fn screencast_document(&self, metadata: &Value) -> Option<String> {
        if self.watching.load(Ordering::SeqCst) == 0 || self.protected() {
            return None;
        }
        let at = metadata["timestamp"].as_f64()? * 1000.;
        let doc = lock(&self.view_document);
        (doc.source.is_some() && at.floor() > doc.since as f64).then(|| doc.id.clone())
    }

    pub(crate) async fn view_picture(&self) -> Option<Value> {
        let id = lock(&self.view_document).id.clone();
        let before = crate::reader::frame(self).await.ok()?;
        if before.0 != self.target {
            return None;
        }
        let shot = self
            .cdp
            .call(Some(&self.session), "Page.captureScreenshot", json!({"format":"jpeg","quality":60}))
            .await
            .ok()?;
        let data = shot["data"].as_str().filter(|v| !v.is_empty())?;
        if crate::reader::frame(self).await.ok()? != before {
            return None;
        }
        let mut doc = lock(&self.view_document);
        if id != doc.id {
            return None;
        }
        // The event pump can lag Chrome. Never reuse the previous ID while
        // waiting for its navigation notification.
        if doc.source.as_ref().is_some_and(|old| *old != before) {
            *doc = ViewDocument::default();
        }
        // Exclude casts already queued when we first identified this loader.
        if doc.source.is_none() {
            doc.since = wall();
        }
        let mut frame = json!({"data":data,"width":VIEW_W,"height":VIEW_H,"document":doc.id});
        if self.protected()
            && let Ok(url) = url::Url::parse(&before.2)
            && matches!(url.scheme(), "http" | "https")
        {
            frame["origin"] = json!(url.origin().ascii_serialization());
        }
        doc.source = Some(before);
        Some(frame)
    }

    pub(crate) async fn matches_view(&self, id: &str) -> bool {
        if lock(&self.view_document).id != id {
            return false;
        }
        let Ok(source) = crate::reader::frame(self).await else { return false };
        let doc = lock(&self.view_document);
        doc.id == id && doc.source.as_ref() == Some(&source)
    }
}

pub(super) fn navigated(k: &Kernel, hub: &Arc<Hub>, t: &Arc<LiveTab>, data: Value) {
    t.reset_view();
    crate::location::clear(t);
    lock(&t.refs).invalidate();
    if t.protected() {
        return;
    }
    k.signal(Some(&t.workspace_id), &t.id, "navigated", data);
    // A same-document navigation may have no more paints. Do not hold up
    // processing navigation events while Chrome captures the replacement.
    if t.watching.load(Ordering::SeqCst) > 0 {
        let (k, hub, t) = (k.clone(), hub.clone(), t.clone());
        tokio::spawn(async move {
            // A burst of history changes needs only the last picture.
            let Ok(_capture) = t.view_capture.try_lock() else { return };
            loop {
                let id = lock(&t.view_document).id.clone();
                if t.protected() {
                    return;
                }
                let picture = t.view_picture().await;
                if t.protected()
                    || t.watching.load(Ordering::SeqCst) == 0
                    || !hub.live(&t.id).is_some_and(|live| Arc::ptr_eq(&t, &live))
                {
                    return;
                }
                if lock(&t.view_document).id == id {
                    if let Some(picture) = picture {
                        t.publish(&k, picture, false);
                    }
                    return;
                }
            }
        });
    }
}
