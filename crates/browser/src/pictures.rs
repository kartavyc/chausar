//! A marked approval image can include the rest of a signed-in page. It never enters Files,
//! an approval payload or the event log. Only an opaque reference survives a restart.
use base64::Engine as _;
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Setup, approval};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use tokio::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(10 * 60);
const LIMIT: usize = 12;
const MAX_BYTES: usize = 3 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct Request {
    id: String,
}
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
struct ApprovalPicture {
    png: String,
    remaining_ms: u64,
}

struct Entry {
    workspace: String,
    approval: String,
    reference: String,
    bound: String,
    until: Instant,
    png: Arc<[u8]>,
}

#[derive(Default)]
struct Pictures(Mutex<VecDeque<Entry>>);

impl Pictures {
    fn add(self: &Arc<Self>, entry: Entry) {
        let mut entries = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if entries.is_empty() {
            // One timer per cache, never one timer (or a second copy of the image) per request.
            let weak = Arc::downgrade(self);
            tokio::spawn(async move {
                loop {
                    let Some(next) = weak.upgrade().and_then(|cache| {
                        let mut entries = cache.0.lock().unwrap_or_else(|p| p.into_inner());
                        entries.retain(|e| e.until > Instant::now());
                        entries.front().map(|e| e.until)
                    }) else {
                        return;
                    };
                    tokio::time::sleep_until(next).await;
                }
            });
        }
        if entries.len() == LIMIT {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    fn find(
        &self,
        ws: &str,
        id: &str,
        reference: &str,
        bound: &str,
        now: Instant,
    ) -> Option<ApprovalPicture> {
        let entries = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let entry = entries.iter().find(|e| {
            e.workspace == ws
                && e.approval == id
                && e.reference == reference
                && e.bound == bound
                && e.until > now
        })?;
        let png = entry.png.clone();
        let remaining_ms = entry.until.duration_since(now).as_millis() as u64;
        drop(entries);
        Some(ApprovalPicture { png: base64::engine::general_purpose::STANDARD.encode(png), remaining_ms })
    }
}

/// Bind only pictures Chausar itself just took, and only to the request the kernel actually made.
pub(crate) fn keep(c: &Ctx, error: &Error, reference: String, png: Vec<u8>) {
    if error.code != Code::ApprovalRequired || png.len() > MAX_BYTES {
        return;
    }
    if let Some(id) = error.data.as_ref().and_then(|v| v["approval_id"].as_str())
        && let Ok(ws) = c.workspace()
        && let Some(cache) = c.k.ext::<Pictures>()
        // A changed basket can refresh the facts on the very same pending
        // approval. The old picture only belongs with the original facts.
        && let Ok(asked) = c.read(|db| approval::get(db, id))
        && asked.workspace_id == ws
        && asked.created_at == asked.updated_at
        && asked.input["picture_file"].as_str() == Some(reference.as_str())
        && let Some(bound) = asked.facts.bound
    {
        cache.add(Entry {
            workspace: ws.to_owned(),
            approval: id.to_owned(),
            reference,
            bound,
            until: Instant::now() + LIFETIME,
            png: png.into(),
        });
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.provide(Arc::new(Pictures::default()));
    s.ops.add(
        Op::read("browser.approval_picture", "View a private browser approval picture").ui_only(),
        |c: Ctx, i: Request| async move {
            if !matches!(c.actor, Actor::Owner) {
                return Ok(None);
            }
            let ws = c.workspace()?;
            let a = c.read(|db| approval::get(db, &i.id))?;
            if a.workspace_id != ws
                || a.state != approval::ApprovalState::Pending
                || a.expires_at <= c.k.now()
            {
                return Ok(None);
            }
            Ok(a.input["picture_file"].as_str().and_then(|reference| {
                c.k.ext::<Pictures>()?.find(ws, &i.id, reference, a.facts.bound.as_deref()?, Instant::now())
            }))
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn previews_are_bounded_expire_and_belong_to_exactly_one_request() {
        let cache = Arc::new(Pictures::default());
        let now = Instant::now();
        for i in 0..=LIMIT {
            cache.add(Entry {
                workspace: "shop".into(),
                approval: format!("ask_{i}"),
                reference: format!("preview_{i}"),
                bound: "original".into(),
                until: now + LIFETIME,
                png: Arc::from([0u8, 1, 2]),
            });
        }
        assert!(cache.find("shop", "ask_0", "preview_0", "original", now).is_none());
        assert!(cache.find("shop", "ask_1", "preview_1", "changed", now).is_none());
        let picture = cache.find("shop", "ask_1", "preview_1", "original", now).unwrap();
        assert_eq!(picture.png, "AAEC");
        assert_eq!(picture.remaining_ms, LIFETIME.as_millis() as u64);
        assert!(cache.find("other", "ask_1", "preview_1", "original", now).is_none());
        assert!(cache.find("shop", "ask_2", "preview_1", "original", now).is_none());
        assert!(cache.find("shop", "ask_1", "preview_2", "original", now).is_none());
        assert!(cache.find("shop", "ask_1", "preview_1", "original", now + LIFETIME).is_none());
    }
}
