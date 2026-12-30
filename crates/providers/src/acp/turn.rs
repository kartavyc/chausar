//! What happens between the owner's message and the answer.

use super::cell::Errand;
use super::options::{deletes, level, models, option, quiet, reopening};
use super::story::{Story, Verdict};
use super::{Acp, HELD, Live, QUICK, RESTORE, TURN, cursor, mark, split};
use crate::gate::Seen;
use crate::private::Private;
use crate::rpc::{CallError, Incoming, Peer};
use crate::runtime::*;
use crate::{attach, bridge, fault, schema};
use chausar_kernel::approval::native::{NativePermissionDelivery as Delivery, Reply};
use chausar_kernel::{Code, Error, Result, new_id};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

// A restarted program can advertise different capabilities from the saved catalogue.
// Recheck the live selection after both model and effort changes. An acknowledgement
// without a uniquely identified, audio-capable current model is enough only for text.
fn confirms_audio(reply: &Value, hello: &Value, id: &str) -> bool {
    let listed = models(reply, hello);
    let mut matching = listed.iter().filter(|m| m.id == id);
    matching.next().is_some_and(|m| m.is_default && m.capabilities.audio) && matching.next().is_none()
}

fn voice_block(model: Option<&ModelInfo>, voice: Option<crate::VoiceAttachment>) -> Option<Value> {
    let model = model?;
    let clip = voice.filter(|v| model.capabilities.audio && v.model == model.id)?;
    Some(json!({"type":"audio", "mimeType":"audio/wav", "data":clip.data}))
}

impl Acp {
    /// Continue the old session, or start a new one. Also says whether it knows the past.
    async fn session(
        &self,
        live: &mut Live,
        req: &TurnRequest,
        folder: &Private,
    ) -> Result<(String, Value, bool)> {
        let can = live.hello["agentCapabilities"].clone();
        let servers = match (&live.tools, &self.bridge) {
            (Some(m), _) if can["mcpCapabilities"]["http"] == true => json!([{
                "type": "http", "name": "chausar", "url": m.url,
                "headers": [{ "name": "Authorization", "value": format!("Bearer {}", m.token) }],
            }]),
            (Some(m), Some(b)) => json!([bridge::server(b, m, folder)?]),
            _ => json!([]),
        };
        let mut params = json!({ "cwd": req.cwd, "mcpServers": servers });
        if can["sessionCapabilities"]["additionalDirectories"].is_object() && !req.extra_dirs.is_empty() {
            params["additionalDirectories"] = json!(req.extra_dirs);
        }
        let method = reopening(&live.hello);
        if let (Some(method), Some(old)) = (method, &req.session) {
            let id = split(old).0;
            live.watch.session = Some(id.into());
            let mut params = params.clone();
            params["sessionId"] = id.into();
            if self.is_antigravity() {
                params["_meta"] = super::antigravity::session_meta();
            }
            match Self::call(live, method, params, RESTORE).await {
                Ok(v) => return Ok((id.into(), v, true)),
                Err(CallError::Refused(e)) if super::missing_session(&e) => {
                    tracing::info!(
                        provider = self.about.id,
                        error = e.code,
                        "its session is gone, starting a new one from our history"
                    );
                }
                Err(e) => return Err(self.explain(live, e).await),
            }
        }
        let (id, v) = self.new_session(live, params, RESTORE).await?;
        Ok((id, v, false))
    }

    pub(super) async fn new_session(
        &self,
        live: &mut Live,
        mut params: Value,
        limit: Duration,
    ) -> Result<(String, Value)> {
        if self.is_antigravity() {
            params["_meta"] = super::antigravity::session_meta();
        }
        live.watch = Default::default();
        let v = self.ask(live, "session/new", params, limit).await?;
        let Some(id) = v["sessionId"].as_str().filter(|s| !s.trim().is_empty()) else {
            return Err(fault::protocol(&self.about.id, &self.about.name, "a session without an id"));
        };
        Ok((id.into(), v))
    }

    /// Choose the model and how hard it thinks, where the program offers that.
    pub(super) async fn choose(
        &self,
        live: &mut Live,
        session: &str,
        about: &Value,
        chosen: Option<&str>,
        effort: Option<Effort>,
    ) -> Result<Option<ModelInfo>> {
        if about.get("sessionId").is_some_and(|id| id != session) {
            return Err(fault::protocol(&self.about.id, &self.about.name, "unexpected session"));
        }
        let mut found = models(about, &live.hello);
        if self.is_opencode() {
            found.retain(|m| !m.id.trim().is_empty() && m.id != "default");
            if let Some(want) = chosen.filter(|m| *m != "default")
                && found.iter().filter(|m| m.id == want).count() != 1
            {
                return Err(fault::no_model(&self.about.id, &self.about.name, Some(want)));
            }
        }
        if self.is_antigravity() {
            super::hermes::clean(&mut found);
            found.retain(|m| m.id != "default");
            if found.is_empty() || chosen == Some("default") {
                return Err(fault::no_model(&self.about.id, &self.about.name, None));
            }
        }
        // Without an explicit choice, use the plan's first advertised model.
        let chosen =
            chosen.or_else(|| found.first().filter(|_| self.is_antigravity()).map(|m| m.id.as_str()));
        // A late turn must not refill a revoked or refreshed account catalogue.
        if !found.is_empty() && !self.is_hermes() && !self.is_antigravity() && !self.is_opencode() {
            self.known.lock().unwrap_or_else(|p| p.into_inner()).models.clone_from(&found);
        }
        let mut current = found.iter().find(|m| m.is_default).map(|m| m.id.clone());
        let mut options = about["configOptions"].clone();
        let mut audio_confirmed = true;
        // Some programs acknowledge the change but return their previous (possibly paid)
        // model. Never send a prompt when the reply contradicts an explicit choice.
        let confirm = |reply: &Value| -> Result<()> {
            if reply.get("sessionId").is_some_and(|id| id != session) {
                return Err(fault::protocol(&self.about.id, &self.about.name, "unexpected session"));
            }
            if let Some(want) = chosen.filter(|m| *m != "default") {
                let mut reported = reply["configOptions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|o| o["category"] == "model")
                    .filter_map(|o| o["currentValue"].as_str())
                    .chain(reply["models"]["currentModelId"].as_str())
                    .chain(reply["currentModelId"].as_str());
                if reported.any(|model| model != want) {
                    return Err(fault::no_model(&self.about.id, &self.about.name, Some(want)));
                }
            }
            Ok(())
        };
        if let Some(want) = chosen.filter(|m| *m != "default" && current.as_deref() != Some(*m)) {
            if !found.iter().any(|m| m.id == want) {
                return Err(fault::no_model(&self.about.id, &self.about.name, Some(want)));
            }
            let set = match option(&options, "model") {
                Some(o) => {
                    let p = json!({ "sessionId": session, "configId": o["id"], "value": want });
                    self.ask(live, "session/set_config_option", p, QUICK).await?
                }
                None => {
                    self.ask(
                        live,
                        "session/set_model",
                        json!({ "sessionId": session, "modelId": want }),
                        QUICK,
                    )
                    .await?
                }
            };
            confirm(&set)?;
            audio_confirmed = confirms_audio(&set, &live.hello, want);
            if set["configOptions"].is_array() {
                options = set["configOptions"].clone(); // each model has its own thinking levels
            }
            current = Some(want.into());
        } else {
            confirm(about)?;
        }
        if let (Some(effort), Some(o)) = (effort, option(&options, "thought_level"))
            && let Some(value) = level(o, effort)
            && o["currentValue"] != value
        {
            let p = json!({ "sessionId": session, "configId": o["id"], "value": value });
            match Self::call(live, "session/set_config_option", p, QUICK).await {
                Ok(set) => {
                    confirm(&set)?;
                    audio_confirmed &=
                        current.as_deref().is_some_and(|id| confirms_audio(&set, &live.hello, id));
                }
                Err(e) => {
                    audio_confirmed = false;
                    tracing::debug!(provider = self.about.id, %e, "kept its own thinking level");
                }
            }
        }
        Ok(current.and_then(|id| {
            let mut matching = found.into_iter().filter(|m| m.id == id);
            let mut selected = matching.next()?;
            selected.capabilities.audio &= audio_confirmed && matching.next().is_none();
            Some(selected)
        }))
    }

    /// Keep it from using its own tools, as far as it lets us. There is no switch for that in the
    /// protocol, and not every program asks before it acts, so one without such a mode is refused.
    async fn hold(&self, live: &mut Live, session: &str, about: &mut Value) -> Result<String> {
        let Some((config, mode)) = quiet(about) else {
            return Err(fault::no_restraint(&self.about.id, &self.about.name));
        };
        let (method, params) = match config {
            Some(o) => {
                ("session/set_config_option", json!({ "sessionId": session, "configId": o, "value": mode }))
            }
            None => ("session/set_mode", json!({ "sessionId": session, "modeId": mode })),
        };
        match Self::call(live, method, params, QUICK).await {
            Ok(set) => {
                if set.get("sessionId").is_some_and(|id| id != session)
                    || set["configOptions"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|o| o["category"] == "mode")
                        .filter_map(|o| o["currentValue"].as_str())
                        .chain(set["modes"]["currentModeId"].as_str())
                        .any(|actual| actual != mode)
                {
                    return Err(fault::no_restraint(&self.about.id, &self.about.name));
                }
                // A mode change can also replace the session's model catalogue.
                if option(&set["configOptions"], "model").is_some() {
                    about["configOptions"] = set["configOptions"].clone();
                }
                if set["models"].is_object() {
                    about["models"] = set["models"].clone();
                }
                Ok(mode)
            }
            Err(CallError::Refused(e)) => {
                Err(fault::no_restraint(&self.about.id, &self.about.name).detail(fault::scrub(&e.message)))
            }
            Err(e) => Err(self.explain(live, e).await),
        }
    }

    async fn prompt(
        &self,
        live: &mut Live,
        session: &str,
        blocks: Value,
        req: &TurnRequest,
        events: &mpsc::Sender<TurnEvent>,
        story: &mut Story,
    ) -> Result<()> {
        let Live { peer, news, watch, .. } = live;
        let params = json!({ "sessionId": session, "prompt": blocks });
        let mut stopping = None::<tokio::time::Instant>;
        let mut asks = Asks::default();
        let guard = Some(req.prompt_dispatch_guard()?);
        let answer = {
            let mut call = std::pin::pin!(peer.call_dispatch_guarded("session/prompt", params, TURN, guard));
            loop {
                let give_up = stopping.unwrap_or_else(|| tokio::time::Instant::now() + TURN);
                if let Some(what) = &story.broke_out {
                    let e = fault::no_restraint(&self.about.id, &self.about.name)
                        .detail(format!("it did \"{what}\" although it was told not to act"));
                    asks.withdraw(peer, story).await;
                    peer.stop();
                    return Err(e);
                }
                tokio::select! {
                    biased;
                    _ = req.cancel.cancelled(), if stopping.is_none() => {
                        // Every question still open is withdrawn, and the program hears so.
                        asks.withdraw(peer, story).await;
                        peer.note("session/cancel", json!({ "sessionId": session })).await;
                        stopping = Some(tokio::time::Instant::now() + Duration::from_secs(5));
                    }
                    _ = tokio::time::sleep_until(give_up) => {
                        asks.withdraw(peer, story).await;
                        peer.stop();
                        return Err(fault::stopped());
                    }
                    r = &mut call => break r,
                    Some(m) = news.recv() => {
                        watch.hear(&m);
                        if let Some(ask) = Self::hear(peer, session, m, req, events, story, false).await {
                            asks.add(ask, req.tools.clone(), self.ask_for);
                        }
                    }
                    Some(done) = asks.next(), if asks.any() => asks.answer(peer, done, events, req, story).await,
                }
            }
        };
        asks.withdraw(peer, story).await;
        // Drain only the backlog already queued at completion. Never grant
        // a permission after the prompt has ended, including automatic ones.
        for _ in 0..news.len() {
            let Ok(m) = news.try_recv() else { break };
            watch.hear(&m);
            Self::hear(peer, session, m, req, events, story, true).await;
        }
        if req.cancel.is_cancelled() {
            return Err(fault::stopped());
        }
        if let Some(what) = &story.broke_out {
            return Err(fault::no_restraint(&self.about.id, &self.about.name)
                .detail(format!("it did \"{what}\" although it was told not to act")));
        }
        if !matches!(answer, Err(CallError::Blocked(_)))
            && let Some(billing) = story.cursor_billing
        {
            return Err(billing.error());
        }
        let end = match answer {
            Ok(v) => v,
            Err(e) => return Err(self.explain(live, e).await),
        };
        if self.is_antigravity() {
            super::antigravity::check_answer(&story.answer(), &self.about.name)?;
        }
        let early = match end["stopReason"].as_str().unwrap_or_default() {
            "end_turn" => return Ok(()),
            "refusal" => return Err(fault::refused(&self.about.id, &self.about.name)),
            "cancelled" => {
                return Err(
                    fault::down(&self.about.id, &self.about.name).detail("it cancelled the turn by itself")
                );
            }
            "max_tokens" => "the answer reached the model's length limit",
            "max_turn_requests" => "it reached its own limit of steps",
            _ => return Ok(()),
        };
        let text = format!("{} stopped early because {early}.", self.about.name);
        let _ = events.send(TurnEvent::Notice { text }).await;
        Ok(())
    }
    /// What the program said. A question for the owner is handed back, to be waited for beside the
    /// loop; everything else is answered here.
    async fn hear(
        peer: &Peer,
        session: &str,
        m: Incoming,
        req: &TurnRequest,
        events: &mpsc::Sender<TurnEvent>,
        story: &mut Story,
        finished: bool,
    ) -> Option<Ask> {
        match m {
            Incoming::Note { method, params } => {
                // Helpers it starts have sessions of their own. Their words are not its answer.
                if matches!(
                    method.as_str(),
                    "opencode/session/child_update" | "_opencode/session/child_update"
                ) {
                    if let Some(e) = story.child_update(session, &params) {
                        let _ = events.send(e).await;
                    }
                } else if method == "session/update" && params["sessionId"] == session {
                    for e in story.on(&params["update"]) {
                        let _ = events.send(e).await;
                    }
                }
                None
            }
            Incoming::Ask { id, method, params } if method == "session/request_permission" => {
                if params["sessionId"] != session {
                    peer.reply(id, cancelled()).await;
                    return None;
                }
                let call = &params["toolCall"];
                let tool_call = call["toolCallId"].as_str().unwrap_or_default();
                if finished || req.cancel.is_cancelled() {
                    if let Some(e) = story.private_permission(call) {
                        let _ = events.send(e).await;
                    }
                    story.deny_tool(tool_call, call);
                    peer.reply(id, cancelled()).await;
                    return None;
                }
                let options = params["options"].clone();
                let verdict = story.allows(call);
                if let Some(e) = story.private_permission(call) {
                    let _ = events.send(e).await;
                }
                match verdict {
                    Verdict::Yes => {
                        let reply = choose(&options, true);
                        if reply["outcome"]["outcome"] != "selected" {
                            story.deny_tool(tool_call, call);
                        }
                        peer.reply(id, reply).await;
                    }
                    Verdict::Fetch => {
                        allow_native(peer, id, &options, events, req, None, || {
                            story.deny_tool(tool_call, call);
                        })
                        .await;
                    }
                    Verdict::No(text) => {
                        story.deny_tool(tool_call, call);
                        peer.reply(id, choose(&options, false)).await;
                        let _ = events.send(TurnEvent::Notice { text: text.into() }).await;
                    }
                    Verdict::NoPrivate => {
                        story.deny_tool(tool_call, call);
                        peer.reply(id, choose(&options, false)).await;
                    }
                    Verdict::Ask(mut act) => {
                        // The program's tool ID is for matching its updates. Each permission
                        // question needs its own identity, even when the action is identical.
                        act.request_id = Some(new_id("req"));
                        story.review_helper_launch(tool_call);
                        return Some(Ask { id, tool_call: tool_call.into(), options, act });
                    }
                }
                None
            }
            Incoming::Ask { .. } => {
                Self::decline(peer, m).await;
                None
            }
        }
    }

    async fn blocks(parts: &[Input], images: bool, attached: &Private) -> Result<Vec<Value>> {
        let link = |name: &str, mime: &str, path: &PathBuf| {
            let uri = reqwest::Url::from_file_path(path).map(|u| u.to_string()).unwrap_or_default();
            json!({ "type": "resource_link", "name": name, "mimeType": mime, "uri": uri })
        };
        let mut out = vec![];
        for p in parts {
            out.push(match p {
                Input::Text { text } => json!({ "type": "text", "text": text }),
                Input::Image { path, mime } if images => {
                    json!({ "type": "image", "mimeType": mime, "data": attach::encode(path).await? })
                }
                Input::Image { path, mime } => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    link(&name, mime, &attached.copy(&name, path).await?)
                }
                Input::File { path, name, mime } => link(name, mime, &attached.copy(name, path).await?),
            });
        }
        Ok(out)
    }

    /// One turn, from the start of the program to its end.
    pub(super) async fn work(
        &self,
        mut req: TurnRequest,
        events: mpsc::Sender<TurnEvent>,
        seen: &Seen,
        goal_review: bool,
        voice: Option<crate::VoiceAttachment>,
    ) -> Result<Ended> {
        std::fs::create_dir_all(&req.cwd)?;
        // Links in the path would make our own folder look like another.
        req.cwd = req.cwd.canonicalize()?;
        let attached = Private::new()?;
        let errand = Errand {
            goal_review,
            read: vec![attached.path().into()],
            seen: seen.clone(),
            ..Errand::of(&req)
        };
        let mut busy = self.claim(req.session.as_deref().map(|s| split(s).0))?;
        // Starting may yield while preparing confinement. Once spawned, the child comes straight back here.
        let mut live = tokio::select! {
            biased;
            _ = req.cancel.cancelled() => return Err(fault::stopped()),
            r = self.start(errand) => r?,
        };
        busy.until_exit(live.peer.gone());
        let result = self.run_turn(&mut live, &mut req, &events, seen, &attached, voice, &mut busy).await;
        self.learn(&live);
        // The caller can release the native lease once we return, so wait for the child to exit.
        if result.is_ok() {
            // Let it save the conversation before anyone resumes it.
            live.peer.finish(Duration::from_secs(5)).await;
        } else {
            live.peer.stop_and_wait().await;
        }
        result
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_turn(
        &self,
        live: &mut Live,
        req: &mut TurnRequest,
        events: &mpsc::Sender<TurnEvent>,
        seen: &Seen,
        attached: &Private,
        voice: Option<crate::VoiceAttachment>,
        busy: &mut crate::sessions::Claim,
    ) -> Result<Ended> {
        // A session may or may not keep the mode it was put in. So held work always gets a new one,
        // and ordinary work never goes on in one that was held.
        let given_up = req.session.take_if(|s| !req.own_tools || s.ends_with(HELD));
        // Never add a recording to a reusable session, including when the
        // provider accepts the prompt but the turn is interrupted.
        if voice.is_some() {
            req.session = None;
        }
        let cancel = req.cancel.clone();
        let start = async {
            self.initialize(live).await?;
            let (id, mut about, knows) = self.session(live, req, attached).await?;
            if self.able(&live.hello).sessions {
                busy.include(&id)?;
            }
            live.watch.session = Some(id.clone());
            let mode = match req.own_tools {
                true => None,
                false => Some(self.hold(live, &id, &mut about).await?),
            };
            let model = self.choose(live, &id, &about, req.model.as_deref(), req.effort).await?;
            if let Some(old) = given_up.filter(|_| deletes(&live.hello)) {
                let old = json!({ "sessionId": split(&old).0 });
                let _ = Self::call(live, "session/delete", old, QUICK).await;
            }
            Ok::<_, Error>((id, knows, model, mode))
        };
        let (id, knows, model, mode) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(fault::stopped()),
            r = start => r?,
        };
        let audio = voice_block(
            model.as_ref(),
            voice.filter(|_| {
                req.input.iter().any(|p| matches!(p, Input::Text { text } if !text.trim().is_empty()))
            }),
        );
        let model = model.map(|m| m.id);
        let told = mark(&req.system) + if req.own_tools && audio.is_none() { "" } else { HELD };
        let able = self.able(&live.hello);
        // The review lives in this cell only, so nothing resumes it or opens it later to delete it.
        let keep = (able.sessions && !live.goal_review).then(|| format!("{id}#{told}"));
        let _ = events.send(TurnEvent::Started { session: keep.clone(), model: model.clone() }).await;
        if keep.is_some() {
            self.remember(&id, &req.cwd, model.as_deref().or(req.model.as_deref()));
        }
        live.watch.begin();

        let mut story = Story::default();
        story.cursor = self.about.id == cursor::ID;
        story.grok = self.about.id == super::grok::ID;
        story.opencode = self.is_opencode();
        // Pi is available as a custom ACP program. Use its protocol identity
        // for the label only, never infer it from a tool title or grant access.
        story.pi = live.hello["agentInfo"]["name"] == "pi-acp";
        story.network = req.network;
        story.confined = live.cell.is_some();
        story.program.clone_from(&self.about.name);
        if let Some(mode) = mode {
            story.held = true;
            let text = format!(
                "{} cannot put its own tools away, so it was kept in its \"{mode}\" mode and every request to act was refused.",
                self.about.name
            );
            let _ = events.send(TurnEvent::Notice { text }).await;
        }
        story.roots.push(req.cwd.clone());
        story.roots.extend(req.extra_dirs.iter().cloned());
        if req.mcp.is_some() {
            let tools = req.tools.tools().await?;
            if able.tools {
                story.ours = tools;
            } else if !knows && !tools.is_empty() {
                let with = if req.own_tools { "with its own" } else { "without any" };
                let text = format!("{} cannot use Chausar's tools, so it works {with}.", self.about.name);
                let _ = events.send(TurnEvent::Notice { text }).await;
            }
        }

        let mut first = vec![];
        let text = |t: String| json!({ "type": "text", "text": t });
        let heard = req.session.as_deref().map(|s| split(s).1).unwrap_or_default();
        if !req.system.is_empty() && !(knows && heard == told) {
            let new = if knows { " They replace the earlier ones." } else { "" };
            first.push(text(format!(
                "<instructions>\n{}\n</instructions>\nFollow these instructions in this conversation.{new}",
                req.system
            )));
        }
        if !knows && let Some(t) = attach::retell(&req.history) {
            first.push(text(t));
        }
        first.extend(Self::blocks(&req.input, able.images, attached).await?);
        first.extend(audio);
        if let Some(s) = &req.output_schema {
            first.push(text(schema::instruct(s)));
        }
        let data = async {
            self.prompt(live, &id, first.into(), req, events, &mut story).await?;
            let mut data = None;
            if let Some(s) = &req.output_schema {
                let mut got = schema::answer(&story.answer(), s);
                if let Err(wrong) = &got {
                    // One chance to correct itself.
                    if let Some(e) = story.release(false) {
                        let _ = events.send(e).await;
                    }
                    let again = format!("That answer does not fit: {wrong}. {}", schema::instruct(s));
                    self.prompt(live, &id, json!([text(again)]), req, events, &mut story).await?;
                    got = schema::answer(&story.answer(), s);
                }
                data = got.inspect_err(|e| tracing::warn!(e, "the answer does not match")).ok();
            }
            Ok::<_, Error>(data)
        }
        .await;
        for e in story.finish_tools(data.is_ok()) {
            let _ = events.send(e).await;
        }
        let data = data?;
        let answer = story.answer();
        if let Some(e) = story.release(true) {
            let _ = events.send(e).await;
        }
        // Only the gate sees whether it ever came for them.
        if live.cell.is_some() && !live.goal_review && !knows && !story.ours.is_empty() && !seen.took_tools()
        {
            let text =
                format!("{} did not take Chausar's tools, so it worked with its own.", self.about.name);
            let _ = events.send(TurnEvent::Notice { text }).await;
        }
        let late = leftover(&mut req.steer);
        let keep = self.after_turn(live, keep);
        Ok(Ended { session: keep, model, text: answer, data, usage: story.usage, leftover: late })
    }
}

/// One answer to a permission request. Never "always": each request is decided anew.
fn choose(options: &Value, yes: bool) -> Value {
    let kind = if yes { "allow_once" } else { "reject_once" };
    let choice = options
        .as_array()
        .into_iter()
        .flatten()
        .find(|o| o["kind"] == kind && o["optionId"].as_str().is_some_and(|id| !id.is_empty()));
    match choice {
        Some(o) => json!({ "outcome": { "outcome": "selected", "optionId": o["optionId"] } }),
        None => cancelled(),
    }
}
fn cancelled() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

struct NativeAction<'a> {
    act: &'a OwnAct,
    permission: Option<Reply>,
}

async fn allow_native(
    peer: &Peer,
    id: Value,
    options: &Value,
    events: &mpsc::Sender<TurnEvent>,
    req: &TurnRequest,
    action: Option<NativeAction<'_>>,
    deny: impl FnOnce(),
) {
    let (act, mut permission) = action.map_or((None, None), |a| (Some(a.act), a.permission));
    let reply = choose(options, true);
    let mut denied_by_policy = false;
    let mut stopped = false;
    let reviewed = permission.is_some();
    if reply["outcome"]["outcome"] == "selected" {
        // After an allow reply the provider can act without sending any further tool updates.
        let guard = tokio::select! {
            biased;
            _ = req.cancel.cancelled() => None,
            guard = async {
                if events.is_closed()
                    || !reviewed && events.send(TurnEvent::ToolActivity).await.is_err()
                    || req.cancel.is_cancelled()
                {
                    stopped = true;
                    return None;
                }
                let approval_id = permission.as_ref().map(Reply::approval_id);
                match req.tools.before_native_action(act, approval_id).await {
                    Ok(guard) => Some(guard),
                    Err(e) => {
                        denied_by_policy = e.code == Code::Denied;
                        stopped = e.code == Code::Cancelled;
                        tracing::warn!(code = ?e.code, "native tool activity could not be recorded");
                        None
                    }
                }
            } => guard,
        };
        if let Some(guard) = guard.filter(|_| !req.cancel.is_cancelled()) {
            let cancel = req.cancel.clone();
            let dispatch: DispatchGuard = std::sync::Arc::new(move |write| {
                if cancel.is_cancelled() {
                    return Err(fault::stopped());
                }
                guard(write)
            });
            let send = peer.reply_guarded(id.clone(), reply, dispatch, permission.take());
            let sent = tokio::select! {
                biased;
                sent = tokio::time::timeout(QUICK, send) => sent.ok(),
                _ = req.cancel.cancelled() => None,
            };
            match sent {
                Some(Ok(true)) => {
                    if reviewed {
                        let _ = events.send(TurnEvent::ToolActivity).await;
                    }
                    return;
                }
                Some(Err(e)) => {
                    denied_by_policy = e.code == Code::Denied;
                    tracing::warn!(code = ?e.code, "native tool reply was blocked");
                }
                Some(Ok(false)) | None => {
                    deny();
                    peer.stop();
                    return;
                }
            }
        }
    }
    if let Some(permission) = permission {
        permission.finish(if stopped || req.cancel.is_cancelled() {
            Delivery::Cancelled
        } else {
            Delivery::Withheld
        });
    }
    deny();
    peer.reply(id, cancelled()).await;
    if denied_by_policy && !req.cancel.is_cancelled() {
        let permission_notice = "The current permissions do not allow this tool request.";
        let _ = events.send(TurnEvent::Notice { text: permission_notice.into() }).await;
    }
}

/// A request the owner decides.
pub(super) struct Ask {
    id: Value,
    tool_call: String,
    options: Value,
    act: OwnAct,
}
/// The requests being decided while the turn goes on. Each is answered on its own, in the order
/// the answers come.
#[derive(Default)]
struct Asks {
    open: tokio::task::JoinSet<(Ask, Option<Permit>)>,
    /// The request and tool IDs still waiting, so a withdrawn call is hidden before its reply.
    ids: Vec<(Value, String)>,
}
impl Asks {
    fn add(&mut self, ask: Ask, host: std::sync::Arc<dyn ToolHost>, wait: Duration) {
        self.ids.push((ask.id.clone(), ask.tool_call.clone()));
        self.open.spawn(async move {
            let got = match tokio::time::timeout(wait, host.permit(&ask.act)).await {
                Ok(Ok(p)) => Some(p),
                Ok(Err(e)) => {
                    tracing::warn!(code = ?e.code, "a permission could not be asked for");
                    Some(Permit::No)
                }
                Err(_) => None,
            };
            (ask, got)
        });
    }
    fn any(&self) -> bool {
        !self.open.is_empty()
    }
    async fn next(&mut self) -> Option<(Ask, Option<Permit>)> {
        loop {
            match self.open.join_next().await? {
                Ok(done) => return Some(done),
                Err(e) => tracing::warn!(%e, "a permission wait ended without an answer"),
            }
        }
    }
    async fn answer(
        &mut self,
        peer: &Peer,
        (ask, got): (Ask, Option<Permit>),
        events: &mpsc::Sender<TurnEvent>,
        req: &TurnRequest,
        story: &mut Story,
    ) {
        self.ids.retain(|(id, _)| *id != ask.id);
        let permission_notice = match got {
            Some(permit @ (Permit::Yes | Permit::Reviewed(_))) => {
                let permission = match permit {
                    Permit::Reviewed(reply) => Some(reply),
                    _ => None,
                };
                let action = NativeAction { act: &ask.act, permission };
                allow_native(peer, ask.id, &ask.options, events, req, Some(action), || {
                    story.deny_tool(&ask.tool_call, &ask.act.request);
                })
                .await;
                if !self.ids.iter().any(|(_, call)| call == &ask.tool_call)
                    && let Some(event) = story.finish_helper_review(&ask.tool_call)
                {
                    let _ = events.send(event).await;
                }
                return;
            }
            Some(Permit::No) => "The owner declined the tool request.",
            None => "Nobody answered the tool request in time.",
        };
        story.deny_tool(&ask.tool_call, &ask.act.request);
        if req.cancel.is_cancelled() {
            peer.reply(ask.id, cancelled()).await;
            return;
        }
        peer.reply(ask.id, choose(&ask.options, false)).await;
        let _ = events.send(TurnEvent::Notice { text: permission_notice.into() }).await;
    }
    /// Stop waiting for every open request, and tell the program each was cancelled.
    async fn withdraw(&mut self, peer: &Peer, story: &mut Story) {
        self.open.abort_all();
        while self.open.join_next().await.is_some() {}
        for (id, tool_call) in std::mem::take(&mut self.ids) {
            story.deny_tool(&tool_call, &Value::Null);
            peer.reply(id, cancelled()).await;
        }
    }
}

#[cfg(test)]
#[test]
fn voice_requires_a_live_audio_handshake_and_the_reviewed_model() {
    let wav = "UklGRiQZAABXQVZFZm10IBAAAAABAAEAgD4AAAB9AAACABAAZGF0YQAZAAAA".to_owned() + &"A".repeat(8532);
    let clip = || crate::VoiceAttachment::wav("sample".into(), wav.clone());
    let live = |audio: bool, options: Value| {
        models(
            &json!({"configOptions":[{"category":"model","options":options}]}),
            &json!({"agentCapabilities":{"promptCapabilities":{"audio":audio}}}),
        )
    };
    let one = json!([{"value":"sample"}]);
    let listed = live(true, one.clone());
    assert_eq!(
        voice_block(listed.first(), clip()),
        Some(json!({"type":"audio","mimeType":"audio/wav","data":wav}))
    );
    assert_eq!(voice_block(live(false, one).first(), clip()), None);
    assert_eq!(voice_block(None, clip()), None);
    assert_eq!(voice_block(listed.first(), None), None);
    let several = live(
        true,
        json!([
            {"value":"sample"},
            {"value":"different","inputModalities":["audio"]},
        ]),
    );
    assert_eq!(voice_block(several.first(), clip()), None);
    assert!(several.last().unwrap().capabilities.audio);
    assert_eq!(voice_block(several.last(), clip()), None);
    let muted = live(true, json!([{"value":"sample","inputModalities":["text"]}]));
    assert_eq!(voice_block(muted.first(), clip()), None);
}

#[test]
fn voice_requires_a_fresh_confirmed_selection_after_changing_options() {
    let hello = json!({"agentCapabilities":{"promptCapabilities":{"audio":true}}});
    let reply = |id: &str, options: Value| {
        json!({"configOptions":[
            {"category":"model","currentValue":id,"options":options}
        ]})
    };
    let one = json!([{"value":"sample","inputModalities":["audio"]}]);
    assert!(confirms_audio(&reply("sample", one.clone()), &hello, "sample"));
    assert!(!confirms_audio(&reply("backup", one), &hello, "sample"));
    assert!(!confirms_audio(&json!({}), &hello, "sample"));
    let muted = json!({"value":"sample","inputModalities":["text"]});
    assert!(!confirms_audio(&reply("sample", json!([muted])), &hello, "sample"));
    let duplicate = json!([{"value":"sample","inputModalities":["audio"]}, muted]);
    assert!(!confirms_audio(&reply("sample", duplicate), &hello, "sample"));
}
