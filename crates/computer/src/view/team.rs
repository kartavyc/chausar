//! A paired owner looking at a window for a team task. The device is still
//! the only recipient. Naming an agent grants it no access to the picture,
//! the app or the computer. Task details live only as long as the request.
use super::*;
use std::time::Instant;

#[derive(Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct WindowTask {
    agent_id: String,
    seconds: u32,
    purpose: String,
}

#[derive(Clone, Serialize, JsonSchema)]
pub(super) struct ReviewedTask {
    task: WindowTask,
    name: String,
    revision: String,
}

pub(super) struct Bound {
    id: String,
    began: Instant,
    review: ReviewedTask,
}

impl WindowTask {
    pub(super) async fn resolve(self, c: &Ctx) -> Result<ReviewedTask> {
        if !matches!(self.seconds, 30 | 60)
            || self.purpose.trim().is_empty()
            || self.purpose.chars().count() > 180
            || self.purpose.chars().any(char::is_control)
        {
            return Err(Error::invalid("Describe the task in one short line and choose 30 or 60 seconds."));
        }
        let agent = c.call("agents.get", json!({"id": self.agent_id})).await?;
        if agent["id"] != self.agent_id
            || agent["workspace_id"] != c.workspace()?
            || agent["state"] != "active"
            || agent["hidden"] != false
        {
            return Err(changed());
        }
        let name = agent["name"].as_str().ok_or_else(changed)?.to_owned();
        let revision = agent["copy_revision"].as_str().ok_or_else(changed)?.to_owned();
        Ok(ReviewedTask { task: self, name, revision })
    }
}

pub(super) fn bind(k: &Kernel, id: &str, review: Option<ReviewedTask>) -> Result<()> {
    *display(k)?.task.lock().map_err(|_| changed())? =
        review.map(|review| Bound { id: id.into(), began: Instant::now(), review });
    Ok(())
}

impl Session {
    pub(super) fn task(&self, k: &Kernel) -> Result<Option<ReviewedTask>> {
        if !self.id.starts_with("review_") {
            return Ok(None);
        }
        let screen = display(k)?;
        let slot = screen.task.lock().map_err(|_| changed())?;
        let bound = slot.as_ref().filter(|b| b.id == self.id).ok_or_else(changed)?;
        Ok(Some(bound.review.clone()))
    }

    // No renewal on approval, collection or a wall-clock adjustment. Losing
    // the binding (including a crash or lock) must never mean a regular view.
    pub(super) fn remaining(&self, k: &Kernel) -> Result<i64> {
        let left = self.deadline() - k.now();
        if !self.id.starts_with("review_") {
            return Ok(left);
        }
        let screen = display(k)?;
        let slot = screen.task.lock().map_err(|_| changed())?;
        let Some(b) = slot.as_ref().filter(|b| b.id == self.id) else { return Ok(0) };
        let limit = i64::from(b.review.task.seconds) * 1000;
        Ok(left.min(limit - (k.now() - self.created).max(b.began.elapsed().as_millis() as i64)))
    }

    pub(super) fn confirm(&self, k: &Kernel, task: Option<&WindowTask>) -> Result<()> {
        if self.task(k)?.as_ref().map(|r| &r.task) != task {
            return Err(changed());
        }
        Ok(())
    }
}

// Validate before approval and delivery. The writer still checks the exact
// request, audience and turn after the asynchronous lookup.
pub(super) async fn verify(c: &Ctx, request: &ViewTurn, state: ViewState) -> Result<()> {
    if !request.id.starts_with("review_") {
        return Ok(());
    }
    let old = c.read(|db| check(c, db, request, state)?.task(&c.k))?.ok_or_else(changed)?;
    let fresh = old.task.resolve(c).await?;
    if old.revision != fresh.revision || old.name != fresh.name {
        return Err(changed());
    }
    Ok(())
}

pub(super) struct Ended {
    ws: String,
    device: String,
    grant: String,
    at: i64,
    reason: String,
}

pub(super) fn remember(k: &Kernel, s: &Session, reason: &str) -> Result<()> {
    *display(k)?.last.lock().map_err(|_| changed())? = Some(Ended {
        ws: s.ws.clone(),
        device: s.device.clone(),
        grant: s.grant.clone(),
        at: k.now(),
        reason: reason.into(),
    });
    Ok(())
}

pub(crate) fn last(c: &Ctx) -> Result<Option<String>> {
    let Some(ws) = c.workspace_opt() else { return Ok(None) };
    c.read(|db| {
        let screen = display(&c.k)?;
        let slot = screen.last.lock().map_err(|_| changed())?;
        let Some(last) = slot.as_ref() else { return Ok(None) };
        if last.ws != ws || !(0..MINUTE).contains(&(c.k.now() - last.at)) {
            return Ok(None);
        }
        if c.is_host_owner()
            || (viewer(c).ok() == Some(last.device.as_str())
                && device(&c.k, db, &last.device)?.is_some_and(|d| d.grant == last.grant))
        {
            return Ok(Some(last.reason.clone()));
        }
        Ok(None)
    })
}
