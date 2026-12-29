use super::CORE;
use crate::only::{fits, within};
use crate::run::{self, Run};
use chausar_kernel::{Code, Ctx, Error, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::sync::Arc;

pub(crate) const REVOKED: &str = "This piece of work may not use that tool.";

pub(crate) fn unrestricted(tools: &[String]) -> bool {
    tools.is_empty() || tools.iter().any(|tool| tool == "*")
}

pub(crate) fn profile_allows(tools: &[String], name: &str) -> bool {
    // These dispatch other operations. A single named tool cannot grant a whole browser sequence.
    let name = if matches!(name, "browser.run_steps" | "browser.replay") { "browser.*" } else { name };
    CORE.contains(&name) || tools.is_empty() || tools.iter().any(|pattern| fits(pattern, name))
}

pub(crate) fn saved_tools(db: &Connection, agent: &str, workspace: &str) -> Result<Vec<String>> {
    let tools = db
        .prepare_cached(
            "SELECT profile->'$.tools' FROM agents WHERE id=? AND workspace_id=? AND state<>'archived'",
        )?
        .query_row(params![agent, workspace], |row| row.get::<_, Option<String>>(0))
        .optional()?
        .ok_or_else(stopped)?;
    // Older profiles may omit the list. A malformed saved list must not grant everything.
    tools.map_or_else(|| Ok(Vec::new()), |tools| Ok(serde_json::from_str(&tools)?))
}

pub(crate) fn native_tools(db: &Connection, run: &Run) -> Result<bool> {
    // Programs can execute their own tools without consulting the host. A bounded
    // run uses only mediated tools, even on an unrestricted agent or a backup.
    Ok(run.tools.is_none()
        && !run::flow::tools::bounded(db, &run.id)?
        && unrestricted(&saved_tools(db, &run.agent_id, &run.workspace_id)?))
}

pub(super) struct Scope {
    run: String,
    agent: String,
    workspace: String,
    turn: u32,
    read_only: bool,
    initial: Vec<String>,
    pub(super) only: Option<Vec<String>>,
}

impl Scope {
    pub(super) fn new(run: &Run, initial: Vec<String>, read_only: bool) -> Self {
        Self {
            run: run.id.clone(),
            agent: run.agent_id.clone(),
            workspace: run.workspace_id.clone(),
            turn: run.turn,
            read_only,
            initial,
            only: run.tools.clone(),
        }
    }

    pub(super) fn current(&self, db: &Connection) -> Result<Vec<String>> {
        let live = if self.read_only {
            super::review_holds(db, &self.run, self.turn)?
        } else {
            run::holds(db, &self.run, self.turn)?
        };
        if !live {
            return Err(stopped());
        }
        saved_tools(db, &self.agent, &self.workspace)
    }

    pub(super) fn allows_profile(&self, saved: &[String], name: &str) -> bool {
        profile_allows(&self.initial, name) && profile_allows(saved, name)
    }

    pub(super) fn allows_run(&self, db: &Connection, name: &str) -> Result<bool> {
        match name {
            "browser.run_steps" | "browser.replay" => {
                Ok(!self.read_only && within(self.only.as_deref(), "browser.*"))
            }
            "runs.plan" if self.only.as_ref().is_some_and(|tools| !tools.is_empty()) => {
                Ok(within(self.only.as_deref(), name) || crate::plan::closed(db, &self.agent, &self.run)?)
            }
            _ => Ok(within(self.only.as_deref(), name)),
        }
    }

    pub(super) fn check(&self, db: &Connection, name: &str) -> Result<()> {
        self.check_profile(db, name)?;
        if self.allows_run(db, name)? { Ok(()) } else { Err(Error::new(Code::Denied, REVOKED)) }
    }

    pub(super) fn check_profile(&self, db: &Connection, name: &str) -> Result<()> {
        if self.allows_profile(&self.current(db)?, name) {
            Ok(())
        } else {
            Err(Error::new(Code::Denied, REVOKED))
        }
    }

    pub(super) fn guarded(self: &Arc<Self>, ctx: &Ctx, name: &str) -> Ctx {
        let (scope, name) = (self.clone(), name.to_string());
        ctx.clone().with_write_check(move |db| scope.check_profile(db, &name))
    }

    pub(super) fn check_native(&self, db: &Connection) -> Result<()> {
        if !self.read_only
            && self.only.is_none()
            && !run::flow::tools::bounded(db, &self.run)?
            && unrestricted(&self.initial)
            && unrestricted(&self.current(db)?)
        {
            Ok(())
        } else {
            Err(Error::new(Code::Denied, REVOKED))
        }
    }

    pub(super) fn initially_named(&self, name: &str) -> bool {
        self.initial.iter().any(|tool| tool == name)
    }
}

fn stopped() -> Error {
    Error::new(Code::Cancelled, "This work was stopped.")
}
