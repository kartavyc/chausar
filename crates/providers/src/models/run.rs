//! The loop that turns a plain model API into an agent: ask, run the tools it wants, tell it the
//! results, and again, until it answers.

use super::http::{self, Events, Gap, Trouble};
use super::wire::*;
use super::{Api, now, openrouter};
use crate::attach::{Part, read};
use crate::manage::prompt_cache::CacheMode;
use crate::runtime::*;
use crate::{fault, schema};
use chausar_kernel::Result;
use futures::StreamExt;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Duration;
use tokio::sync::mpsc;

/// Enough for long work, low enough to end a model that goes round in circles.
const MAX_ROUNDS: usize = 100;
const RETRIES: u32 = 3;
const AT_ONCE: usize = 8;
/// Longest tool result passed on, in characters. The rest stays available through the tool itself.
const RESULT_LIMIT: usize = 100_000;
/// Above this share of the window the conversation is condensed before going on.
const FULL: f64 = 0.85;

const WRAP_UP: &str = "You have reached the limit of tool calls for this turn. Do not call any more tools. \
Answer now with what you have, and say plainly what is unfinished.";
const NOTES: &str = "This conversation is close to the model's limit and will be shortened now. Write notes to \
yourself so you can carry on without it: the request and its constraints, what has been done and found (exact \
names, ids, numbers and file paths), and what is left to do. Do not call tools. Write only the notes.";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Normal,
    NoRetry,
    /// The owner approved only one request, even if the response asks us to send it again.
    OneRequest,
}

// Keep audio out of replay history, tool continuations, summaries and retries. Only
// the first HTTP request may use the recording, even when the gateway rejects a field.
struct VoiceInput {
    index: usize,
    clip: crate::VoiceAttachment,
}

fn request_body(wire: &dyn Wire, ask: &Ask, voice: &mut Option<VoiceInput>) -> Value {
    if let Some(VoiceInput { index, clip }) = voice.take()
        && ask.info.as_ref().is_some_and(|m| m.id == ask.model && m.capabilities.audio)
        && let Some(audio) = wire.voice(&clip.data)
    {
        let mut first = ask.clone();
        let content = &mut first.talk[index]["content"];
        if let Some(text) = content.as_str() {
            *content = json!([{"type":"text","text":text}]);
        }
        if let Some(parts) = content.as_array_mut() {
            parts.push(audio);
            return wire.body(&first);
        }
    }
    wire.body(ask)
}

fn add_user(
    wire: &dyn Wire,
    talk: &mut Vec<Value>,
    parts: &[Part],
    selected: &str,
    voice: Option<crate::VoiceAttachment>,
) -> Option<VoiceInput> {
    let index = talk.len();
    talk.push(wire.user(parts));
    let clip = voice.filter(|v| v.model == selected)?;
    parts
        .iter()
        .any(|p| matches!(p, Part::Text(text) if !text.trim().is_empty()))
        .then_some(VoiceInput { index, clip })
}

pub(super) async fn turn(
    api: &Api,
    mut req: TurnRequest,
    events: mpsc::Sender<TurnEvent>,
    mode: Mode,
    voice: Option<crate::VoiceAttachment>,
    receipts: &mut Steering,
) -> Result<Ended> {
    let go_session = api
        .go
        .as_ref()
        .map(|access| access.session(api.workspace.as_deref(), req.tools.as_ref(), &mut req.prompt_guard))
        .transpose()?;
    let cache = api.prompt_cache()?;
    let wire = api.wire();
    let selected = match &req.model {
        Some(m) => m.clone(),
        None => api.default_model().await?,
    };
    if api.manual.as_ref().is_some_and(|chosen| chosen != &selected) {
        return Err(crate::fault::no_model(api.id(), api.name(), Some(&selected)));
    }
    let (model, service_tier) = match (api.kind, openrouter::selection(&selected)) {
        (super::Kind::OpenRouter, Some((model, Some(tier)))) if api.openrouter_offers(model, tier).await => {
            (model, Some(tier))
        }
        (super::Kind::OpenRouter, Some(_)) => return Err(openrouter::tier_unavailable()),
        _ => (selected.as_str(), None),
    };
    let info = api.info(model).await;
    if service_tier.is_some() && info.is_none() {
        return Err(openrouter::tier_unavailable());
    }
    let (tools, real) = offer(req.tools.tools().await?);
    let mut format = req.output_schema.as_ref().and_then(schema::strict);
    if info.as_ref().is_some_and(|i| !i.capabilities.structured) {
        format = None;
    }
    let mut talk: Vec<Value> = vec![];
    if req.history.first().is_some_and(|p| p.from_agent) {
        talk.push(wire.past(false, "Continue our conversation."));
    }
    talk.extend(req.history.iter().map(|p| wire.past(p.from_agent, &p.text)));
    let voice = add_user(wire, &mut talk, &read(&req.input).await?, &selected, voice);
    if format.is_none()
        && let Some(s) = &req.output_schema
    {
        talk.push(wire.user(&[Part::Text(schema::instruct(s))]));
    }
    let start = talk.clone();
    // A summary can omit a correction. Retain the original user messages in
    // order, across any number of tool rounds and summary replacements.
    let mut corrections = Vec::new();
    let _ = events.send(TurnEvent::Started { session: None, model: Some(model.to_owned()) }).await;

    let mut ask = Ask {
        model: model.to_owned(),
        system: std::mem::take(&mut req.system),
        talk,
        tools,
        may_call: true,
        effort: req.effort,
        service_tier,
        format,
        without: if api.verify_model && api.kind == super::Kind::Compatible {
            // A one-shot setup check only needs the basic Chat Completions fields.
            vec![Extra::Effort, Extra::UsageInStream]
        } else {
            vec![]
        },
        official: api.official(),
        cache,
        review_output_limit: None,
        info,
    };
    let mut t = Turn {
        go_session,
        api,
        wire,
        events,
        usage: Usage::default(),
        costed: true,
        asked: 0,
        model: None,
        mode,
        voice,
        prompt_guard: req.prompt_guard.take(),
    };
    t.usage.context_window = ask.info.as_ref().and_then(|i| i.context_window);
    let cancel = req.cancel.clone();
    let mut corrected = false;
    // Reading a correction locally is not enough. The next successful model reply
    // confirms that request, including all the corrections added between rounds.
    let mut pending = Vec::new();
    let mut round = 0;
    loop {
        round += 1;
        if round == MAX_ROUNDS {
            ask.may_call = false;
            ask.talk.push(t.wire.user(&[Part::Text(WRAP_UP.into())]));
        }
        // A corrected request may already have reached the server when its
        // stream breaks. Do not resubmit it or show an answer ahead of its
        // acknowledgement. The complete text is published by say() below.
        let settling = !pending.is_empty() && receipts.has_observer();
        if settling {
            t.mode = Mode::OneRequest;
        }
        let reply = tokio::select! {
            r = t.ask(&mut ask, req.output_schema.as_ref(), !settling) => r?,
            _ = cancel.cancelled() => return Err(fault::stopped()),
        };
        t.mode = mode;
        if mode == Mode::OneRequest && (reply.stop == Stop::Paused || !reply.calls.is_empty()) {
            return Err(fault::protocol(api.id(), api.name(), "A one-shot answer requested another turn."));
        }
        if api.verify_model
            && api.kind == super::Kind::Compatible
            && reply.calls.is_empty()
            && matches!(reply.stop, Stop::Done | Stop::Cut)
            && reply.texts.iter().all(|(_, text)| text.trim().is_empty())
        {
            return Err(fault::empty_answer());
        }
        // An ordinary answer can infer the name from the request. A selection
        // check needs the server itself to report the exact model that answered.
        if api.verify_model
            && (reply.model.as_deref() != Some(ask.model.as_str())
                || reply.inconsistent_model
                || !reply.calls.is_empty()
                || reply.stop != Stop::Done)
        {
            return Err(chausar_kernel::Error::conflict(
                "The server did not confirm the model you selected. Choose again.",
            ));
        }
        for ticket in pending.drain(..) {
            receipts.confirm(ticket);
        }
        // The native reply is sent back on the next round. Keep refused
        // saved sign-in arguments out of that prompt as well as the tool log.
        for call in &reply.calls {
            let input = call.args.as_ref().unwrap_or(&Value::Null);
            let name = real.get(&call.name).map_or(call.name.as_str(), |(name, _)| name.as_str());
            chausar_kernel::saved_signins::check_indirect(name, input)?;
        }
        ask.talk.extend(reply.native);
        let last_text = reply.texts.last().map(|x| x.1.clone()).unwrap_or_default();

        if round >= MAX_ROUNDS && (reply.stop == Stop::Paused || !reply.calls.is_empty()) {
            return Err(fault::protocol(api.id(), api.name(), "The model ignored the final answer request."));
        }
        if reply.stop == Stop::Paused {
            req.tools.check_usage(&t.usage)?;
            t.say(&reply.texts, false).await;
            continue;
        }
        if !reply.calls.is_empty() {
            t.say(&reply.texts, false).await;
            req.tools.check_usage(&t.usage)?;
            let done = if reply.stop == Stop::Cut {
                // The last call may be half there and still look complete.
                let why = "Not run: your message was cut off at the output limit. Use smaller inputs.";
                for _ in &reply.calls {
                    req.tools.refused_call()?;
                }
                reply.calls.iter().map(|c| refused(c, why)).collect()
            } else {
                tokio::select! {
                    d = t.run(&reply.calls, &real, &req) => d?,
                    _ = cancel.cancelled() => return Err(fault::stopped()),
                }
            };
            ask.talk.extend(t.wire.results(&done));
            req.tools.check_usage(&t.usage)?;
            if t.is_full() {
                tokio::select! {
                    r = t.condense(&mut ask, &start) => r?,
                    _ = cancel.cancelled() => return Err(fault::stopped()),
                }
                req.tools.check_usage(&t.usage)?;
                ask.talk.extend_from_slice(&corrections);
            }
            // A correction arriving during summarization belongs to the next
            // substantive request. The summary cannot acknowledge it.
            while let Ok(more) = req.steer.try_recv() {
                pending.push(receipts.received());
                let message = t.wire.user(&read(&more).await?);
                corrections.push(message.clone());
                ask.talk.push(message);
            }
            continue;
        }

        // An answer, unless more input arrived while it was being written.
        let late = leftover_or_more(
            &mut req.steer,
            mode != Mode::OneRequest && round < MAX_ROUNDS,
            receipts,
            &mut pending,
        );
        if !late.is_empty() {
            t.say(&reply.texts, false).await;
            req.tools.check_usage(&t.usage)?;
            let message = t.wire.user(&read(&late).await?);
            corrections.push(message.clone());
            ask.talk.push(message);
            continue;
        }
        let data = req.output_schema.as_ref().map(|s| schema::answer(&last_text, s));
        if let Some(Err(why)) = &data
            && mode != Mode::OneRequest
            && !corrected
            && round < MAX_ROUNDS
        {
            req.tools.check_usage(&t.usage)?;
            corrected = true;
            t.say(&reply.texts, false).await;
            let s = req.output_schema.as_ref().unwrap_or(&Value::Null);
            let fix = format!("That does not fit: {why}. {}", schema::instruct(s));
            ask.talk.push(t.wire.user(&[Part::Text(fix)]));
            continue;
        }
        t.say(&reply.texts, true).await;
        if reply.stop == Stop::Cut {
            let text = "The answer stops early because it reached the model's output limit.".into();
            let _ = t.events.send(TurnEvent::Notice { text }).await;
        }
        return Ok(Ended {
            session: None,
            model: t.model.or(Some(ask.model)),
            text: last_text,
            data: data.and_then(|d| {
                d.inspect_err(|e| tracing::warn!(error = api.peer(None).detail(e), "answer does not match"))
                    .ok()
            }),
            usage: t.usage,
            leftover: leftover(&mut req.steer),
        });
    }
}

pub(super) const REVIEW_OUTPUT: u32 = 2048;
const REVIEW_FRAMING: u64 = 4096;

pub(super) fn review_input_limit(bytes: usize) -> u64 {
    // Two plain text messages and their role markers. OpenAI's byte-based
    // tokenizer cannot produce more content tokens than content bytes.
    bytes as u64 + REVIEW_FRAMING
}

pub(super) async fn review(api: &Api, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
    let denied = || {
        chausar_kernel::Error::new(
            chausar_kernel::Code::BudgetExceeded,
            "This AI cannot enforce a background review spending limit.",
        )
    };
    let [Input::Text { text }] = req.input.as_slice() else { return Err(denied()) };
    let model = req.model.ok_or_else(denied)?;
    if api.review_cost_bound(&model, req.system.len().saturating_add(text.len()), now()).is_none()
        || api.manual.as_ref().is_some_and(|selected| selected != &model)
    {
        return Err(denied());
    }
    let wire = api.wire();
    let strict = req.output_schema.is_some();
    let ask = Ask {
        model,
        system: req.system,
        talk: vec![wire.user(&[Part::Text(text.clone())])],
        tools: vec![],
        may_call: false,
        effort: req.effort,
        service_tier: None,
        info: None,
        format: req.output_schema,
        without: vec![Extra::Summary],
        official: true,
        cache: CacheMode::Default,
        review_output_limit: Some(REVIEW_OUTPUT),
    };
    let mut turn = Turn {
        go_session: None,
        api,
        wire,
        events,
        usage: Usage::default(),
        costed: true,
        asked: 1,
        model: None,
        mode: Mode::OneRequest,
        voice: None,
        prompt_guard: req.prompt_guard,
    };
    let input_limit = review_input_limit(ask.system.len().saturating_add(text.len()));
    let mut quiet = true;
    let reply = tokio::select! {
        result = turn.once(&ask, &mut quiet) => result.map_err(|trouble| trouble.error)?,
        _ = req.cancel.cancelled() => return Err(fault::stopped()),
    };
    if reply.stop != Stop::Done
        || !reply.calls.is_empty()
        || strict && reply.texts.len() != 1
        || reply.inconsistent_model
        || reply.other_tier
        || !reply.model.as_deref().is_some_and(|m| api.review_model_matches(&ask.model, m))
        || !(1..=input_limit).contains(&reply.tokens.input())
        || reply.tokens.output > u64::from(REVIEW_OUTPUT)
    {
        let mut err = fault::lost(api.id(), api.name());
        if strict && let Some(data) = err.data.as_mut() {
            data["invalid_review"] = true.into();
        }
        return Err(err);
    }
    turn.count(&ask, &reply).await;
    Ok(Ended {
        session: None,
        model: turn.model,
        text: reply.texts.last().map(|(_, text)| text.clone()).unwrap_or_default(),
        data: None,
        usage: turn.usage,
        leftover: vec![],
    })
}

/// Steering that is already here. Closes the channel when there is none, so nothing can slip in
/// between this look and the end of the turn.
fn leftover_or_more(
    steer: &mut mpsc::Receiver<Vec<Input>>,
    open: bool,
    receipts: &mut Steering,
    pending: &mut Vec<usize>,
) -> Vec<Input> {
    if !open {
        return vec![];
    }
    if let Ok(more) = steer.try_recv() {
        pending.push(receipts.received());
        return more;
    }
    // A sender may have got through just before close. Keep a ticket for each batch
    // even though their content joins a single user message.
    steer.close();
    let mut late = Vec::new();
    while let Ok(more) = steer.try_recv() {
        pending.push(receipts.received());
        late.extend(more);
    }
    late
}

struct Turn<'a> {
    go_session: Option<String>,
    api: &'a Api,
    wire: &'a dyn Wire,
    events: mpsc::Sender<TurnEvent>,
    usage: Usage,
    /// Whether every request so far had a known cost.
    costed: bool,
    /// Requests that produced a reply, to number the messages.
    asked: usize,
    model: Option<String>,
    mode: Mode,
    voice: Option<VoiceInput>,
    prompt_guard: Option<PromptGuard>,
}

impl Turn<'_> {
    /// One reply, trying again when the failure is the passing kind.
    async fn ask(&mut self, ask: &mut Ask, shape: Option<&Value>, show: bool) -> Result<Reply> {
        self.asked += 1;
        let (mut tries, mut shown) = (0, !show);
        loop {
            let trouble = match self.once(ask, &mut shown).await {
                Ok(r) => {
                    self.count(ask, &r).await;
                    return match r.stop {
                        Stop::Refused => Err(fault::refused(self.api.id(), self.api.name())),
                        Stop::ContextFull => Err(fault::too_long(self.api.id())),
                        _ => Ok(r),
                    };
                }
                Err(t) => t,
            };
            if self.mode == Mode::OneRequest || self.api.verify_model {
                return Err(trouble.error);
            }
            if let Some(said) = &trouble.said
                && let Some(field) = adapt(ask, said)
            {
                tracing::info!(
                    ?field,
                    provider = self.api.id(),
                    "leaving out a field this server does not take"
                );
                if field == Extra::Format
                    && let Some(s) = shape
                {
                    ask.talk.push(self.wire.user(&[Part::Text(schema::instruct(s))]));
                }
                continue;
            }
            let Some(wait) = trouble.again.filter(|_| self.mode == Mode::Normal && tries < RETRIES) else {
                return Err(trouble.error);
            };
            let pause = wait.max(Duration::from_millis((400 << tries) + now().unsigned_abs() % 250));
            tries += 1;
            tracing::info!(provider = self.api.id(), code = ?trouble.error.code, ?pause, tries, "trying again");
            tokio::time::sleep(pause).await;
        }
    }

    /// `shown` becomes true once any text went out. After that a new attempt stays quiet and its
    /// complete message replaces what was streamed, so nobody sees the same words twice.
    async fn once(&mut self, ask: &Ask, shown: &mut bool) -> Result<Reply, Trouble> {
        let quiet = *shown;
        let mut peer = self.api.peer(Some(&ask.model));
        // A provider can echo a rejected input in an HTTP error or a stream error.
        peer.private |= self.voice.is_some();
        let request = if self.mode == Mode::OneRequest
            || self.api.verify_model
            || self.prompt_guard.is_some()
            || self.voice.is_some()
        {
            let url = format!("{}{}", self.api.base, self.wire.path());
            self.api.request(http::one_request_client(self.api.direct()).post(url))?
        } else {
            self.api.post(self.wire.path())?
        };
        let request = match &self.go_session {
            Some(id) => request.header("x-opencode-session", id),
            None => request,
        };
        let idle = self.api.idle();
        let body = request_body(self.wire, ask, &mut self.voice);
        let sent = http::send(request, &body, self.prompt_guard.as_ref(), idle, peer).await?;
        drop(body);
        let at = now();
        self.api.observe_quota(&ask.model, sent.headers(), at);
        let response = http::check(sent, peer, at).await?;
        let mut stream = Events::new(response, idle);
        let mut reader = self.wire.reader();
        let mut has_text = false;
        loop {
            let data = match stream.next().await {
                Ok(Some(d)) => d,
                Ok(None) => break,
                Err(Gap::Broken(why)) => {
                    return Err(Trouble::passing(fault::lost(peer.id, peer.name).detail(peer.detail(&why))));
                }
            };
            let pieces = reader.on(&data).map_err(|c| http::sort(None, &c, None, peer, now()))?;
            for piece in pieces {
                if let Piece::Text { text, .. } = &piece {
                    has_text |= !text.trim().is_empty();
                }
                // Go can echo a credential across chunks. Release only the assembled, checked reply.
                if quiet || self.go_session.is_some() {
                    continue;
                }
                let e = match piece {
                    Piece::Text { part, text } => {
                        *shown = true;
                        TurnEvent::TextDelta { item: self.item(part), text }
                    }
                    Piece::Thinking { text } => {
                        TurnEvent::Thinking { item: format!("t{}", self.asked), text }
                    }
                };
                let _ = self.events.send(e).await;
            }
        }
        let cut = || {
            if peer.private && self.mode == Mode::NoRetry && !has_text {
                return Trouble::last(fault::empty_answer());
            }
            Trouble::passing(fault::lost(peer.id, peer.name).detail("the stream ended early"))
        };
        let reply = reader.finish().ok_or_else(cut)?;
        if self.go_session.is_some() {
            if let Some(check) = &self.prompt_guard {
                check().map_err(Trouble::last)?;
            }
            let key =
                (self.api.key)().map_err(Trouble::last)?.ok_or_else(|| Trouble::last(self.api.no_key()))?;
            // Chat Completions native history contains the joined text, reasoning and tool calls.
            if reply.native.iter().any(|v| fault::contains_key(&v.to_string(), key.expose())) {
                return Err(Trouble::last(fault::empty_answer()));
            }
        }
        Ok(reply)
    }
    fn item(&self, part: usize) -> String {
        format!("m{}.{part}", self.asked)
    }

    async fn say(&self, texts: &[(usize, String)], last: bool) {
        let n = texts.len();
        for (i, (part, text)) in texts.iter().enumerate().filter(|(_, t)| !t.1.trim().is_empty()) {
            let last = last && i + 1 == n;
            let _ =
                self.events.send(TurnEvent::Text { item: self.item(*part), text: text.clone(), last }).await;
        }
    }

    async fn count(&mut self, ask: &Ask, r: &Reply) {
        if self.api.kind != super::Kind::Compatible && r.model.is_some() {
            // Retain the requested route for custom servers. An arbitrary returned ID may echo credentials.
            self.model.clone_from(&r.model);
        }
        let t = &r.tokens;
        self.usage.input_tokens += t.input();
        self.usage.cached_tokens += t.cached;
        self.usage.output_tokens += t.output;
        self.usage.context_tokens = Some(t.input() + t.output);
        let cost = r.charged.or_else(|| {
            let seller = self.wire.seller().filter(|_| ask.official && !r.other_tier)?;
            crate::prices::cost(
                seller,
                r.model.as_deref().unwrap_or(&ask.model),
                t,
                now(),
                ask.cache == CacheMode::OneHour,
            )
        });
        // One unknown part makes the whole unknown: a partial sum would look like the real cost.
        self.costed &= cost.is_some();
        self.usage.cost_micros =
            cost.filter(|_| self.costed).map(|c| c + self.usage.cost_micros.unwrap_or(0));
        let _ = self.events.send(TurnEvent::Usage(self.usage.clone())).await;
    }
    fn is_full(&self) -> bool {
        match (self.usage.context_tokens, self.usage.context_window) {
            (Some(now), Some(fits)) => now as f64 > fits as f64 * FULL,
            _ => false,
        }
    }

    /// Replace a conversation that is nearly too long by the request and the model's own notes.
    async fn condense(&mut self, ask: &mut Ask, start: &[Value]) -> Result<()> {
        let mut quiet = Ask { may_call: false, format: None, ..ask.clone() };
        quiet.talk.push(self.wire.user(&[Part::Text(NOTES.into())]));
        let reply = self.ask(&mut quiet, None, false).await?;
        let notes = reply.texts.into_iter().map(|t| t.1).collect::<Vec<_>>().join("\n\n");
        ask.talk = start.to_vec();
        ask.talk.push(self.wire.past(true, &notes));
        let on =
            "Those are your notes; the steps before them were removed to make room. Carry on from there.";
        ask.talk.push(self.wire.user(&[Part::Text(on.into())]));
        Ok(())
    }

    /// Run the calls of one reply side by side and return their results in the order asked.
    async fn run(&self, calls: &[Call], real: &Names, req: &TurnRequest) -> Result<Vec<Done>> {
        let mut jobs = vec![];
        for c in calls {
            jobs.push(self.one(c, real, &*req.tools));
        }
        futures::stream::iter(jobs).buffered(AT_ONCE).collect::<Vec<_>>().await.into_iter().collect()
    }
    async fn one(&self, c: &Call, real: &Names, tools: &dyn ToolHost) -> Result<Done> {
        let Some((name, title)) = real.get(&c.name) else {
            tools.refused_call()?;
            return Ok(refused(c, "There is no tool with that name."));
        };
        let Ok(input) = c.args.clone() else {
            tools.refused_call()?;
            return Ok(refused(c, "Not run: the input was not a valid JSON object."));
        };
        let _ = self
            .events
            .send(TurnEvent::ToolStarted {
                call: c.id.clone(),
                name: name.clone(),
                title: title.clone(),
                input: input.clone(),
            })
            .await;
        let (ok, output) = match tools.call(name, input).await {
            Ok(v) => (true, v),
            Err(e) => {
                let told =
                    json!({ "code": e.code, "message": e.message, "recovery": e.recovery, "data": e.data });
                (false, json!({ "error": told }))
            }
        };
        let text = match &output {
            Value::String(s) => s.clone(),
            v => v.to_string(),
        };
        let _ = self.events.send(TurnEvent::ToolEnded { call: c.id.clone(), ok, output }).await;
        Ok(Done { id: c.id.clone(), name: c.name.clone(), text: crate::mcp::cut(&text, RESULT_LIMIT), ok })
    }
}
/// From the name on the wire to the real one and its title.
type Names = HashMap<String, (String, String)>;
fn refused(c: &Call, why: &str) -> Done {
    Done {
        id: c.id.clone(),
        name: c.name.clone(),
        text: json!({ "error": { "message": why } }).to_string(),
        ok: false,
    }
}

/// Leave out one optional field the server complained about. `None` when it was about something else.
fn adapt(ask: &mut Ask, said: &str) -> Option<Extra> {
    let s = said.to_lowercase();
    let about = |words: &[&str]| words.iter().any(|w| s.contains(w));
    let effort = ask.effort.is_some() && about(&["effort", "thinking_level", "thinking level"]);
    let field = if about(&["summar", "display"]) && ask.has(Extra::Summary) {
        Extra::Summary
    } else if effort && ask.effort == Some(Effort::Max) && ask.has(Extra::TopEffort) {
        Extra::TopEffort
    } else if effort && ask.has(Extra::Effort) {
        Extra::Effort
    } else if ask.format.is_some()
        && ask.has(Extra::Format)
        && about(&["response_format", "json_schema", "schema", "output_config", "structured", "text.format"])
    {
        Extra::Format
    } else if about(&["stream_options", "include_usage"]) && ask.has(Extra::UsageInStream) {
        Extra::UsageInStream
    } else if about(&["thinking", "reasoning"]) && ask.has(Extra::Summary) {
        Extra::Summary
    } else if about(&["thinking", "reasoning"]) && ask.effort.is_some() && ask.has(Extra::Effort) {
        Extra::Effort
    } else {
        return None;
    };
    ask.without.push(field);
    Some(field)
}

/// Tools under names every provider takes, and the way back to the real name and title.
fn offer(specs: Vec<chausar_kernel::ToolSpec>) -> (Vec<Tool>, Names) {
    let mut real = Names::new();
    let mut out = vec![];
    for s in specs {
        let safe = s.name.replace('.', "__");
        let safe: String = safe
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() || "_-".contains(c) { c } else { '_' })
            .collect();
        let mut name: String = safe.chars().take(60).collect();
        let mut n = 2;
        while real.contains_key(&name) {
            name = format!("{}_{n}", safe.chars().take(56).collect::<String>());
            n += 1;
        }
        let mut schema = s.input_schema;
        if schema["type"] != "object" {
            schema = json!({ "type": "object", "properties": {} });
        } else if schema["properties"].is_null() {
            schema["properties"] = json!({}); // OpenAI insists on it
        }
        if let Some(o) = schema.as_object_mut() {
            o.remove("$schema");
            o.remove("title");
        }
        real.insert(name.clone(), (s.name, s.title));
        out.push(Tool { name, description: s.description, schema });
    }
    (out, real)
}

#[cfg(test)]
mod review_tests {
    use super::*;
    use crate::models::{Kind, responses::Responses};
    use std::sync::Arc;

    #[test]
    fn a_review_has_one_bounded_standard_tier_request() {
        let api = Api::new("test", "Fixture", Kind::OpenAi, "", Arc::new(|| Ok(None))).unwrap();
        let model = "gpt-4o-mini".to_string();
        assert_eq!(api.review_cost_bound(&model, 100, 0), Some(1859));
        assert!(api.review_cost_bound("unpriced-model", 100, 0).is_none());
        let ask = Ask {
            model,
            system: "Review the supplied text".into(),
            talk: vec![Responses.user(&[Part::Text("The workshop needs fabric.".into())])],
            tools: vec![],
            may_call: false,
            effort: None,
            service_tier: None,
            info: None,
            format: None,
            without: vec![Extra::Summary],
            official: true,
            cache: CacheMode::Default,
            review_output_limit: Some(REVIEW_OUTPUT),
        };
        let body = Responses.body(&ask);
        assert_eq!(body["max_output_tokens"], REVIEW_OUTPUT);
        assert_eq!(body["service_tier"], "default");
        assert_eq!(body["store"], false);
        assert!(body.get("tools").is_none());
    }
}

#[cfg(test)]
mod voice_tests;
