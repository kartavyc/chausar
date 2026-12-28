//! What a runtime reports while it works, and what is saved and shown of it.

use super::{Turn, UNSEEN, short};
use crate::agent;
use crate::context::{Assembled, Session};
use crate::conversation::folder_access;
use crate::redact;
use crate::run::{flow, holds, live, routine_report};
use crate::toolbox;
use crate::types::*;
use chausar_kernel::{Code, Error, Result};
use chausar_providers::runtime::TurnEvent;
use serde_json::{Value, json};
use std::path::PathBuf;

pub(super) enum ToolStep {
    Started { call: String, name: String, title: String, input: Value },
    Ended { call: String, ok: bool, output: Value },
    Changed { paths: Vec<PathBuf> },
}

impl Turn<'_> {
    fn name(&self, raw: &str, title: &str) -> (String, String) {
        let flat = flat_name(raw);
        // Runtimes may put the server's name in front: `chausar.objects_query`.
        let bare = flat.strip_prefix("chausar_").unwrap_or(&flat);
        self.names
            .get(bare)
            .or_else(|| self.names.get(&flat))
            .cloned()
            .unwrap_or_else(|| (raw.to_string(), if title.is_empty() { raw.into() } else { title.into() }))
    }
    pub(super) fn event(&mut self, e: TurnEvent, s: &Session, told: &Assembled, late: bool) -> Result<()> {
        if late
            && !matches!(
                e,
                TurnEvent::Started { .. }
                    | TurnEvent::Usage(_)
                    | TurnEvent::ToolStarted { .. }
                    | TurnEvent::UnidentifiedTool { .. }
                    | TurnEvent::ToolActivity
            )
        {
            return Ok(());
        }
        // Even a partial stream rules out a clean, unanswered restore.
        self.reopen = None;
        match e {
            TurnEvent::PrivateInput => crate::own::private_input::show(&self.writer)?,
            TurnEvent::ToolActivity => self.tool_activity = true,
            TurnEvent::UnidentifiedTool { call, acted } => {
                self.tool_activity |= acted;
                self.observe_private_tool(call)?;
            }
            TurnEvent::CodexAccepted(accepted) => {
                self.accepted = true;
                if let Some(origin) = self.codex.take() {
                    crate::run::codex::remember(self.k, &self.run, &self.r.provider_id, origin, accepted)?;
                }
            }
            TurnEvent::Started { session, model } => {
                if session.is_some() {
                    // A new session knows the history it was given and nothing later yet.
                    let seen = if s.id.is_some() { s.seen_upto } else { told.cut };
                    self.k.db().write(|tx| {
                        if self.r.runtime.unattributed_tool_steps()
                            && !crate::run::holds(tx, &self.run.id, self.run.turn)?
                        {
                            return session.as_deref().map_or(Ok(()), |id| {
                                crate::session::leave_from_turn(tx, &self.run, &self.r.provider_id, id)
                            });
                        }
                        self.save_session(tx, told, session.as_deref(), seen, None)
                    })?;
                    self.had = true;
                    self.provider_session = session;
                }
                self.writer.model(model)?;
            }
            TurnEvent::TextDelta { item, text } => self.text_delta(&item, &text)?,
            TurnEvent::Thinking { item, text } => self.writer.delta(&item, &text, true)?,
            TurnEvent::Text { item, text, last } => {
                self.routine_text.remove(&item);
                if !text.trim().is_empty() {
                    if last || self.last_words.is_none() {
                        self.last_words = Some(text.clone());
                    }
                    if !routine_report::applies(&self.run) || !routine_report::no_update(&text) {
                        self.writer.item(&item, Part::Text { text })?;
                    }
                }
            }
            TurnEvent::ToolStarted { call, name, title, input } => {
                if self.private_calls.contains(&call) {
                    return Ok(());
                }
                if chausar_kernel::saved_signins::check_indirect(&name, &input).is_err() {
                    self.observe_private_tool(call)?;
                    return Ok(());
                }
                if !late {
                    self.calls += 1;
                }
                let flat = flat_name(&name);
                let through = matches!(flat.as_str(), "tools_call" | "chausar_tools_call");
                let (name, title, input) = if through {
                    let mut wrapper = toolbox::object_input(input);
                    let Some(inner) = wrapper["name"].as_str() else { return Ok(()) };
                    let (name, title) = self.name(inner, inner);
                    let input = wrapper.get_mut("input").map_or(Value::Null, Value::take);
                    (name, title, input)
                } else {
                    let (name, title) = self.name(&name, &title);
                    (name, title, input)
                };
                if folder_access::is_tool(&name) {
                    self.observe_private_tool(call)?;
                    return Ok(());
                }
                if late {
                    return Ok(());
                }
                let input = toolbox::object_input(input);
                if chausar_kernel::saved_signins::check_indirect(&name, &input).is_err() {
                    self.observe_private_tool(call)?;
                    return Ok(());
                }
                if name == routine_report::TOOL
                    || name == "messages.ask" && crate::own::private_input::sensitive(&input)
                {
                    return Ok(());
                }
                self.tool_step(ToolStep::Started { call, name, title, input })?;
            }
            TurnEvent::Helper { call, report } => {
                use chausar_providers::helper::Status;
                // Do not route helper observations to the tool host. The provider
                // already made its own call. Only update that call's transcript row.
                let key = format!("provider_helper:{call}");
                if self.writer.part(&key).is_none() {
                    self.calls += 1;
                }
                let state = match report.status {
                    Status::Pending | Status::Running => ToolState::Running,
                    Status::Launched | Status::Done => ToolState::Done,
                    Status::Failed => ToolState::Failed,
                    Status::Stopped => ToolState::Interrupted,
                };
                self.writer.item(
                    &key,
                    Part::Tool {
                        call,
                        name: "provider_helper".into(),
                        title: "Provider helper".into(),
                        summary: None,
                        state,
                        input: Some(json!(report)),
                        output: None,
                    },
                )?;
            }
            TurnEvent::ToolOutput { .. } => {}
            TurnEvent::ToolEnded { call, ok, output } => {
                if !self.private_calls.contains(&call) {
                    self.tool_step(ToolStep::Ended { call, ok, output })?;
                }
            }
            TurnEvent::Plan { steps } => {
                self.k.db().write(|tx| {
                    if !holds(tx, &self.run.id, self.run.turn)? {
                        return Err(Error::new(Code::Cancelled, "This work was stopped."));
                    }
                    flow::set_json(tx, &self.run.id, "plan", &steps)
                })?;
                self.writer.item("plan", Part::Plan { steps })?;
            }
            TurnEvent::Changed { paths } => {
                self.changed = true;
                self.tool_step(ToolStep::Changed { paths })?;
            }
            TurnEvent::Usage(u) => self.usage = u,
            TurnEvent::Notice { text } => self.writer.add(None, Part::Note { text })?,
        }
        Ok(())
    }

    fn text_delta(&mut self, item: &str, text: &str) -> Result<()> {
        if routine_report::applies(&self.run) {
            let pending = self.routine_text.entry(item.into()).or_insert_with(|| Some(String::new()));
            if let Some(prefix) = pending {
                prefix.push_str(text);
                if routine_report::possible_marker(prefix) {
                    return Ok(());
                }
                return self.writer.delta(item, &pending.take().unwrap_or_default(), false);
            }
        }
        self.writer.delta(item, text, false)
    }

    fn tool_step(&mut self, step: ToolStep) -> Result<()> {
        if let Some(pending) = &mut self.pending_tool_steps {
            pending.push(step);
            return Ok(());
        }
        self.write_tool_step(step)
    }

    pub(super) fn finish_tool_steps(&mut self) -> Result<()> {
        let Some(pending) = self.pending_tool_steps.take() else { return Ok(()) };
        // On ACP, a provider's ID, title and kind cannot tie an observation to a host call.
        // Once the tool lease has ended, a private host receipt makes the whole set ambiguous.
        // The host records its own calls separately and ties each receipt to the actual dispatch.
        if !pending.is_empty() && !self.k.db().read(|db| self.private_project(db))? {
            for step in pending {
                self.write_tool_step(step)?;
            }
        }
        Ok(())
    }

    fn write_tool_step(&self, step: ToolStep) -> Result<()> {
        match step {
            ToolStep::Started { call, name, title, input } => {
                self.k.db().write(|tx| {
                    if !holds(tx, &self.run.id, self.run.turn)? {
                        return Err(Error::new(Code::Cancelled, "This work was stopped."));
                    }
                    live::signal(self.k, &self.run, Some(title.clone()));
                    Ok(())
                })?;
                if !UNSEEN.contains(&name.as_str()) {
                    let key = toolbox::call_key(&name, &input);
                    let part = Part::Tool {
                        call: call.clone(),
                        name,
                        title,
                        summary: None,
                        state: ToolState::Running,
                        input: Some(short(&redact::value(&input))),
                        output: None,
                    };
                    self.writer.step(&call, &key, part)?;
                }
            }
            ToolStep::Ended { call, ok, output } => {
                if let Some(Part::Tool { name, title, summary, input, .. }) = self.writer.part(&call) {
                    let text = output.to_string();
                    let waiting =
                        text.contains("waiting_for_owner") || text.contains("waiting_for_connection");
                    let state = match (ok, waiting) {
                        (true, true) => ToolState::Waiting,
                        (true, false) => ToolState::Done,
                        (false, _) => ToolState::Failed,
                    };
                    self.writer.item(
                        &call,
                        Part::Tool {
                            call: call.clone(),
                            name,
                            title,
                            summary,
                            state,
                            input,
                            output: Some(short(&redact::value(&output))),
                        },
                    )?;
                }
            }
            ToolStep::Changed { paths } => {
                let root = agent::files_root(self.k.home(), &self.run.workspace_id)?;
                let names: Vec<String> = paths
                    .iter()
                    .map(|p| p.strip_prefix(&root).unwrap_or(p).to_string_lossy().into_owned())
                    .collect();
                let part = Part::Tool {
                    call: "changed".into(),
                    name: "files.changed".into(),
                    title: "Changed files".into(),
                    summary: None,
                    state: ToolState::Done,
                    input: None,
                    output: Some(json!(names)),
                };
                self.writer.add(None, part)?;
            }
        }
        Ok(())
    }

    fn observe_private_tool(&mut self, call: String) -> Result<()> {
        let first = self.private_calls.is_empty();
        self.private_calls.insert(call);
        if first {
            self.release_private_session()?;
        }
        Ok(())
    }

    pub(super) fn release_private_session(&self) -> Result<()> {
        self.k.db().write(|tx| {
            crate::session::release_private(
                tx,
                &self.run,
                &self.r.provider_id,
                self.provider_session.as_deref(),
            )
        })
    }
}

fn flat_name(name: &str) -> String {
    name.rsplit("__").next().unwrap_or(name).replace(['.', '-'], "_")
}
