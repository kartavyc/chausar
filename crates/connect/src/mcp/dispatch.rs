//! Authorization travels with one request to the transport that can send it.

use super::{McpServer, McpTool, email, get};
use chausar_kernel::approval::{self, ApprovalState};
use chausar_kernel::policy::{self, Autonomy, Question, Rule};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Facts, Result};
use rmcp::model::{CallToolRequest, ClientJsonRpcMessage, ClientRequest, RequestId};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, OnceLock};

enum State {
    Waiting,
    Rejected(Error),
    HandedOff(RequestId),
    Stopped,
}

#[derive(Clone)]
pub(super) struct Handoff {
    ctx: Ctx,
    state: Arc<Mutex<State>>,
}

pub(super) struct Pending(Handoff, Option<Arc<OnceLock<Value>>>);

impl Pending {
    pub(super) fn new(ctx: &Ctx, server: &McpServer, tool: &McpTool) -> Self {
        let epoch = server.event_epoch;
        let (workspace, server) = (server.workspace_id.clone(), server.id.clone());
        let (name, definition, effect, access) =
            (tool.tool.clone(), tool.definition.clone(), tool.effect, tool.access_id.clone());
        let facts = Facts { connector: Some("mcp".into()), object_id: access, ..Default::default() };
        // The SDK request is built later. Bind the check to its actual arguments.
        let batch = (tool.name == email::BATCH).then(|| Arc::new(OnceLock::<Value>::new()));
        let wire = batch.clone();
        let author = ctx.clone();
        let ctx = ctx.clone().with_write_check(move |db| {
            let current = get(db, &workspace, &server)?;
            current.ensure_enabled()?;
            current.ensure_chosen(&name)?;
            let Some(selected) = current.tools.iter().find(|t| {
                current.event_epoch == epoch
                    && current.available()
                    && t.tool == name
                    && t.definition == definition
                    && t.effect == effect
                    && t.access_id == facts.object_id
            }) else {
                return Err(Error::not_found("tool", &name));
            };
            let batch = wire.as_ref().map(|args| args.get().ok_or_else(denied)).transpose()?;
            if !matches!(author.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
                if let Some(input) = batch {
                    email::batch::inspect(&author, db, &current, selected, input, &[])?;
                }
                return Ok(());
            }
            let mut authors = author.hands(db)?;
            let approved = if let Some(id) = author.approval() {
                let req = approval::get(db, id)?;
                if req.state != ApprovalState::Approved || req.tool != name {
                    return Err(denied());
                }
                email::check(db, &current, selected, &req.facts)?;
                for agent in req.agents {
                    if !authors.contains(&agent) {
                        authors.push(agent);
                    }
                }
                if let Some(input) = batch {
                    if &req.input != input || req.facts.bound.is_none() {
                        return Err(denied());
                    }
                    let rows = email::batch::inspect(&author, db, &current, selected, input, &authors)?;
                    // Kernel display warnings and additional routing/program rows
                    // are separate from the actual fields and catalogue bindings.
                    if rows.len() > req.facts.shown.len()
                        || rows.iter().zip(&req.facts.shown).any(|(a, b)| {
                            a.label != b.label
                                || a.text != b.text
                                || a.digest != b.digest
                                || a.written != b.written
                        })
                    {
                        return Err(denied());
                    }
                }
                true
            } else if batch.is_some() {
                return Err(denied());
            } else {
                false
            };
            let timezone: String =
                db.query_row("SELECT timezone FROM workspaces WHERE id=?", [&workspace], |r| r.get(0))?;
            let q = Question {
                workspace_id: &workspace,
                agent_id: author.actor.agent_id(),
                workflow_id: author.actor.workflow_id(),
                authors: &authors,
                tool: &name,
                usual: effect,
                effect: if batch.is_some() { Effect::Admin } else { effect },
                facts: &facts,
                autonomy: if approved { Autonomy::Suggest } else { author.autonomy()? },
                timezone: &timezone,
            };
            // An ordinary decision already counted the allowance. An explicit yes still yields to a denial.
            let decision = policy::recheck(db, author.k.now(), &q)?;
            if decision.rule == Rule::Allow || approved && decision.rule == Rule::Ask {
                Ok(())
            } else {
                Err(Error::new(Code::Denied, decision.because))
            }
        });
        Self(Handoff { ctx, state: Arc::new(Mutex::new(State::Waiting)) }, batch)
    }

    pub(super) fn attach(&self, request: &mut CallToolRequest) {
        if let Some(wire) = &self.1 {
            let input = request.params.arguments.clone().map_or(Value::Null, Value::Object);
            if request.params.name != email::BATCH || wire.set(input).is_err() {
                *self.0.state.lock().unwrap_or_else(|p| p.into_inner()) = State::Rejected(denied());
            }
        }
        request.extensions.insert(self.0.clone());
    }

    pub(super) fn rejection(&self) -> Option<Error> {
        let mut state = self.0.state.lock().unwrap_or_else(|p| p.into_inner());
        match &*state {
            State::Rejected(error) => Some(error.clone()),
            State::Waiting => {
                *state = State::Stopped;
                None
            }
            _ => None,
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = self.rejection();
    }
}

/// The request may have waited in the SDK after the receipt and catalogue checks.
pub(super) fn handoff(message: &ClientJsonRpcMessage) -> Option<(Handoff, RequestId)> {
    let ClientJsonRpcMessage::Request(request) = message else { return None };
    let ClientRequest::CallToolRequest(tool) = &request.request else { return None };
    Some((tool.extensions.get::<Handoff>()?.clone(), request.id.clone()))
}

impl Handoff {
    /// A form continues the dispatched request. It must never admit a waiting
    /// request or consume the transport's one opportunity to send it.
    pub(super) fn dispatched(&self) -> Option<(&Ctx, RequestId)> {
        let state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        let State::HandedOff(id) = &*state else { return None };
        Some((&self.ctx, id.clone()))
    }

    pub(super) fn check(&self, id: RequestId) -> Result<()> {
        let mut state = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if !matches!(*state, State::Waiting) {
            return Err(denied());
        }
        let result = if self.ctx.cancel.is_cancelled() {
            Err(Error::new(Code::Cancelled, "Stopped."))
        } else {
            // Includes the caller's current tool scope and any revocation of its approval.
            self.ctx.before_acting()
        };
        *state = match &result {
            Ok(()) => State::HandedOff(id),
            Err(error) => State::Rejected(error.clone()),
        };
        result
    }
}

/// A change to the team's limits retires a session that may still be listing its tools. The call
/// itself has not left, so its receipt must not say that it may have happened: give the refusal
/// that holds now, or else a failure that is safe to repeat.
pub(super) fn before_handoff(ctx: &Ctx, server: &McpServer, tool: &str, error: Error) -> Error {
    let refused = ctx.read(|db| {
        let current = get(db, &server.workspace_id, &server.id)?;
        current.ensure_enabled()?;
        current.ensure_chosen(tool)
    });
    match refused {
        Err(refusal) => refusal,
        Ok(()) if error.code == Code::Unavailable && error.data.is_none() => {
            error.data(json!({ "sent": false }))
        }
        Ok(()) => error,
    }
}

fn denied() -> Error {
    Error::new(Code::Denied, "This piece of work may not use that tool.")
}
