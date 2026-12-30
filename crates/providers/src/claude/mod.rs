//! Claude Code through `claude -p` with JSON lines in and out: one program per turn, its
//! conversations resumed by id.
//!
//! Protocol facts this relies on, from code.claude.com/docs on 2026-12-16
//! (`docs/verification/providers.md`):
//! - Totals in a result count the whole session, so our session id carries what came before.
//! - A message sent while Claude works is picked up between tools, or else starts another turn in
//!   the same program. Results name the messages they answered, which is how we know the end.
//! - Calls to HTTP MCP servers are cut off after a minute unless `MCP_TOOL_TIMEOUT` is raised.
//! - The sandbox is off unless asked for, and lets commands retry outside unless told not to.

mod health;
pub use health::SIGNED_OUT;
mod history;
mod start;
mod stream;
mod trouble;

use crate::private::Private;
use crate::process::{Launch, Process};
use crate::runtime::*;
use crate::{attach, fault, paths, schema};
use async_trait::async_trait;
use chausar_kernel::{Code, Error, Result, new_id};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use stream::{Compaction, Story, Totals, wire_name};
use tokio::sync::mpsc;
use trouble::explain;

pub const ID: &str = "claude";
pub const NAME: &str = "Claude Code";
/// Pictures above this go by their place on disk.
const BIGGEST_PICTURE: u64 = 4 * 1024 * 1024;

pub(crate) fn capabilities() -> Capabilities {
    Capabilities {
        tools: true,
        images: true,
        files: true,
        audio: false,
        reasoning: true,
        steer: true,
        sessions: true,
        compact: true,
        structured: true,
        executes: true,
    }
}

pub struct Claude {
    /// A fixed program, for tests and odd installs. Otherwise it is looked for.
    program: Option<Launch>,
    /// Its own settings folder, never the owner's `~/.claude`: everything there shows up in the
    /// owner's own lists, and its sign-in would be theirs.
    home: Home,
    busy: crate::sessions::Sessions,
    /// Which installed program was found too old, or not.
    age: Mutex<Option<(health::Installed, bool)>>,
    /// The file the last check found too old, so a mere look does not forget it.
    old: Mutex<Option<(health::Installed, String)>>,
    prompt_cache: Option<crate::manage::prompt_cache::HostMode>,
}
enum Home {
    /// Inside Chausar's own home.
    Kept(PathBuf),
    /// Gone with this value: tests, and anything built without a place.
    Passing(Private),
}
impl Default for Claude {
    fn default() -> Self {
        Self::new(None)
    }
}

/// Marks a conversation held in Chausar's own folder. One without it is from the owner's
/// `~/.claude`, from before Chausar had a folder of its own: never looked for, never claimed deleted.
const OURS: &str = "@chausar";
/// `{session id}@chausar#{input}.{cached}.{output}.{millionths of a dollar}`, the totals so far.
fn join(id: &str, t: &Totals) -> String {
    format!("{id}{OURS}#{}.{}.{}.{}", t.input, t.cached, t.output, t.micros)
}
fn split(session: &str) -> (&str, Totals) {
    let (id, t) = session.split_once('#').unwrap_or((session, ""));
    let id = id.strip_suffix(OURS).unwrap_or(id);
    let mut n = t.split('.').map(|x| x.parse().unwrap_or(0));
    let mut next = || n.next().unwrap_or(0);
    (id, Totals { input: next(), cached: next(), output: next(), micros: next() })
}
fn ours(session: &str) -> bool {
    session.split('#').next().is_some_and(|id| id.ends_with(OURS))
}

/// How one run of the program ended.
enum End {
    MissingSession,
    /// Claude Code's result message.
    Result(Value),
    /// It ended without one. Its last words.
    Silent(String),
}

impl Claude {
    /// With an empty folder of its own that goes when this does.
    pub fn new(program: Option<Launch>) -> Self {
        let home = match Private::new() {
            Ok(p) => Home::Passing(p),
            Err(_) => Home::Kept(std::env::temp_dir().join(new_id("claude"))),
        };
        Self {
            program,
            home,
            busy: Default::default(),
            age: Mutex::default(),
            old: Mutex::default(),
            prompt_cache: None,
        }
    }
    /// With its folder at `home`, made when first needed and closed to other users of this computer.
    pub fn at(program: Option<Launch>, home: PathBuf) -> Self {
        Self {
            program,
            home: Home::Kept(home),
            busy: Default::default(),
            age: Mutex::default(),
            old: Mutex::default(),
            prompt_cache: None,
        }
    }
    pub(crate) fn with_prompt_cache(mut self, source: Option<crate::manage::prompt_cache::HostMode>) -> Self {
        self.prompt_cache = source;
        self
    }
    fn turn_launch(&self, mut program: Launch) -> Result<Launch> {
        if let Some(get) = &self.prompt_cache {
            start::prompt_cache(&mut program, get()?);
        }
        Ok(program)
    }
    /// Its folder: `CLAUDE_CONFIG_DIR`, with its sign-in, settings and conversations.
    pub fn home(&self) -> &Path {
        match &self.home {
            Home::Kept(p) => p,
            Home::Passing(p) => p.path(),
        }
    }
    /// Where the Anthropic tools' profiles are looked for: an empty place inside ours, so the
    /// owner's `ant` sign-in in `~/.config/anthropic` is never picked up or signed out.
    fn profiles(&self) -> PathBuf {
        self.home().join("anthropic")
    }
    /// Its folders, whatever the program was given or the environment says.
    fn folders(&self) -> [(&'static str, String); 2] {
        [
            ("CLAUDE_CONFIG_DIR", self.home().to_string_lossy().into_owned()),
            ("ANTHROPIC_CONFIG_DIR", self.profiles().to_string_lossy().into_owned()),
        ]
    }
    /// The program, ready to start in its own folder.
    async fn launch(&self) -> Result<Launch> {
        if self.program.is_none() {
            paths::load().await;
        }
        let mut l = self.program()?;
        crate::private::only_ours(self.home())?;
        crate::private::only_ours(&self.profiles())?;
        l.env.retain(|(k, _)| k != "CLAUDE_CONFIG_DIR" && k != "ANTHROPIC_CONFIG_DIR");
        l.env.extend(self.folders().map(|(k, v)| (k.to_string(), v)));
        Ok(l)
    }
    async fn checked_launch(&self) -> Result<Launch> {
        let program = self.launch().await?;
        // An older one would ignore the limits it is given here without a word.
        if self.too_old(&program).await? {
            return Err(fault::no_rules(ID, NAME));
        }
        Ok(program)
    }
    fn claim(&self, id: Option<&str>) -> Result<crate::sessions::Claim> {
        self.busy.claim(id, || Error::conflict("Claude Code is already working in this conversation."))
    }
    fn program(&self) -> Result<Launch> {
        if let Some(p) = &self.program {
            return Ok(p.clone());
        }
        paths::find("claude").map(|p| Launch::new(p, &[])).ok_or_else(|| fault::not_installed(ID, NAME))
    }

    /// Run the program once, from the first message to its last result.
    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        launch: &Launch,
        first: Vec<Value>,
        req: &mut TurnRequest,
        events: &mpsc::Sender<TurnEvent>,
        story: &mut Story,
        late: &mut Vec<Input>,
        receipts: &mut Steering,
        attached: &Private,
        busy: &mut crate::sessions::Claim,
    ) -> Result<End> {
        let (p, mut news) = Process::start(launch).map_err(|e| match e.code {
            Code::Missing => fault::not_installed(ID, NAME),
            _ => e,
        })?;
        busy.until_exit(p.gone());
        // Messages nobody has answered yet.
        let mut open: Vec<(String, Vec<Input>, Option<usize>)> = vec![];
        let resume = req.session.as_deref().map(split);
        let mut completed = HashSet::<String>::new();
        let mut started = false;
        let id = uuid::Uuid::new_v4().to_string();
        let dispatch = req.prompt_dispatch_guard()?;
        p.send_dispatch_guarded(&message(&id, first), dispatch.clone(), None).await?;
        open.push((id, vec![], None));
        let (mut steering, mut stopping) = (true, None::<tokio::time::Instant>);
        loop {
            let give_up =
                stopping.unwrap_or_else(|| tokio::time::Instant::now() + Duration::from_secs(86_400));
            tokio::select! {
                v = news.recv() => {
                    let Some(v) = v else {
                        let ended = p.ended().await;
                        if req.cancel.is_cancelled() { return Err(fault::stopped()); }
                        let words = p.last_words();
                        // A missing session can be retried only before the CLI
                        // has reported any activity for the submitted work.
                        if ended && !started && open.len() == 1 && late.is_empty()
                            && let Some((id, _)) = resume
                            && words.trim() == format!("No conversation found with session ID: {id}") {
                            return Ok(End::MissingSession);
                        }
                        return Ok(End::Silent(words));
                    };
                    started = true;
                    if v["type"] == "result" && (v["origin"]["kind"] == "task-notification" || !v["parent_tool_use_id"].is_null()) {
                        continue;
                    }
                    if v["parent_tool_use_id"].is_null()
                        && let Some(expected) = story.session.as_deref().or_else(|| resume.map(|(id, _)| id))
                        && v.get("session_id").is_some_and(|id| id != expected)
                    {
                        if v["type"] == "result" || v["subtype"] == "init" {
                            p.stop_and_wait().await;
                            return Err(fault::protocol(ID, NAME, "unexpected session"));
                        }
                        continue;
                    }
                    if v["type"] != "result" {
                        let known = story.session.is_some();
                        for mut e in story.on(&v) {
                            if let TurnEvent::Started { session, .. } = &mut e {
                                if let Some(id) = &story.session {
                                    busy.include(id)?;
                                }
                                let before = req.session.as_deref().map(|s| split(s).1).unwrap_or_default();
                                *session = story.session.as_deref().map(|id| join(id, &before));
                            }
                            let _ = events.send(e).await;
                        }
                        if !known && story.session.is_some() {
                            tracing::debug!("Claude Code started");
                        }
                        if story.error.is_some() && stopping.is_none() {
                            // It would keep retrying with credentials that cannot work.
                            stopping = Some(tokio::time::Instant::now() + Duration::from_secs(5));
                            p.interrupt();
                        }
                        continue;
                    }
                    if req.cancel.is_cancelled() {
                        p.finish(Duration::from_secs(5)).await;
                        return Err(fault::stopped());
                    }
                    let Some(answered) = answered_messages(&v) else {
                        p.stop_and_wait().await;
                        return Err(fault::protocol(ID, NAME, "unmatched result"));
                    };
                    if !answered.is_empty() && answered.iter().all(|id| completed.contains(*id)) {
                        continue;
                    }
                    if answered.iter().any(|id| !completed.contains(*id) && !open.iter().any(|(sent, _, _)| sent.as_str() == *id)) {
                        p.stop_and_wait().await;
                        return Err(fault::protocol(ID, NAME, "unmatched result"));
                    }
                    story.ended(&v, resume.map(|(_, totals)| totals).unwrap_or_default());
                    let failed = v["is_error"] != false || v["subtype"] != "success" || story.error.is_some();
                    // Older programs answer in order. Newer ones name the exact messages,
                    // which may exclude an earlier one even if both have the same text.
                    let mut first = answered.is_empty();
                    open.retain(|(id, _, ticket)| {
                        let matched = std::mem::take(&mut first) || answered.contains(&id.as_str());
                        if matched {
                            completed.insert(id.clone());
                        }
                        if matched && !failed && let Some(ticket) = ticket {
                            receipts.confirm(*ticket);
                        }
                        !matched
                    });
                    if !open.is_empty() && !failed {
                        // What we sent meanwhile starts another turn by itself.
                        if let Some(e) = story.release(false) {
                            let _ = events.send(e).await;
                        }
                        continue;
                    }
                    if let Some(e) = story.release(!failed) {
                        let _ = events.send(e).await;
                    }
                    late.extend(open.into_iter().flat_map(|(_, parts, _)| parts));
                    late.extend(leftover(&mut req.steer));
                    // Let it save the conversation before anyone resumes it.
                    p.finish(Duration::from_secs(5)).await;
                    return Ok(End::Result(v));
                }
                more = req.steer.recv(), if steering && stopping.is_none() => match more {
                    Some(parts) => {
                        let ticket = receipts.received();
                        let id = uuid::Uuid::new_v4().to_string();
                        let sent = match content(&parts, attached).await {
                            Ok(c) => {
                                let frame = message(&id, c);
                                tokio::select! {
                                    biased;
                                    _ = req.cancel.cancelled() => false,
                                    r = p.send_dispatch_guarded(&frame, dispatch.clone(), None) => r.unwrap_or(false),
                                }
                            }
                            Err(e) => {
                                tracing::warn!(error = %e.message, "could not pass on an attachment");
                                false
                            }
                        };
                        if sent { open.push((id, parts, Some(ticket))) } else { late.extend(parts) }
                    }
                    None => steering = false,
                },
                _ = req.cancel.cancelled(), if stopping.is_none() => {
                    stopping = Some(tokio::time::Instant::now() + Duration::from_secs(5));
                    p.interrupt();
                }
                _ = tokio::time::sleep_until(give_up) => {
                    // The turn is over only when the program is: it may have tools of its own.
                    p.finish(Duration::ZERO).await;
                    if req.cancel.is_cancelled() {
                        return Err(fault::stopped());
                    }
                    return Ok(End::Silent(p.last_words()));
                }
            }
        }
    }
}

/// Only a result without either identifier can use the older in-order protocol.
fn answered_messages(v: &Value) -> Option<Vec<&str>> {
    let single = &v["user_message_uuid"];
    if v["user_message_uuids"].is_null() {
        return if single.is_null() { Some(vec![]) } else { Some(vec![single.as_str()?]) };
    }
    let ids = v["user_message_uuids"].as_array()?.iter().map(Value::as_str).collect::<Option<Vec<_>>>()?;
    if ids.is_empty() || (!single.is_null() && !ids.contains(&single.as_str()?)) {
        return None;
    }
    Some(ids)
}

fn message(id: &str, content: Vec<Value>) -> Value {
    json!({
        "type": "user", "uuid": id, "parent_tool_use_id": null,
        "message": { "role": "user", "content": content }
    })
}
/// Message blocks. What Claude has to open itself is copied into `attached`: it may read nothing
/// beyond its folders, and the owner's original stays as it is whatever happens to the copy.
async fn content(parts: &[Input], attached: &Private) -> Result<Vec<Value>> {
    let by_path = async |name: &str, mime: &str, path: &Path| -> Result<Value> {
        let copy = attached.copy(name, path).await?;
        let text = format!("Attached file \"{name}\" ({mime}) is at {}", copy.display());
        Ok(json!({ "type": "text", "text": text }))
    };
    let mut out = vec![];
    for p in parts {
        out.push(match p {
            Input::Text { text } => json!({ "type": "text", "text": text }),
            Input::Image { path, mime } => {
                if tokio::fs::metadata(path).await?.len() > BIGGEST_PICTURE {
                    by_path(&path.file_name().unwrap_or_default().to_string_lossy(), mime, path).await?
                } else {
                    json!({ "type": "image", "source": {
                        "type": "base64", "media_type": mime, "data": attach::encode(path).await?
                    } })
                }
            }
            Input::File { path, name, mime } => by_path(name, mime, path).await?,
        });
    }
    Ok(out)
}

#[async_trait]
impl Runtime for Claude {
    fn prompt_tool(&self, operation: &str) -> String {
        stream::wire_name(operation)
    }

    fn capabilities(&self) -> Capabilities {
        capabilities()
    }
    fn tracks_native_prompt_dispatch(&self) -> bool {
        true
    }
    /// Claude Code has no list to ask for. These names always mean its newest model of that size.
    async fn models(&self) -> Result<Vec<ModelInfo>> {
        let model = |id: &str, name: &str, what: &str, is_default| ModelInfo {
            id: id.into(),
            name: name.into(),
            description: Some(what.into()),
            context_window: None,
            max_output: None,
            efforts: vec![Effort::Low, Effort::Medium, Effort::High, Effort::Max],
            hosted: None,
            is_default,
            capabilities: capabilities(),
        };
        Ok(vec![
            model("default", "Default", "The model your account uses by default.", true),
            model("opus", "Opus", "The latest Opus, for demanding work.", false),
            model("sonnet", "Sonnet", "The latest Sonnet, for everyday work.", false),
            model("haiku", "Haiku", "The latest Haiku, fast and cheap.", false),
        ])
    }

    async fn turn(&self, req: TurnRequest, events: mpsc::Sender<TurnEvent>) -> Result<Ended> {
        self.turn_tracked(req, events, &mut None).await
    }
    async fn turn_tracked(
        &self,
        mut req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        receipts: &mut Option<Steering>,
    ) -> Result<Ended> {
        let receipts = Steering::begin(receipts);
        std::fs::create_dir_all(&req.cwd)?;
        req.cwd = req.cwd.canonicalize()?;
        crate::jail::extra_folders(&mut req, &events).await;
        let program = self.checked_launch().await?;
        req.model = req.model.take().filter(|m| m != "default");
        // A conversation from the owner's own folder is not ours to go on with: a new one is told
        // our messages instead.
        if req.session.take_if(|s| !ours(s)).is_some() {
            tracing::info!("a Claude Code conversation from before its own folder, starting anew");
        }
        let mut resume = req.session.clone();
        let mut busy = self.claim(resume.as_deref().map(|s| split(s).0))?;
        let names: Vec<_> = match &req.mcp {
            Some(_) => req.tools.tools().await?,
            None => vec![],
        };
        let attached = Private::new()?;
        let input = content(&req.input, &attached).await?;
        let mut late = vec![];
        loop {
            let private = Private::new()?;
            let id = resume.as_deref().map(|s| split(s).0);
            let launch =
                start::launch(self.turn_launch(program.clone())?, &req, id, attached.path(), &private)?;
            let mut first = input.clone();
            if resume.is_none()
                && let Some(t) = attach::retell(&req.history)
            {
                first.insert(0, json!({ "type": "text", "text": t }));
            }
            let mut story = Story::default();
            story.names =
                names.iter().map(|t| (wire_name(&t.name), (t.name.clone(), t.title.clone()))).collect();
            let end = self
                .run(&launch, first, &mut req, &events, &mut story, &mut late, receipts, &attached, &mut busy)
                .await?;
            let (result, said) = match &end {
                End::Result(v) => {
                    let errors = v["errors"].as_array().into_iter().flatten().filter_map(Value::as_str);
                    let errors = errors.collect::<Vec<_>>().join("\n");
                    (
                        v.clone(),
                        if errors.is_empty() {
                            v["result"].as_str().unwrap_or_default().into()
                        } else {
                            errors
                        },
                    )
                }
                End::Silent(words) => (Value::Null, words.clone()),
                End::MissingSession => {
                    resume = None;
                    req.session = None;
                    continue;
                }
            };
            let no_answer = result["subtype"] == "error_max_structured_output_retries";
            if !no_answer
                && (result["is_error"] != false || result["subtype"] != "success" || story.error.is_some())
            {
                return Err(explain(&story, &said, &result, req.model.as_deref()));
            }
            let before = resume.as_deref().map(|s| split(s).1).unwrap_or_default();
            let grew = story.totals.since(&before);
            let mut usage = story.usage.clone();
            (usage.input_tokens, usage.cached_tokens, usage.output_tokens) =
                (grew.input, grew.cached, grew.output);
            // On a plan the figure is what it would have cost elsewhere, not what anyone pays.
            usage.cost_micros = story.metered.then_some(grew.micros);
            let mut text = if story.answer.is_empty() {
                result["result"].as_str().unwrap_or_default().to_string()
            } else {
                story.answer.clone()
            };
            let data = req.output_schema.as_ref().and_then(|s| {
                let given = result["structured_output"].clone();
                if !given.is_null() && schema::check(&given, s).is_ok() {
                    return Some(given);
                }
                schema::answer(&text, s)
                    .inspect_err(|e| tracing::warn!(e, "Claude Code's answer does not match"))
                    .ok()
            });
            if text.is_empty()
                && let Some(d) = &data
            {
                text = d.to_string();
            }
            let id = result["session_id"].as_str().map(str::to_string).or(story.session.clone());
            return Ok(Ended {
                session: id.map(|id| join(&id, &story.totals)),
                model: story.model.clone(),
                text,
                data,
                usage,
                leftover: late,
            });
        }
    }

    async fn compact(&self, session: &str) -> Result<Option<String>> {
        self.compact_on(session, None).await
    }

    async fn compact_on(&self, session: &str, model: Option<&str>) -> Result<Option<String>> {
        let (id, _) = split(session);
        if !ours(session) || !history::valid_id(id) {
            return Ok(None);
        }
        let mut busy = self.claim(Some(id))?;
        let program = self.checked_launch().await?;
        let (_keep, steer) = mpsc::channel(1);
        // The conversation belongs to the folder it was held in.
        let cwd =
            transcript(id, self.home()).await.and_then(|t| place(&t)).unwrap_or_else(std::env::temp_dir);
        let mut req = TurnRequest {
            run_id: new_id("run"),
            model: model.filter(|m| *m != "default").map(str::to_owned),
            effort: None,
            system: String::new(),
            input: vec![],
            history: vec![],
            session: Some(session.into()),
            reopen: None,
            prompt_guard: None,
            cwd,
            extra_dirs: vec![],
            mcp: None,
            tools: Arc::new(Nothing),
            output_schema: None,
            network: false,
            own_tools: false, // it only shortens
            cancel: Default::default(),
            steer,
        };
        let private = Private::new()?;
        let attached = Private::new()?;
        let launch = start::launch(self.turn_launch(program)?, &req, Some(id), attached.path(), &private)?;
        let (events, mut ignored) = mpsc::channel(64);
        tokio::spawn(async move { while ignored.recv().await.is_some() {} });
        let mut story = Story::default();
        let ask = vec![json!({ "type": "text", "text": "/compact" })];
        let mut late = vec![];
        let mut receipts = Steering::default();
        let run = self.run(
            &launch,
            ask,
            &mut req,
            &events,
            &mut story,
            &mut late,
            &mut receipts,
            &attached,
            &mut busy,
        );
        let end = tokio::time::timeout(Duration::from_secs(600), run).await;
        match end.map_err(|_| fault::down(ID, NAME).detail("compaction took over ten minutes"))?? {
            End::Result(v)
                if v["is_error"] != false || v["subtype"] != "success" || story.error.is_some() =>
            {
                Err(explain(&story, v["result"].as_str().unwrap_or_default(), &v, None))
            }
            // A successful answer to a slash command need not have shortened anything.
            End::Result(v)
                if story.session.as_deref() != Some(id)
                    || v["session_id"] != id
                    || !v["parent_tool_use_id"].is_null() =>
            {
                Err(fault::protocol(ID, NAME, "unexpected session during compaction"))
            }
            End::Result(_) => match story.compaction {
                Compaction::Completed => Ok(Some(join(id, &story.totals))),
                Compaction::Failed => Err(fault::down(ID, NAME).detail("compaction failed")),
                Compaction::Unconfirmed => Err(fault::protocol(ID, NAME, "no compaction confirmation")),
            },
            End::MissingSession => Err(fault::lost(ID, NAME)),
            End::Silent(w) => Err(explain(&story, &w, &Value::Null, None)),
        }
    }

    /// Claude Code has no command for this, so remove the file it keeps the conversation in.
    async fn forget(&self, session: &str) -> Result<bool> {
        Ok(self.remove_session(session).await? == SessionRemoval::Deleted)
    }

    fn removes_session_files(&self, session: &str) -> bool {
        ours(session) && history::valid_id(split(session).0)
    }

    async fn remove_session(&self, session: &str) -> Result<SessionRemoval> {
        if !self.removes_session_files(session) {
            return Ok(SessionRemoval::Retained);
        }
        let id = split(session).0.to_owned();
        let home = self.home().to_owned();
        let busy = self.claim(Some(&id))?;
        tokio::task::spawn_blocking(move || {
            let _busy = busy;
            history::remove(&home, &id)
        })
        .await?
    }
}

/// The file of one conversation. Only a real id is looked for, never a path.
async fn transcript(id: &str, home: &Path) -> Option<PathBuf> {
    if id.len() != 36 || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
        return None;
    }
    let mut dirs = tokio::fs::read_dir(home.join("projects")).await.ok()?;
    while let Ok(Some(d)) = dirs.next_entry().await {
        let p = d.path().join(format!("{id}.jsonl"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}
/// The folder a conversation was held in, from its first lines.
fn place(transcript: &Path) -> Option<PathBuf> {
    use std::io::BufRead;
    let f = std::io::BufReader::new(std::fs::File::open(transcript).ok()?);
    f.lines().take(50).map_while(std::result::Result::ok).find_map(|l| {
        let v: Value = serde_json::from_str(&l).ok()?;
        v["cwd"].as_str().map(PathBuf::from).filter(|p| p.is_dir())
    })
}
struct Nothing;
#[async_trait]
impl ToolHost for Nothing {
    async fn tools(&self) -> Result<Vec<chausar_kernel::ToolSpec>> {
        Ok(vec![])
    }
    async fn call(&self, name: &str, _: Value) -> Result<Value> {
        Err(Error::not_found("tool", name))
    }
}
