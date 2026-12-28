//! One opt-in reply and one owner-reviewed answer on an approved outbound call.
//! The session and caller text live only in this engine's memory.
mod reply;
mod webhook;

use super::calls::{PhoneCall, PhoneParties};
use super::receipt_recovery::{self, Callback};
use super::review::{self, PhoneLanguage, PhoneMessage, PhoneReview};
use super::{PhoneLine, changed, line, media, token_name, twilio};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, DONE, Done, Empty, Error, Kernel, Ms, Op, Result, SECOND, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub(super) use webhook::{opening, routes};

// Ring timeout plus the provider's maximum connected time.
const CALL_TIME: Ms = 85 * SECOND;
const REVIEW_TIME: Ms = 22 * SECOND;
const MAX_SESSIONS: usize = 32;

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct Prompts {
    disclosure: String,
    opt_in: String,
    listen: String,
}

pub(super) fn prompts(language: &PhoneLanguage) -> Prompts {
    let (disclosure, opt_in, listen) = match language {
        PhoneLanguage::English => (
            "This is an automated call. You can give one optional reply. Twilio will turn your words into text for the owner to read privately. Please leave out sensitive information. To decline, hang up or do nothing.",
            "To agree and give a reply, press 1 now.",
            "Please give one short reply, then wait a moment for the owner.",
        ),
        PhoneLanguage::Hindi => (
            "यह एक स्वचालित कॉल है। आप चाहें तो एक जवाब दे सकते हैं। ट्विलियो आपकी बात को लिखित रूप में बदलेगा, जिसे सिर्फ़ मालिक पढ़ेंगे। कृपया संवेदनशील जानकारी न दें। अगर आप सहमत नहीं हैं, तो फ़ोन काट दें या कुछ न करें।",
            "अगर आप सहमत हैं और जवाब देना चाहते हैं, तो अब 1 दबाएँ।",
            "कृपया एक छोटा जवाब दें और फिर मालिक के जवाब का थोड़ा इंतज़ार करें।",
        ),
    };
    Prompts { disclosure: disclosure.into(), opt_in: opt_in.into(), listen: listen.into() }
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ConversationKey {
    line_id: String,
    review_id: String,
}

#[derive(Clone)]
struct Grant {
    line: PhoneLine,
    message: PhoneMessage,
    consent_id: String,
    origin: String,
    parties: PhoneParties,
}

impl Grant {
    fn callback_matches(&self, event: &Callback) -> bool {
        self.line.account == event.account
            && (self.parties.sid.is_empty() || self.parties.sid == event.call)
            && self.parties.from == event.from
            && self.parties.to == event.to
    }

    fn same_parties(&self, other: &PhoneParties) -> bool {
        self.parties.line_id == other.line_id
            && self.parties.from == other.from
            && self.parties.to == other.to
    }
}

enum Phase {
    Dialing,
    Consent,
    Listening { consent: [u8; 32] },
    Finished,
    Reply { text: String, speech: [u8; 32], review_hash: Option<String> },
}

struct Session {
    grant: Grant,
    review_id: String,
    revision: i64,
    deadline: Instant,
    expires_at: Ms,
    phase: Phase,
}

impl Session {
    fn matches(&self, key: &ConversationKey) -> bool {
        self.grant.line.id == key.line_id && self.review_id == key.review_id
    }

    fn expired(&self, k: &Kernel) -> bool {
        Instant::now() >= self.deadline || k.now() >= self.expires_at
    }

    fn valid(&self, c: &Ctx, ws: &str) -> bool {
        !c.k.stopping().is_cancelled()
            && media::workspace_revision(c, ws).is_ok_and(|rev| rev == self.revision)
            && line(c).is_ok_and(|line| line.as_ref() == Some(&self.grant.line))
            && receipt_recovery::origin(c).as_ref() == Some(&self.grant.origin)
            && c.k.vault().get(&token_name(&self.grant.line.id)).is_ok_and(|token| token.is_some())
            && !self.expired(&c.k)
    }

    // The exact dial receipt proves the SID even if Twilio's create request
    // is still waiting for its HTTP acknowledgement.
    fn proved_call(&self, db: &Connection, ws: &str) -> Result<Option<String>> {
        let parties = &self.grant.parties;
        Ok(db
            .query_row(
                "SELECT CASE state WHEN 'sending' THEN json_extract(response,'$.callback_sid')
                               ELSE json_extract(response,'$.parties.sid') END
             FROM receipts WHERE workspace_id=?1 AND tool='phone.speak' AND key=?2
                AND json_extract(request,'$.line_id')=?3 AND json_extract(request,'$.callback_review')=?4
                AND json_extract(request,'$.from')=?5 AND json_extract(request,'$.to')=?6
                AND json_extract(request,'$.incoming_sid') IS NULL
                AND ((state='sending' AND json_type(response,'$.callback_sid')='text'
                        AND json_type(response,'$.callback_conflict') IS NULL)
                    OR (state='confirmed' AND json_type(response,'$.parties.sid')='text'
                        AND json_extract(response,'$.status') IN ('queued','ringing','in-progress')))",
                params![
                    ws,
                    format!("verified:phone.speak:{}", self.grant.consent_id),
                    parties.line_id,
                    self.review_id,
                    parties.from,
                    parties.to,
                ],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn proves_call(&self, db: &Connection, ws: &str, sid: &str) -> Result<bool> {
        Ok(self.proved_call(db, ws)?.as_deref() == Some(sid))
    }
}

#[derive(Default)]
struct Sessions(Mutex<HashMap<String, Session>>);

impl Sessions {
    fn find(k: &Kernel) -> Result<Arc<Self>> {
        k.ext::<Self>().ok_or_else(|| Error::internal("missing phone conversations"))
    }

    fn lock(&self) -> Result<MutexGuard<'_, HashMap<String, Session>>> {
        self.0.lock().map_err(|_| Error::internal("phone conversation lock"))
    }

    fn change<T>(
        &self,
        c: &Ctx,
        key: &ConversationKey,
        f: impl FnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        let ws = c.workspace()?;
        let mut entries = self.lock()?;
        let session = entries.get_mut(ws).filter(|s| s.matches(key)).ok_or_else(stale)?;
        if !session.valid(c, ws) {
            entries.remove(ws);
            return Err(stale());
        }
        if c.cancel.is_cancelled() {
            return Err(stale());
        }
        f(session)
    }

    async fn authorized<T>(
        &self,
        c: &Ctx,
        key: &ConversationKey,
        grant: &Grant,
        f: impl FnOnce(&Tx, &mut Session) -> Result<T>,
    ) -> Result<T> {
        let ws = c.workspace()?;
        match review::with_consent(c, &grant.message, |tx, id| {
            if id != grant.consent_id {
                return Err(stale());
            }
            Ok(self.change(c, key, |s| {
                if !s.grant.parties.sid.is_empty() && !s.proves_call(tx, ws, &s.grant.parties.sid)? {
                    return Ok(None);
                }
                f(tx, s).map(Some)
            }))
        })
        .await
        {
            Ok(Ok(Some(result))) => Ok(result),
            Ok(Err(error)) => Err(error),
            result => {
                if !c.cancel.is_cancelled() {
                    self.forget(ws, key);
                }
                Err(result.err().unwrap_or_else(stale))
            }
        }
    }

    fn remove(&self, matches: impl Fn(&str, &Session) -> bool) {
        if let Ok(mut entries) = self.lock() {
            entries.retain(|ws, s| !matches(ws, s));
        }
    }

    fn forget(&self, ws: &str, key: &ConversationKey) {
        self.remove(|workspace, s| workspace == ws && s.matches(key));
    }

    fn expire(self: &Arc<Self>, deadline: Instant) {
        let sessions = Arc::downgrade(self);
        tokio::spawn(async move {
            tokio::time::sleep_until(deadline.into()).await;
            if let Some(sessions) = sessions.upgrade() {
                sessions.remove(|_, s| s.deadline <= Instant::now());
            }
        });
    }
}

pub(super) fn access(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can review caller replies."));
    }
    c.workspace()
}

fn stale() -> Error {
    Error::conflict("This phone conversation is no longer ready for a reply.")
}

pub(super) fn no_callback() -> Error {
    Error::unavailable("Set up the public HTTPS phone callback before asking for a reply.")
}

pub(super) struct Dial {
    sessions: Arc<Sessions>,
    workspace: String,
    key: ConversationKey,
    accepted: bool,
}

impl Dial {
    pub fn new(c: &Ctx, review: &PhoneReview) -> Result<Self> {
        Ok(Self {
            sessions: Sessions::find(&c.k)?,
            workspace: access(c)?.into(),
            key: ConversationKey {
                line_id: review.request.line_id.clone(),
                review_id: review.review_id.clone(),
            },
            accepted: false,
        })
    }

    pub fn send(
        &self,
        c: &Ctx,
        line: &PhoneLine,
        review: &PhoneReview,
        revision: i64,
        post: &mut twilio::Submission,
    ) -> Result<()> {
        let mut entries = self.sessions.lock()?;
        let ws = &self.workspace;
        entries.retain(|_, s| !s.expired(&c.k));
        if let Some(session) = entries.get(ws).filter(|s| s.valid(c, ws)) {
            if !session.matches(&self.key) {
                return Err(Error::conflict("A phone conversation is already open. Wait for it to end."));
            }
            return post.try_send();
        }
        // Once bytes left, an expired or removed grant must never reappear.
        if post.started() {
            return Err(stale());
        }
        if entries.len() >= MAX_SESSIONS {
            return Err(Error::conflict("A phone conversation is already open. Wait for it to end."));
        }
        let origin = review.callback_origin.clone().ok_or_else(no_callback)?;
        let deadline = Instant::now() + Duration::from_millis(CALL_TIME as u64);
        let pending = Session {
            grant: Grant {
                line: line.clone(),
                message: review.request.clone(),
                consent_id: review.consent_id.clone(),
                origin,
                parties: PhoneParties {
                    line_id: line.id.clone(),
                    sid: String::new(),
                    from: line.number.clone(),
                    to: review.request.peer.clone(),
                },
            },
            review_id: self.key.review_id.clone(),
            revision,
            deadline,
            expires_at: c.k.now() + CALL_TIME,
            phase: Phase::Dialing,
        };
        if !pending.valid(c, ws) {
            return Err(changed());
        }
        post.try_send()?;
        if post.started() {
            entries.insert(ws.clone(), pending);
            self.sessions.expire(deadline);
        }
        Ok(())
    }

    pub fn accepted(&mut self, c: &Ctx, call: &PhoneCall) {
        if call.incoming || !matches!(call.status.as_str(), "queued" | "ringing" | "in-progress") {
            return;
        }
        self.accepted = self
            .sessions
            .change(c, &self.key, |session| {
                let sid = &session.grant.parties.sid;
                if !session.grant.same_parties(&call.parties) || (!sid.is_empty() && sid != &call.parties.sid)
                {
                    return Err(stale());
                }
                if matches!(session.phase, Phase::Dialing) {
                    session.grant.parties.sid.clone_from(&call.parties.sid);
                    session.phase = Phase::Consent;
                }
                Ok(())
            })
            .is_ok();
    }
}

impl Drop for Dial {
    fn drop(&mut self) {
        if !self.accepted {
            self.sessions.forget(&self.workspace, &self.key);
        }
    }
}

pub(super) fn completed(k: &Kernel, line: &str, review: &str, event: &Callback) {
    if let Ok(sessions) = Sessions::find(k) {
        sessions.remove(|_, s| {
            s.grant.line.id == line && s.review_id == review && s.grant.callback_matches(event)
        });
    }
}

// This receives only calls verified by the history operation against this line and workspace.
pub(super) fn observed(c: &Ctx, call: &PhoneCall) {
    if call.incoming || matches!(call.status.as_str(), "queued" | "ringing" | "in-progress") {
        return;
    }
    if let (Ok(ws), Ok(sessions)) = (c.workspace(), Sessions::find(&c.k)) {
        sessions.remove(|workspace, s| {
            workspace == ws
                && (s.grant.parties == call.parties
                    || (s.grant.parties.sid.is_empty()
                        && s.grant.same_parties(&call.parties)
                        && c.read(|db| s.proves_call(db, ws, &call.parties.sid)).unwrap_or(false)))
        });
    }
}

pub(super) fn hangup(c: &Ctx, parties: &PhoneParties) {
    if let (Ok(ws), Ok(sessions)) = (c.workspace(), Sessions::find(&c.k)) {
        sessions.remove(|workspace, s| workspace == ws && s.grant.parties == *parties);
    }
}

pub(super) fn disconnect(c: &Ctx, line: &str) {
    if let (Ok(ws), Ok(sessions)) = (c.workspace(), Sessions::find(&c.k)) {
        sessions.remove(|workspace, s| workspace == ws && s.grant.line.id == line);
    }
}

async fn close(c: Ctx, key: ConversationKey) -> Result<Done> {
    let ws = access(&c)?;
    let sessions = Sessions::find(&c.k)?;
    c.write(|tx| {
        review::revoke(tx, ws, &key.line_id, &key.review_id)?;
        sessions.forget(ws, &key);
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.provide(Arc::new(Sessions::default()));
    s.ops.add(
        Op::read("phone.conversation_available", "Check phone conversation availability").ui_only(),
        |c: Ctx, _: Empty| async move { Ok(access(&c).is_ok() && receipt_recovery::origin(&c).is_some()) },
    );
    s.ops.add(Op::write("phone.conversation_close", "Clear the private caller reply").ui_only(), close);
    reply::register(s);
}
