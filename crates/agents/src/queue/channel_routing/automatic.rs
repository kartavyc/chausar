//! One tool-free sample for a new human request. The posted message owns the
//! receipt, and the assignments and visible decision commit together.
use super::*;
use chausar_kernel::job::{self, Job, JobState};
use chausar_kernel::{Event, JobCtx, JobHandler, Kernel, NewJob, Outcome, Subscriber};

const JOB: &str = "agents.route_channel";
const SAMPLE: &str = "Choose recipients automatically";
const STALE: &str =
    "Routing stopped because the request or team changed. Send a new message with an @mention.";
const FAILED: &str = "The lead could not choose recipients. Send a new message with an @mention.";

chausar_kernel::machine! {
    /// An automatic decision for a posted channel request.
    RouteMachine: "channel route" on "channel_route_requests";
    states RouteState {
        Pending = "pending" ("The lead is choosing who should answer."),
        Settled = "settled" final ("The routing decision is in the chat."),
    }
    events RouteEvent { Settle = "settle" }
    Pending: Settle => Settled;
}

pub(crate) struct Admission {
    request_key: Option<String>,
    fingerprint: String,
    quoted: bool,
    pub(crate) channel: bool,
    pub(crate) plain: bool,
}

#[derive(Serialize, Deserialize)]
struct Request {
    message: String,
    room: String,
    roster: Vec<String>,
    actor: Actor,
    device: Option<String>,
    plan: String,
    mark: i64,
}

struct Plan {
    snapshot: Snapshot,
    client: Resolved,
    limit: usize,
    words: String,
}

fn digest(value: &impl Serialize) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(value)?)))
}

impl Admission {
    pub(crate) fn new(
        c: &Ctx,
        i: &MessageSend,
        named_run: Option<&str>,
        return_to: Option<&str>,
    ) -> Result<Option<Self>> {
        let quoted = !i.quotes.is_empty();
        if !quoted
            && (!matches!(c.actor, Actor::Owner | Actor::Person { role: chausar_kernel::Role::Member, .. })
                || c.approval().is_some()
                || named_run.is_some()
                || return_to.is_some())
        {
            return Ok(None);
        }
        let channel = quoted
            || (i.to.is_empty()
                && i.reply_to.is_none()
                && i.mode.is_none_or(|mode| mode == SendMode::Auto)
                && i.page_excerpt.is_none()
                && i.skills.is_empty()
                && i.requested_tool.is_none()
                && !i.text.trim().is_empty()
                && i.text.len() <= MAX_DRAFT);
        let plain = !quoted
            && !i.spoken
            && i.files.is_empty()
            && i.skills.is_empty()
            && i.requested_tool.is_none()
            && i.browser_tab.is_none()
            && i.page_excerpt.is_none();
        // Explicit recipients, replies, queue choices and long text can still
        // carry a direct request ID. Never route them as channel drafts.
        let request_key = match i.request_id.as_deref().map(uuid::Uuid::parse_str) {
            Some(Ok(id)) => Some(digest(&(id.simple().to_string(), &c.actor, c.authenticated_device()))?),
            Some(Err(_)) if channel => return Err(Error::invalid("Use a valid channel request ID.")),
            // Defer validation until the write knows this is a direct chat.
            Some(Err(_)) if plain => None,
            _ if !channel => return Ok(None),
            _ => None,
        };
        Ok(Some(Self {
            request_key,
            fingerprint: digest(&(i, &c.actor, c.authenticated_device()))?,
            quoted,
            channel,
            plain,
        }))
    }

    pub(crate) fn check_writer(&self, c: &Ctx, tx: &Tx, ws: &str) -> Result<()> {
        if self.request_key.is_none() {
            return Err(Error::invalid("Use a valid channel request ID."));
        }
        if c.actor == Actor::Owner && c.is_paired() {
            let device = c.authenticated_device().ok_or_else(chausar_kernel::people::nothing_here)?;
            if !owner_origin::device_is_current(tx, device)? {
                return Err(chausar_kernel::people::nothing_here());
            }
        }
        conversation::channel::writer(tx, c, ws)
    }

    pub(crate) fn duplicate(&self, c: &Ctx, tx: &Tx, room: &str) -> Result<Option<MessageSent>> {
        let Some(key) = &self.request_key else { return Ok(None) };
        let ws = c.workspace()?;
        let old = tx
            .query_row(
                "SELECT id, fingerprint, NULL, 1 FROM channel_route_requests
               WHERE workspace_id=?1 AND conversation_id=?2 AND request_key=?3
             UNION ALL
             SELECT f.message_id, f.fingerprint, f.response,
                    EXISTS(SELECT 1 FROM messages WHERE conversation_id=?2 AND id=f.message_id)
                 OR EXISTS(SELECT 1 FROM queued_messages WHERE conversation_id=?2 AND id=f.message_id
                           AND (c.kind!='direct' OR state IN ('waiting','held','after_stop')))
               FROM channel_continuations f JOIN conversations c ON c.id=f.conversation_id
               WHERE c.workspace_id=?1 AND c.id=?2 AND f.request_key=?3",
                [ws, room, key],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, bool>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, fingerprint, response, present)) = old else { return Ok(None) };
        if self.plain {
            self.check_writer(c, tx, ws)?;
        } else {
            conversation::channel::writer(tx, c, ws)?;
        }
        crate::access::check_chat(tx, ws, &Hand::of(tx, &c.actor)?.people(), room)?;
        if !present || self.fingerprint != fingerprint {
            return Err(changed());
        }
        if self.quoted
            && !tx
                .prepare_cached(
                    "SELECT 1 FROM message_parts WHERE message_id=?1 AND body->>'$.type'='message_quote'
             UNION ALL SELECT 1 FROM queued_messages WHERE id=?1 AND state IN ('waiting','held','after_stop')
             AND EXISTS(SELECT 1 FROM json_each(files) WHERE value->>'$.type'='message_quote') LIMIT 1",
                )?
                .exists([&id])?
        {
            return Err(changed());
        }
        Ok(Some(match response {
            Some(saved) => serde_json::from_str(&saved)?,
            None => accepted(id),
        }))
    }

    /// Keep the admission outcome, never the prompt. A queued message may
    /// move to the transcript or be cancelled before its writer reconnects.
    pub(crate) fn remember(&self, tx: &Tx, room: &str, sent: &MessageSent) -> Result<()> {
        let Some(key) = &self.request_key else { return Ok(()) };
        tx.execute(
            "INSERT INTO channel_continuations(conversation_id, request_key, fingerprint, message_id, response)
             VALUES(?,?,?,?,?)",
            params![room, key, self.fingerprint, sent.message_id, serde_json::to_string(sent)?],
        )?;
        Ok(())
    }

    pub(crate) fn enqueue(
        &self,
        c: &Ctx,
        tx: &Tx,
        chat: &Conversation,
        m: &QueuedMessage,
        people: &[String],
    ) -> Result<Option<MessageSent>> {
        // A deterministic follow-up has its own task. Quoted sends go straight to the chat.
        if self.quoted || m.follow_up.is_some() {
            return Ok(None);
        }
        let Some(channel) = conversation::limits::channel(chat) else { return Ok(None) };
        if chat.state != ConversationState::Open || chausar_kernel::hold::is_held(tx, &chat.workspace_id)? {
            return Ok(None);
        }
        let Some(config) = configuration(tx, channel)? else { return Ok(None) };
        if config.limit == 0 {
            return Ok(None);
        }
        let ws = &chat.workspace_id;
        let mut request = Request {
            message: m.id.clone(),
            room: chat.id.clone(),
            roster: chat.agent_ids.clone(),
            actor: c.actor.clone(),
            device: c.authenticated_device().map(str::to_owned),
            plan: String::new(),
            mark: crate::forget::mark(tx)?,
        };
        if !current_actor(tx, ws, &request)? {
            return Err(changed());
        }
        let s = snapshot(tx, ws, &request.draft(&m.text))?;
        if s.addressed {
            return Ok(None);
        }
        if s.lead.is_none() {
            return Err(Error::invalid("Choose an available lead for this team chat."));
        }
        authorize(tx, ws, chat, &s, people)?;
        let hub = provider(c)?;
        let client = hub.resolve_in(tx, ws, &s.choice)?;
        if !client.runtime.supports_one_request() || !hub.review_available(tx, &client, tx.now)? {
            return Err(Error::new(Code::NotAllowedNow, "The lead’s AI cannot choose recipients right now.")
                .recovery("Choose a recipient with an @mention."));
        }
        put_request(tx, chat, m, &m.sender)?;
        let posted = message::get(tx, &m.id)?;
        request.plan = plan_fingerprint(tx, &hub, &posted, &s, &client, &config)?;
        tx.execute(
            "INSERT INTO channel_route_requests(id,conversation_id,workspace_id,request_key,fingerprint,state,updated_at)
             VALUES(?,?,?,?,?,'pending',?)",
            params![m.id, chat.id, ws, self.request_key, self.fingerprint, tx.now],
        )?;
        tx.enqueue(
            NewJob::new(ws, JOB, json!(request))
                .attempts(1)
                .lane(format!("{JOB}:{channel}"))
                .dedupe(format!("{JOB}:{}", m.id)),
        )?;
        Ok(Some(accepted(m.id.clone())))
    }
}

fn accepted(id: String) -> MessageSent {
    MessageSent { message_id: id, run_id: None, delivery: Delivery::Queued, reason: None }
}

#[derive(Serialize)]
struct Configuration {
    revision: String,
    limit: usize,
}

fn configuration(db: &Connection, channel: &str) -> Result<Option<Configuration>> {
    Ok(db
        .query_row(
            "SELECT c.channel_revision, c.channel_handoff_limit FROM channel_automatic_routing r
         JOIN conversations c ON c.id=r.conversation_id WHERE c.id=? AND c.state='open'",
            [channel],
            |r| Ok(Configuration { revision: r.get(0)?, limit: r.get::<_, u32>(1)? as usize }),
        )
        .optional()?)
}

fn archived_since(db: &Connection, room: &str, channel: &str, mark: i64) -> Result<bool> {
    // A restore opens the chat again but does not revive a request from its previous lifecycle.
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM events WHERE entity_id IN (?1,?2) AND seq>?3
             AND topic='conversations' AND kind='state' AND data->>'$.event'='archive'",
        )?
        .exists(params![room, channel, mark])?)
}

fn current_actor(tx: &Tx, ws: &str, request: &Request) -> Result<bool> {
    match &request.actor {
        Actor::Person { device_id, role: chausar_kernel::Role::Member } => tx.member_can_write(device_id, ws),
        Actor::Owner => match &request.device {
            None => Ok(true),
            Some(id) => owner_origin::device_is_current(tx, id),
        },
        _ => Ok(false),
    }
}

fn authorize(tx: &Tx, ws: &str, chat: &Conversation, s: &Snapshot, people: &[String]) -> Result<()> {
    crate::access::check_chat(tx, ws, people, &chat.id)?;
    for a in &s.members {
        crate::access::check(tx, ws, people, &a.id)?;
    }
    Ok(())
}

fn plan_fingerprint(
    db: &Connection,
    hub: &ProviderHub,
    m: &message::Message,
    s: &Snapshot,
    client: &Resolved,
    config: &Configuration,
) -> Result<String> {
    digest(&(
        &m.id,
        &m.parts,
        m.edited_at,
        &s.chat.agent_ids,
        &s.members,
        &s.lead,
        identity(client),
        hub.review_account_revision(db, client)?,
        config,
    ))
}

impl Request {
    fn draft(&self, text: &str) -> Draft {
        Draft {
            conversation_id: self.room.clone(),
            expected_agents: self.roster.clone(),
            text: text.into(),
            files: vec![],
            expect_files: None,
        }
    }

    fn load(&self, tx: &Tx, ws: &str, hub: &ProviderHub, before_call: bool) -> Result<Plan> {
        if !pending(tx, &self.message)?
            || !current_actor(tx, ws, self)?
            || crate::forget::since(tx, ws, self.mark)?
        {
            return Err(changed());
        }
        let m = message::in_workspace(tx, ws, &self.message)?;
        if m.conversation_id != self.room || m.sender != Sender::of(&self.actor) {
            return Err(changed());
        }
        let words = m
            .parts
            .iter()
            .find_map(|part| match part {
                Part::Text { text } => Some(text.clone()),
                _ => None,
            })
            .ok_or_else(changed)?;
        let s = snapshot(tx, ws, &self.draft(&words))?;
        let channel = conversation::limits::channel(&s.chat).ok_or_else(changed)?;
        let config = configuration(tx, channel)?.ok_or_else(changed)?;
        if s.addressed
            || s.lead.is_none()
            || config.limit == 0
            || archived_since(tx, &self.room, channel, self.mark)?
            || conversation::history_changed_since(tx, &self.room, self.mark)?
            || conversation::history_changed_since(tx, channel, self.mark)?
        {
            return Err(changed());
        }
        let people = Hand::of(tx, &self.actor)?.people();
        authorize(tx, ws, &s.chat, &s, &people)?;
        let client = hub.resolve_in(tx, ws, &s.choice)?;
        if before_call
            && (!client.runtime.supports_one_request() || !hub.review_available(tx, &client, tx.now)?)
        {
            return Err(changed());
        }
        let fingerprint = plan_fingerprint(tx, hub, &m, &s, &client, &config)?;
        if fingerprint != self.plan {
            return Err(changed());
        }
        Ok(Plan { snapshot: s, client, limit: config.limit, words })
    }
}

pub(crate) fn pending(db: &Connection, id: &str) -> Result<bool> {
    Ok(db
        .prepare_cached("SELECT 1 FROM channel_route_requests WHERE id=? AND state='pending'")?
        .exists([id])?)
}

pub(crate) fn remember_removed(tx: &Tx, id: &str) -> Result<()> {
    // The routing row cascades with the message. Keep its request receipt so a retry cannot post it again.
    tx.execute(
        "INSERT INTO channel_continuations(conversation_id, request_key, fingerprint, message_id, response)
         SELECT conversation_id, request_key, fingerprint, id, ?2 FROM channel_route_requests
         WHERE id=?1 AND request_key IS NOT NULL",
        params![id, serde_json::to_string(&accepted(id.to_owned()))?],
    )?;
    Ok(())
}

fn notice(tx: &Tx, ws: &str, r: &Request, parts: Vec<Part>) -> Result<()> {
    let id = message::insert(
        tx,
        NewMessage {
            reply_to: Some(r.message.clone()),
            ..NewMessage::new(ws, &r.room, &Sender::Chausar, parts)
        },
    )?;
    tx.execute("UPDATE message_parts SET item=? WHERE message_id=? AND idx=0", [MARK, &id])?;
    tx.advance::<RouteMachine>(&r.message, RouteEvent::Settle, None)?;
    Ok(())
}

/// Settle pending assignments here. The usual job subscriber cannot run during a pause.
pub(crate) fn pause(tx: &Tx, ws: &str) -> Result<()> {
    let mut q = tx.prepare(
        "SELECT id FROM jobs WHERE workspace_id=? AND kind=? AND state IN ('queued','running','waiting')",
    )?;
    let ids = q.query_map([ws, JOB], |row| row.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        let request: Request = serde_json::from_value(job::get(tx, &id)?.payload)?;
        tx.cancel_job(&id, "Workspace paused")?;
        if pending(tx, &request.message)? {
            notice(tx, ws, &request, vec![Part::note("This work was stopped.")])?;
        }
    }
    Ok(())
}

fn failure(c: &Ctx, ws: &str, r: &Request, words: &str) -> Result<()> {
    c.write(|tx| {
        if pending(tx, &r.message)? {
            notice(tx, ws, r, vec![Part::note(words)])?;
        }
        Ok(())
    })
}

fn assign(tx: &Tx, ws: &str, r: &Request, plan: Plan, picks: Vec<Pick>) -> Result<()> {
    let s = plan.snapshot;
    let lead = s.members.iter().find(|a| Some(&a.id) == s.lead.as_ref()).ok_or_else(changed)?;
    let name = &lead.name;
    let headline = if picks.is_empty() {
        format!("{name} will answer this request.")
    } else {
        format!("{name} chose these recipients.")
    };
    let mut parts = vec![Part::note(headline)];
    let chosen = if picks.is_empty() {
        vec![Pick { agent_id: lead.id.clone(), reason: String::new() }]
    } else {
        picks
    };
    for pick in chosen {
        let member = s.members.iter().find(|a| a.id == pick.agent_id).ok_or_else(changed)?;
        if !pick.reason.is_empty() {
            parts.push(Part::note(format!("{}: {}", member.name, pick.reason)));
        }
        let mut root = NewRun::new(&r.room, &member.id, RunKind::Chat, &plan.words, &r.actor).input(
            kind::MESSAGE,
            Some(r.message.clone()),
            &plan.words,
        );
        root.channel_request_id = Some(r.message.clone());
        root.key = Some(format!("{ROOT}{}:{}", r.message, member.id));
        let task = crate::task::start_channel_root(tx, ws, root)?;
        parts.push(Part::Card { kind: CardKind::Task, id: task });
    }
    notice(tx, ws, r, parts)?;
    flow::next(tx, &r.room)
}

struct RouteJob;

#[async_trait::async_trait]
impl JobHandler for RouteJob {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let r: Request = job.payload()?;
        let ws = job.workspace()?;
        let hub = provider(&job)?;
        let checked = |tx: &Tx, before_call| {
            if job.cancel.is_cancelled() || job::get(tx, &job.job.id)?.state != JobState::Running {
                return Err(cancelled());
            }
            r.load(tx, ws, &hub, before_call)
        };
        let plan = match job.write(|tx| checked(tx, true)) {
            Ok(plan) => plan,
            Err(_) => {
                failure(&job, ws, &r, STALE)?;
                return Outcome::done();
            }
        };
        if let Some(hold) = job.read(chausar_providers::manage::ProgramHold::read)?
            && hold.affects(&plan.snapshot.choice)
        {
            return Ok(Outcome::Wait { key: chausar_providers::manage::PROGRAM_READY.into(), until: None });
        }
        let lead = plan.snapshot.lead.as_deref().ok_or_else(changed)?;
        let id = format!("route:{}", r.message);
        let mut sampled = None;
        // The step and external receipt contain no model output. If interrupted
        // after billing, recovery reports the interruption without asking again.
        let receipt = job
            .step("selection", || async {
                job.external(
                    JOB,
                    &id,
                    SAMPLE,
                    json!({"conversation_id": r.room, "agent_id": lead, "provider": plan.client.provider_id}),
                    || async {
                        let fresh = match job.write(|tx| checked(tx, true)) {
                            Ok(fresh) => fresh,
                            Err(e) => return Dispatch::Rejected(e),
                        };
                        let sampling = job.ctx.clone().with_cancel(job.cancel.child_token());
                        let _cancel = sampling.cancel.clone().drop_guard();
                        let thought = selection(&id, &fresh.snapshot, lead, &fresh.words, fresh.limit);
                        match tokio::time::timeout(
                            std::time::Duration::from_secs(45),
                            crate::brain::review_on(&sampling, thought, fresh.client),
                        )
                        .await
                        {
                            Ok(Ok(answer)) => {
                                sampled = Some(validated(answer, &fresh.snapshot, fresh.limit));
                                Dispatch::Confirmed(Value::Null)
                            }
                            _ => Dispatch::Unknown(SAMPLE.into()),
                        }
                    },
                )
                .await
                .map(drop)
            })
            .await;
        let Some(Ok(picks)) = sampled.filter(|_| receipt.is_ok()) else {
            failure(&job, ws, &r, FAILED)?;
            return Outcome::done();
        };
        let applied = job.write(|tx| assign(tx, ws, &r, checked(tx, false)?, picks));
        if let Err(e) = applied {
            if e.code == Code::Internal {
                return Err(e);
            }
            failure(&job, ws, &r, STALE)?;
        }
        Outcome::done()
    }

    async fn gave_up(&self, k: &Kernel, job: &Job, _error: &Error) {
        if let Err(e) = close_failed_job(k, job) {
            tracing::warn!(job = %job.id, error = ?e, "could not close automatic channel routing");
        }
    }
}

fn close_failed_job(k: &Kernel, job: &Job) -> Result<()> {
    let Some(ws) = job.workspace_id.as_deref().filter(|_| job.kind == JOB) else { return Ok(()) };
    let r = serde_json::from_value(job.payload.clone())?;
    failure(&k.ctx(Actor::system(JOB), Some(ws)), ws, &r, FAILED)
}

struct StopRouting;

#[async_trait::async_trait]
impl Subscriber for StopRouting {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if e.kind == "state" && e.data["to"] == "cancelled" {
            let job = k.db().read(|db| job::get(db, &e.entity_id))?;
            close_failed_job(k, &job)?;
        }
        Ok(())
    }
}

pub(super) fn register(s: &mut Setup) {
    s.machine::<RouteMachine>();
    s.job(JOB, RouteJob);
    s.subscribe("agents.route_channel_cancelled", &["jobs"], StopRouting);
}
