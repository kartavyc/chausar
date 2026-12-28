//! One clock per tools/call. The SDK's progress timeout cannot pause for an
//! owner question, so use the token it puts on the wire and time the whole request here.
#[cfg(test)]
mod tests;

use super::{Client, McpServer, McpTool};
use chausar_kernel::Ctx;
use rmcp::ServiceError;
use rmcp::model::{
    CallToolRequest, CancelledNotificationParam, ClientRequest, ProgressToken, RequestId, ServerResult,
};
use rmcp::service::PeerRequestOptions;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

const IDLE: Duration = Duration::from_secs(6 * 60);
const ACTIVE: Duration = Duration::from_secs(15 * 60);
pub(super) const CEILING: Duration = Duration::from_secs(ACTIVE.as_secs() + 15 * 60);
// Let the call end first, even when HTTP has yet to return headers.
pub(super) const HTTP_TIMEOUT: Duration = Duration::from_secs(CEILING.as_secs() + 60);

struct Deadlines {
    idle: Instant,
    active: Instant,
    ceiling: Instant,
    paused: bool,
}

impl Deadlines {
    fn next(&self) -> Instant {
        if self.paused { self.ceiling } else { self.idle.min(self.active).min(self.ceiling) }
    }
}

#[derive(Clone)]
pub(super) struct Clock(watch::Sender<Deadlines>);

impl Clock {
    fn new() -> Self {
        let now = Instant::now();
        Self(watch::Sender::new(Deadlines {
            idle: now + IDLE,
            active: now + ACTIVE,
            ceiling: now + CEILING,
            paused: false,
        }))
    }

    fn progress(&self) {
        self.0.send_if_modified(|d| {
            let now = Instant::now();
            if d.paused || now >= d.next() {
                return false;
            }
            d.idle = now + IDLE;
            true
        });
    }

    // Only the one question accepted by forms::Session can suspend this call.
    pub(super) fn pause(&self) -> Option<Pause> {
        let mut pause = None;
        self.0.send_if_modified(|d| {
            let now = Instant::now();
            if d.paused || now >= d.next() {
                return false;
            }
            d.paused = true;
            pause = Some(Pause(self.clone(), now));
            true
        });
        pause
    }

    async fn expired(&self) -> ServiceError {
        let mut deadlines = self.0.subscribe();
        loop {
            let next = {
                let d = deadlines.borrow_and_update();
                let next = d.next();
                if Instant::now() >= next {
                    let timeout = if next == d.ceiling {
                        CEILING
                    } else if next == d.active {
                        ACTIVE
                    } else {
                        IDLE
                    };
                    return ServiceError::Timeout { timeout };
                }
                next
            };
            tokio::select! {
                _ = sleep_until(next) => {},
                _ = deadlines.changed() => {},
            }
        }
    }
}

pub(super) struct Pause(Clock, Instant);

impl Drop for Pause {
    fn drop(&mut self) {
        let Self(clock, started) = self;
        clock.0.send_modify(|d| {
            let now = Instant::now();
            d.active += now - *started;
            d.idle = now + IDLE;
            d.paused = false;
        });
    }
}

/// Tokens are unique within one connection, including concurrent calls.
#[derive(Default)]
pub(super) struct Calls(Mutex<HashMap<ProgressToken, Clock>>);

impl Calls {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<ProgressToken, Clock>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn report(&self, token: &ProgressToken) {
        if let Some(clock) = self.lock().get(token) {
            clock.progress();
        }
    }
}

struct InFlight<'a> {
    client: &'a Client,
    token: ProgressToken,
    cancel: Option<RequestId>,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.client.service().progress.lock().remove(&self.token);
        // Timeout and caller cancellation both drop the pending future.
        // Never wait on a stalled transport or cancel a sibling request.
        if let Some(id) = self.cancel.take() {
            let peer = self.client.peer().clone();
            tokio::spawn(async move {
                let _ = peer.notify_cancelled(CancelledNotificationParam::new(Some(id), None)).await;
            });
        }
    }
}

pub(super) async fn call(
    client: &Client,
    ctx: &Ctx,
    server: &McpServer,
    tool: &McpTool,
    request: CallToolRequest,
) -> Result<ServerResult, ServiceError> {
    let clock = Clock::new();
    let _lease = client.service().tool_call(ctx, server, tool, &request, clock.clone());
    let response = async {
        let handle = client
            .peer()
            .send_cancellable_request(
                ClientRequest::CallToolRequest(request),
                PeerRequestOptions::no_options(),
            )
            .await?;
        let mut call =
            InFlight { client, token: handle.progress_token.clone(), cancel: Some(handle.id.clone()) };
        client.service().progress.lock().insert(call.token.clone(), clock.clone());
        let result = handle.await_response().await;
        call.cancel = None;
        result
    };
    tokio::select! {
        biased;
        error = clock.expired() => Err(error),
        result = response => result,
    }
}
