//! One local, explicitly approved two-way call. The carrier path has no duplex transport.
mod loopback;

use chausar_kernel::{Code, Ctx, DONE, Done, Empty, Error, MINUTE, Ms, Op, Result, SECOND, Setup, new_id};
use chausar_kernel::{base, hold};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const LINE: &str = "loopback-line";
const CALL_TIME: Ms = 60 * SECOND;
const REVIEW_TIME: Ms = 2 * MINUTE;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum PhoneMediaTransport {
    Loopback,
    Twilio,
}

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PhoneMediaCall {
    transport: PhoneMediaTransport,
    line_id: String,
    call_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PhoneMediaReviewRequest {
    transport: PhoneMediaTransport,
}

#[derive(Serialize, JsonSchema)]
struct PhoneMediaReview {
    call: PhoneMediaCall,
    from: &'static str,
    to: &'static str,
    duration_ms: Ms,
    exchanges: u8,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PhoneMediaApproval {
    call: PhoneMediaCall,
    consent: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PhoneMediaTurnRequest {
    call: PhoneMediaCall,
    sequence: u8,
}

#[derive(Serialize, JsonSchema)]
struct PhoneMediaTurn {
    sequence: u8,
    caller: loopback::Phrase,
    assistant: loopback::Phrase,
    active: bool,
}

enum Phase {
    Review,
    Active { next: u8, transport: loopback::Call },
}

struct Session {
    workspace: String,
    workspace_revision: i64,
    call: PhoneMediaCall,
    phase: Phase,
    expires_at: Ms,
    deadline: Instant,
}

impl Session {
    fn for_call(&mut self, workspace: &str, call: &PhoneMediaCall) -> Result<&mut Self> {
        if self.workspace != workspace || self.call != *call {
            return Err(super::changed());
        }
        Ok(self)
    }

    fn set_deadline(&mut self, now: Ms, duration: Ms) {
        self.expires_at = now + duration;
        self.deadline = Instant::now() + Duration::from_millis(duration as u64);
    }
}

// No media or transcript is persisted or emitted. The transports have no background producer.
#[derive(Default)]
struct Sessions(Mutex<Option<Session>>);

impl Sessions {
    fn lock(&self) -> Result<MutexGuard<'_, Option<Session>>> {
        self.0.lock().map_err(|_| Error::internal("phone media session lock"))
    }
}

fn available(transport: PhoneMediaTransport) -> bool {
    transport == PhoneMediaTransport::Loopback && cfg!(debug_assertions)
}

fn access(c: &Ctx, transport: PhoneMediaTransport) -> Result<(&str, Arc<Sessions>)> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can use two-way call tests."));
    }
    if !available(transport) {
        return Err(Error::unavailable("Two-way audio is unavailable for this phone transport."));
    }
    let workspace = c.workspace()?;
    let sessions = c.k.ext::<Sessions>().ok_or_else(|| Error::internal("missing phone media sessions"))?;
    Ok((workspace, sessions))
}

fn expired() -> Error {
    Error::conflict("This two-way call needs a fresh review.")
}

fn workspace_revision(c: &Ctx, workspace: &str) -> Result<i64> {
    c.read(|db| {
        if base::workspace(db, workspace)?.state != base::WorkspaceState::Active {
            return Err(Error::new(Code::NotAllowedNow, "Restore this workspace before using phone calls."));
        }
        if hold::is_held(db, workspace)? {
            return Err(Error::new(Code::NotAllowedNow, "Wake this workspace before using phone calls."));
        }
        // Archiving or holding and then restoring the workspace cannot revive a grant.
        Ok(db.query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM events WHERE workspace_id=?
             AND (topic='holds' OR (topic='workspaces' AND kind='state'))",
            [workspace],
            |row| row.get(0),
        )?)
    })
}

fn change<T>(
    c: &Ctx,
    transport: PhoneMediaTransport,
    f: impl FnOnce(&str, i64, &mut Option<Session>) -> Result<T>,
) -> Result<T> {
    let (workspace, sessions) = access(c, transport)?;
    let mut slot = sessions.lock()?;
    if slot.as_ref().is_some_and(|s| s.deadline <= Instant::now() || s.expires_at <= c.k.now()) {
        *slot = None;
    }
    let revision = workspace_revision(c, workspace);
    if slot
        .as_ref()
        .is_some_and(|s| s.workspace == workspace && revision.as_ref().ok() != Some(&s.workspace_revision))
    {
        *slot = None;
    }
    if c.cancel.is_cancelled() || c.k.stopping().is_cancelled() {
        return Err(Error::new(Code::Cancelled, "Stopped."));
    }
    f(workspace, revision?, &mut slot)
}

async fn review(c: Ctx, input: PhoneMediaReviewRequest) -> Result<PhoneMediaReview> {
    change(&c, input.transport, |workspace, revision, slot| {
        if let Some(session) = slot
            && (session.workspace != workspace || matches!(session.phase, Phase::Active { .. }))
        {
            return Err(Error::conflict("A two-way call or review is already open on this computer."));
        }
        let call =
            PhoneMediaCall { transport: input.transport, line_id: LINE.into(), call_id: new_id("phm") };
        let now = c.k.now();
        *slot = Some(Session {
            workspace: workspace.into(),
            workspace_revision: revision,
            call: call.clone(),
            phase: Phase::Review,
            expires_at: now + REVIEW_TIME,
            deadline: Instant::now() + Duration::from_millis(REVIEW_TIME as u64),
        });
        Ok(PhoneMediaReview {
            call,
            from: "+12025550102",
            to: "+12025550101",
            duration_ms: CALL_TIME,
            exchanges: loopback::EXCHANGES,
        })
    })
}

async fn start(c: Ctx, input: PhoneMediaApproval) -> Result<Done> {
    change(&c, input.call.transport, |workspace, _, slot| {
        let session = slot.as_mut().ok_or_else(expired)?.for_call(workspace, &input.call)?;
        if !matches!(session.phase, Phase::Review) {
            return Err(expired());
        }
        if !input.consent {
            return Err(Error::new(Code::Denied, "Approve this call and its private transcript first."));
        }
        session.phase = Phase::Active { next: 1, transport: loopback::Call::new() };
        session.set_deadline(c.k.now(), CALL_TIME);
        Ok(DONE)
    })
}

async fn turn(c: Ctx, input: PhoneMediaTurnRequest) -> Result<PhoneMediaTurn> {
    change(&c, input.call.transport, |workspace, _, slot| {
        let session = slot.as_mut().ok_or_else(expired)?.for_call(workspace, &input.call)?;
        let Phase::Active { next, transport } = &mut session.phase else { return Err(expired()) };
        if input.sequence != *next {
            return Err(Error::conflict("This audio exchange is out of order."));
        }
        let exchange = transport.exchange(*next);
        let active = exchange.is_ok() && *next < loopback::EXCHANGES;
        if active {
            *next += 1;
        } else {
            *slot = None;
        }
        let (caller, assistant) = exchange?;
        Ok(PhoneMediaTurn { sequence: input.sequence, caller, assistant, active })
    })
}

async fn stop(c: Ctx, call: PhoneMediaCall) -> Result<Done> {
    let (workspace, sessions) = access(&c, call.transport)?;
    let mut slot = sessions.lock()?;
    slot.as_mut().ok_or_else(expired)?.for_call(workspace, &call)?;
    *slot = None;
    Ok(DONE)
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Sessions::default()));
    s.ops.add(
        Op::read("phone.media_available", "Check two-way phone test availability").ui_only(),
        |c: Ctx, _: Empty| async move { Ok(c.is_host_owner() && available(PhoneMediaTransport::Loopback)) },
    );
    s.ops.add(Op::write("phone.media_review", "Review one two-way phone test").ui_only(), review);
    s.ops.add(Op::write("phone.media_start", "Approve and start one two-way phone test").ui_only(), start);
    s.ops.add(Op::write("phone.media_turn", "Exchange one turn of test audio").ui_only(), turn);
    s.ops.add(Op::write("phone.media_stop", "Stop this two-way phone test").ui_only(), stop);
}
