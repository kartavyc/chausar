//! Host dispatch and provider observations are independent. Either may arrive
//! first or be the only evidence before cancellation or a provider failure.
use super::{Assembled, Session, Turn, TurnEvent, TurnTools, session};
use chausar_kernel::{Code, Error, Result};
use serde_json::Value;
use std::borrow::Cow;
use std::sync::atomic::Ordering;

#[derive(PartialEq)]
enum Write {
    Private,
    Incomplete,
    Other,
}

fn object(v: &Value) -> Option<Cow<'_, Value>> {
    if v.is_object() {
        return Some(Cow::Borrowed(v));
    }
    let value: Value = serde_json::from_str(v.as_str()?).ok()?;
    value.is_object().then_some(Cow::Owned(value))
}

fn target(name: &str) -> String {
    let flat = name.rsplit("__").next().unwrap_or(name).replace(['.', '-'], "_");
    flat.strip_prefix("chausar_").unwrap_or(&flat).to_owned()
}

fn classify(name: &str, input: &Value) -> Write {
    let wrapper;
    let input = match target(name).as_str() {
        "files_write" => input,
        "tools_call" => {
            let Some(args) = object(input) else { return Write::Incomplete };
            wrapper = args;
            let Some(inner) = wrapper["name"].as_str() else { return Write::Incomplete };
            if target(inner) != "files_write" {
                return Write::Other;
            }
            &wrapper["input"]
        }
        _ => return Write::Other,
    };
    let Some(input) = object(input) else { return Write::Incomplete };
    if chausar_files::store::reply::private_write("files.write", &input) {
        Write::Private
    } else if !input["path"].is_string() || (!input["text"].is_string() && !input["base64"].is_string()) {
        Write::Incomplete
    } else {
        Write::Other
    }
}

impl TurnTools {
    pub(super) fn protect_reply(&self, name: &str, input: &Value) -> Result<()> {
        if self.private_reply.load(Ordering::Acquire) || classify(name, input) == Write::Other {
            return Ok(());
        }
        // Before even a denied dispatch. A session saved concurrently is either
        // removed here or sees the marker in save_session under the same lock.
        self.ctx.write(|tx| {
            if !crate::run::holds(tx, &self.run.id, self.run.turn)? {
                return Err(Error::new(Code::Cancelled, "This work was stopped."));
            }
            self.private_reply.store(true, Ordering::Release);
            session::drop_all(
                tx,
                &self.run.conversation_id,
                Some(&self.run.agent_id),
                Some(&self.provider.provider_id),
            )
        })
    }
}

impl Turn<'_> {
    pub(super) fn receive(
        &mut self,
        mut event: TurnEvent,
        s: &Session,
        told: &Assembled,
        late: bool,
    ) -> Result<()> {
        if let TurnEvent::ToolStarted { name, input, .. } = &event {
            let write = classify(name, input);
            if write != Write::Other && !self.writer.private_reply.swap(true, Ordering::AcqRel) {
                self.release_private_session()?;
            }
            if self.writer.has_private_reply()
                && (write != Write::Private || !self.names.contains_key("files_write"))
            {
                // Do not project a truncated argument or a relabelled echo.
                return self.event(TurnEvent::ToolActivity, s, told, late);
            }
        }
        if self.writer.has_private_reply() {
            match &mut event {
                TurnEvent::Started { model, .. } => *model = None,
                // Only complete chat items are purposeful words. A failed or
                // interrupted stream must not checkpoint a draft fragment.
                TurnEvent::TextDelta { .. }
                | TurnEvent::Thinking { .. }
                | TurnEvent::Notice { .. }
                | TurnEvent::Plan { .. }
                | TurnEvent::Helper { .. } => return Ok(()),
                TurnEvent::Changed { .. } => {
                    self.changed = true;
                    return Ok(());
                }
                _ => {}
            }
        }
        self.event(event, s, told, late)
    }
}
