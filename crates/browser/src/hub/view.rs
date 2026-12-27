//! A picture belongs to a particular visit, even on reload or a same-address history change.
//! Keep this separate from element refs, which also expire on every change of driver.
use super::*;

type Source = (String, String, String); // target, loader and full URL

pub(crate) struct ViewDocument {
    id: String,
    source: Option<Source>,
    since: i64,
}

impl Default for ViewDocument {
    fn default() -> Self {
        Self { id: new_id("document"), source: None, since: wall() }
    }
}

impl LiveTab {
    // A screencast JPEG can already be in flight at navigation. Chrome gives us a
    // capture timestamp but no loader. Accept it only after establishing the new
    // document with a still, and never relabel an older image with the new ID.
    pub(super) fn screencast_document(&self, metadata: &Value) -> Option<String> {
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
        doc.source = Some(before);
        Some(json!({"data":data,"width":VIEW_W,"height":VIEW_H,"document":doc.id}))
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
    *lock(&t.view_document) = ViewDocument::default();
    crate::location::clear(t);
    lock(&t.refs).invalidate();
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
                let picture = t.view_picture().await;
                if t.watching.load(Ordering::SeqCst) == 0
                    || !hub.live(&t.id).is_some_and(|live| Arc::ptr_eq(&t, &live))
                {
                    return;
                }
                let doc = lock(&t.view_document);
                if doc.id == id {
                    if let Some(picture) = picture {
                        k.signal(Some(&t.workspace_id), &t.id, "frame", picture);
                    }
                    return;
                }
            }
        });
    }
}
