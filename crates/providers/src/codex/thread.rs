//! Reserve the conversation before sending its settings or requesting deletion.
//! An unfinished unsubscribe could leave the previous turn's tool token loaded.
use super::server::Note;
use super::{Lease, Server};
use chausar_kernel::{Error, Result};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::mpsc;

pub(super) struct Leave {
    pub server: Arc<Lease>,
    pub thread: String,
    pub turn: Option<String>,
}

impl Leave {
    pub fn follow(server: &Arc<Lease>, thread: &str) -> Result<(Self, mpsc::UnboundedReceiver<Note>)> {
        let news = server
            .follow(thread)
            .ok_or_else(|| Error::conflict("Codex is already working in this conversation."))?;
        Ok((Self { server: server.clone(), thread: thread.into(), turn: None }, news))
    }

    // The server refused the request without loading this thread.
    pub fn unopened(mut self) {
        self.server.unfollow(&self.thread);
        self.thread.clear();
    }

    // A dropped waiter must neither abort cleanup nor send a second unsubscribe.
    pub async fn now(mut self) -> bool {
        let thread = std::mem::take(&mut self.thread);
        let s = self.server.clone();
        tokio::spawn(async move { leave(&s, &thread, None).await }).await.unwrap_or(false)
    }
}

async fn leave(s: &Server, thread: &str, turn: Option<String>) -> bool {
    if let Some(t) = turn {
        let _ = s.call("turn/interrupt", json!({ "threadId": thread, "turnId": t })).await;
    }
    let reply = s.call("thread/unsubscribe", json!({ "threadId": thread })).await;
    if reply.is_ok_and(|r| r["status"] == "unsubscribed") {
        s.unfollow(thread);
        return true;
    }
    // Leave the route reserved until this server ends. Other conversations
    // may still be busy, so don't stop the whole account or retry the turn.
    s.retire_when_free();
    false
}

impl Drop for Leave {
    fn drop(&mut self) {
        if !self.thread.is_empty()
            && let Ok(rt) = tokio::runtime::Handle::try_current()
        {
            let (s, thread, turn) = (self.server.clone(), std::mem::take(&mut self.thread), self.turn.take());
            rt.spawn(async move { leave(&s, &thread, turn).await });
        }
    }
}

pub(super) fn missing(reason: &str, thread: &str) -> bool {
    let reason = reason.trim();
    reason.eq_ignore_ascii_case("thread not found")
        || reason == format!("no rollout found for thread id {thread}")
        || reason == format!("thread not found: {thread}")
}
