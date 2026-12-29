//! A server's follow-up is an owner decision inside an already authorised
//! call. It is never a chat message, a durable permission or a replayable job.
mod fields;
mod write;
use super::*;
use chausar_kernel::{Actor, policy};
use rmcp::model::{
    ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationCapability, FormElicitationCapability,
    ProtocolVersion, RequestId,
};
use rmcp::service::{InboundStreamOrigin, RequestContext};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use write::McpFormWrite;

// All rounds share the original deadline and one tools/call.
const MAX_QUESTIONS: usize = 4;
const ANSWER_WINDOW: Duration = Duration::from_secs(85);

#[derive(Clone, Serialize, JsonSchema)]
struct McpForm {
    id: String,
    round: usize,
    server_id: String,
    server: String,
    destination: String,
    tool: String,
    run_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    write: Option<McpFormWrite>,
    message: String,
    fields: Vec<fields::McpFormField>,
    expires_at: Ms,
}
#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct McpAnswerForm {
    id: String,
    // Older clients identify the request by its single-use form ID alone.
    server_id: Option<String>,
    accept: bool,
    #[serde(default)]
    cancel: bool,
    reviewed_write: Option<Effect>,
    values: Option<Value>,
}

#[derive(Clone)]
struct Call {
    workspace: String,
    server_id: String,
    epoch: i64,
    title: String,
    destination: String,
    tool: String,
    name: String,
    effect: Effect,
    access: String,
    handoff: dispatch::Handoff,
    http: bool,
    write: Option<McpFormWrite>,
    clock: progress::Clock,
    deadline: tokio::time::Instant,
    expires_at: Ms,
    stop: CancellationToken,
}
struct Waiting {
    form: McpForm,
    answer: oneshot::Sender<ElicitResult>,
    cancelled: CancellationToken,
}
#[derive(Default)]
struct Active {
    count: usize,
    used: bool,
    last_used: Option<tokio::time::Instant>,
    call: Option<Call>,
    waiting: Option<Waiting>,
    questions: Vec<RequestId>,
}
/// Each transport owns a separate instance, including after reconnect.
/// The protocol allows a question without a parent ID over stdio. If more
/// than one request overlaps, neither can accept an answer until both end.
pub(super) struct Session {
    active: Mutex<Active>,
    pub(super) progress: progress::Calls,
    legacy_sse: bool,
    pub(super) watch: catalog::Watch,
    pub(super) program: Option<String>,
}
pub(super) struct Lease<'a>(&'a Session);

impl Active {
    fn clear(&mut self) {
        if let Some(c) = self.call.take() {
            c.stop.cancel();
        }
        self.waiting = None;
        self.questions.clear();
    }
    fn pending(&self, ws: &str, host: bool) -> Option<(&Call, &Waiting)> {
        let c = self.call.as_ref()?;
        let w = self.waiting.as_ref()?;
        (c.workspace == ws
            && (host || c.write.is_none())
            && !c.stop.is_cancelled()
            && !w.cancelled.is_cancelled()
            && !w.answer.is_closed()
            && tokio::time::Instant::now() < c.deadline)
            .then_some((c, w))
    }
}
impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let mut active = self.0.state();
        active.clear();
        active.count -= 1;
        active.last_used = Some(tokio::time::Instant::now());
    }
}
impl Session {
    pub(super) fn new(ctx: &Ctx, s: &McpServer) -> Self {
        Self {
            active: Mutex::new(Active { last_used: Some(tokio::time::Instant::now()), ..Default::default() }),
            progress: progress::Calls::default(),
            legacy_sse: matches!(s.transport, Transport::Http { legacy_sse: true, .. }),
            watch: catalog::Watch::new(ctx, s),
            program: None,
        }
    }
    fn state(&self) -> std::sync::MutexGuard<'_, Active> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn idle_for(&self) -> Duration {
        let active = self.state();
        if active.count == 0 {
            return active.last_used.map(|at| at.elapsed()).unwrap_or_default();
        }
        Duration::ZERO
    }
    pub(super) fn used(&self) -> bool {
        self.state().used
    }
    pub(super) fn close_question(&self) {
        self.state().clear();
    }
    pub(super) fn other(&self) -> Lease<'_> {
        self.start(None)
    }
    fn start(&self, call: Option<Call>) -> Lease<'_> {
        let mut active = self.state();
        active.clear();
        active.count += 1;
        if active.count == 1 {
            active.call = call;
        }
        Lease(self)
    }
    pub(super) fn tool_call(
        &self,
        c: &Ctx,
        s: &McpServer,
        t: &McpTool,
        request: &rmcp::model::CallToolRequest,
        clock: progress::Clock,
    ) -> Lease<'_> {
        self.state().used = true;
        let Some(access) = t.access_id.clone() else {
            return self.other();
        };
        if !t.classified || !matches!(c.actor, Actor::Owner | Actor::Agent { .. } | Actor::Workflow { .. }) {
            return self.other();
        }
        let Some(handoff) = request.extensions.get::<dispatch::Handoff>() else {
            return self.other();
        };
        let write = if t.effect > Effect::Fetch {
            let Some(review) = write::review(c, s, t, request) else {
                return self.other();
            };
            Some(review)
        } else {
            None
        };
        let destination = match &s.transport {
            Transport::Stdio { command, .. } => command.clone(),
            Transport::Http { url, headers, legacy_sse: false }
                if s.signed_in || headers.keys().any(|k| k.eq_ignore_ascii_case("authorization")) =>
            {
                url.clone()
            }
            _ => return self.other(),
        };
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        self.start(Some(Call {
            workspace: s.workspace_id.clone(),
            server_id: s.id.clone(),
            epoch: s.event_epoch,
            title: s.title.clone(),
            destination,
            tool: t.tool.clone(),
            name: t.name.clone(),
            access,
            effect: t.effect,
            handoff: handoff.clone(),
            http: matches!(s.transport, Transport::Http { .. }),
            write,
            stop: c.cancel.child_token(),
            clock,
            deadline: tokio::time::Instant::now() + ANSWER_WINDOW,
            expires_at: (now + ANSWER_WINDOW).as_millis() as Ms,
        }))
    }
}

impl rmcp::ClientHandler for Session {
    async fn on_progress(
        &self,
        params: rmcp::model::ProgressNotificationParam,
        _: rmcp::service::NotificationContext<RoleClient>,
    ) {
        self.progress.report(&params.progress_token);
    }

    async fn on_tool_list_changed(&self, _: rmcp::service::NotificationContext<RoleClient>) {
        self.state().clear();
        self.watch.invalidate();
    }
    fn get_info(&self) -> rmcp::model::ClientConfig {
        if self.legacy_sse {
            return rmcp::model::ClientConfig::default()
                .with_protocol_version(rmcp::model::ProtocolVersion::V_2024_11_05);
        }
        let mut config = handshake();
        config.capabilities.elicitation =
            Some(ElicitationCapability::new().with_form(FormElicitationCapability::new()));
        config
    }
    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        context: RequestContext<RoleClient>,
    ) -> std::result::Result<ElicitResult, rmcp::ErrorData> {
        let decline = || Ok(ElicitResult::new(ElicitationAction::Decline));
        let ElicitRequestParams::FormElicitationParams { message, requested_schema, .. } = request else {
            return decline();
        };
        // Only data fields can be reviewed. Do not turn an answer into
        // consent to additional actions or redirects carried in extensions.
        if self.legacy_sse
            || context.ct.is_cancelled()
            || context.meta.iter().any(|(key, value)| match key.as_str() {
                "progressToken" => !value.is_string() && !value.is_i64(),
                "traceparent" | "tracestate" | "baggage" => !value.is_string(),
                _ => true,
            })
        {
            return decline();
        }
        let Some(peer) = context.peer.peer_info() else {
            return decline();
        };
        let Some(fields) = fields::parse(&message, &requested_schema, &peer.protocol_version) else {
            return decline();
        };
        let Some(call) = self.state().call.clone() else { return decline() };
        let Some((original, id)) = call.handoff.dispatched() else { return decline() };
        // Only stdio lacks a stream identifier. An HTTP question must be
        // on this tools/call's response stream, even on a reused client.
        match context.extensions.get::<InboundStreamOrigin>() {
            Some(InboundStreamOrigin::OutboundRequest(parent)) if call.http && parent == &id => {}
            None if !call.http => {}
            _ => return decline(),
        }
        let (_pause, round) = {
            let mut active = self.state();
            if active.questions.len() >= MAX_QUESTIONS
                || active.questions.contains(&context.id)
                || call.stop.is_cancelled()
                || tokio::time::Instant::now() >= call.deadline
            {
                return decline();
            }
            // Keep this exclusive pause through review and hand-off, even
            // after take() has removed the pending form from the list.
            let Some(pause) = call.clock.pause() else { return decline() };
            active.questions.push(context.id.clone());
            (pause, active.questions.len())
        };
        // A decline, cancellation, lost answer or dropped handler ends all
        // questions for this call. Only an accepted answer opens another round.
        let stop_questions = call.stop.drop_guard_ref();
        if round > 1 && original.before_acting().is_err() {
            return decline();
        }
        let (tx, rx) = oneshot::channel();
        {
            let mut active = self.state();
            if tokio::time::Instant::now() >= call.deadline
                || call.stop.is_cancelled()
                || context.ct.is_cancelled()
            {
                return decline();
            }
            let form = McpForm {
                id: new_id("form"),
                round,
                server_id: call.server_id,
                server: call.title,
                destination: call.destination,
                tool: call.name,
                run_id: original.actor.run_id().map(str::to_owned),
                write: call.write,
                message,
                fields,
                expires_at: call.expires_at,
            };
            active.waiting = Some(Waiting { form, answer: tx, cancelled: context.ct.clone() });
        }
        let cancel = || ElicitResult::new(ElicitationAction::Cancel);
        let result = tokio::select! { biased;
            _=call.stop.cancelled()=>cancel(),
            _=context.ct.cancelled()=>cancel(),
            _=tokio::time::sleep_until(call.deadline)=>cancel(),
            answer=rx=>answer.unwrap_or_else(|_|cancel())
        };
        if matches!(result.action, ElicitationAction::Accept) {
            stop_questions.disarm();
        }
        Ok(result)
    }
}

fn owner(ctx: &Ctx) -> Result<&str> {
    if !matches!(ctx.actor, Actor::Owner) {
        return Err(Error::new(Code::Denied, "Only the owner can review tool questions."));
    }
    ctx.workspace()
}
fn gone() -> Error {
    Error::conflict("This tool question has closed. No answer was sent.")
}

fn hand_off(c: &Ctx, call: &Call, live: &Running, w: Waiting, result: ElicitResult) -> Result<()> {
    let (original, _) = call.handoff.dispatched().ok_or_else(gone)?;
    let autonomy = original.autonomy()?;
    // Reuse the original dispatch guards, including tool scope, installation,
    // explicit approvals and later denials. This never issues another tools/call.
    original.write(|tx| {
        original.hold_to_yes(tx)?;
        let s = get(tx, &call.workspace, &call.server_id)?;
        if s.event_epoch != call.epoch
            || !open(live, c.k.now())
            || live.revisions != sessions::revisions(c, &s)?
            || !s.available()
            || !s.tools.iter().any(|t| {
                t.tool == call.tool
                    && t.classified
                    && t.effect == call.effect
                    && t.access_id.as_deref() == Some(&call.access)
            })
            || chausar_kernel::hold::is_held(tx, &call.workspace)?
        {
            return Err(gone());
        }
        let facts = Facts {
            object_id: Some(call.access.clone()),
            effect: Some(call.effect),
            ..super::facts(&call.tool, &Value::Null)
        };
        let zone: String =
            tx.query_row("SELECT timezone FROM workspaces WHERE id=?", [&call.workspace], |r| r.get(0))?;
        let authors = original.hands(tx)?;
        let q = policy::Question {
            workspace_id: &call.workspace,
            agent_id: original.actor.agent_id(),
            workflow_id: original.actor.workflow_id(),
            authors: &authors,
            tool: &call.tool,
            usual: call.effect,
            effect: call.effect,
            facts: &facts,
            autonomy,
            timezone: &zone,
        };
        let rule = policy::recheck(tx, tx.now, &q)?.rule;
        if rule == policy::Rule::Deny
            || (rule == policy::Rule::Ask && call.write.is_none())
            || c.cancel.is_cancelled()
            || call.stop.is_cancelled()
            || w.cancelled.is_cancelled()
            || tokio::time::Instant::now() >= call.deadline
        {
            return Err(gone());
        }
        // Do not let a change of permission interleave between this check
        // and handing the answer to this request's single-use channel.
        w.answer.send(result).map_err(|_| gone())
    })
}

fn open(live: &Running, now: Ms) -> bool {
    !live.client.is_closed() && !live.client.is_transport_closed() && live.expires.is_none_or(|t| t > now)
}

async fn take(c: &Ctx, input: McpAnswerForm) -> Result<(Arc<Client>, Call, Waiting, ElicitResult)> {
    let ws = owner(c)?;
    let h = hub(c)?;
    let clients = h.mcp.running.lock().await;
    for live in clients.values().filter(|r| open(r, c.k.now())) {
        let mut state = live.client.service().state();
        let Some((call, waiting)) =
            state.pending(ws, c.is_host_owner()).filter(|(_, w)| w.form.id == input.id)
        else {
            continue;
        };
        if input.server_id.as_ref().is_some_and(|id| id != &call.server_id) || (input.cancel && input.accept)
        {
            return Err(gone());
        }
        let result = if input.accept {
            // Older clients that cannot show the action must not answer it.
            if input.reviewed_write != call.write.as_ref().map(|review| review.effect) {
                return Err(gone());
            }
            let Some(values) = input.values.filter(|v| fields::valid(&waiting.form.fields, v)) else {
                return Err(Error::invalid(
                    "Check the required fields and limits. Leave out any private details.",
                ));
            };
            ElicitResult::new(ElicitationAction::Accept).with_content(values)
        } else if input.cancel {
            ElicitResult::new(ElicitationAction::Cancel)
        } else {
            ElicitResult::new(ElicitationAction::Decline)
        };
        return Ok((live.client.clone(), call.clone(), state.waiting.take().ok_or_else(gone)?, result));
    }
    Err(gone())
}

async fn answer(c: Ctx, input: McpAnswerForm) -> Result<Done> {
    let accept = input.accept;
    let (client, call, waiting, result) = take(&c, input).await?;
    if !accept {
        // Declines only close a request and do not disclose any form contents.
        waiting.answer.send(result).map_err(|_| gone())?;
        return Ok(DONE);
    }
    if call.write.is_some() {
        write::check_program(&c, &call, &client).await?;
    }
    // This receipt confirms local hand-off, never success of the tool.
    // Its single-use key cannot replay the question, even with a new session.
    let key = format!("mcp.form:{}", waiting.form.id);
    let summary = format!("Hand answer to {} on {}", call.name, call.title);
    let meta = json!({"server_id":call.server_id,"tool":call.tool,"run_id":waiting.form.run_id});
    let ctx = &c;
    c.external("mcp.answer_form", &key, &summary, meta, || async move {
        let Ok(h) = hub(ctx) else {
            return Dispatch::Rejected(gone());
        };
        let clients = h.mcp.running.lock().await;
        let Some(live) =
            clients.values().find(|live| Arc::ptr_eq(&live.client, &client) && open(live, ctx.k.now()))
        else {
            return Dispatch::Rejected(gone());
        };
        match hand_off(ctx, &call, live, waiting, result) {
            Ok(()) => Dispatch::Confirmed(json!({"handed_off":true})),
            Err(e) => Dispatch::Rejected(e),
        }
    })
    .await?;
    Ok(DONE)
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("mcp.forms", "Review pending tool questions").ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = owner(&c)?;
            let h = hub(&c)?;
            let clients = h.mcp.running.lock().await;
            Ok::<Vec<McpForm>, Error>(
                clients
                    .values()
                    .filter(|r| open(r, c.k.now()))
                    .filter_map(|r| {
                        r.client.service().state().pending(ws, c.is_host_owner()).map(|(_, w)| w.form.clone())
                    })
                    .collect(),
            )
        },
    );
    s.ops.add(Op::new(Effect::Send, "mcp.answer_form", "Answer a tool question").ui_only(), answer);
}
