//! Optional model review of work that already has deterministic permission.

use crate::{Code, Ctx, Error, NewEvent, Result, Tx, base};
use async_trait::async_trait;
use rusqlite::Connection;
use rusqlite::OptionalExtension;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

pub const KEY: &str = "permissions.automatic_review";
pub const BUDGET_KEY: &str = "permissions.automatic_review_usage";
pub(crate) const TOPIC: &str = "automatic_reviews";
const MAX_REVIEWERS: usize = 3;
const TIMEOUT: Duration = Duration::from_secs(5);
const ALLOWED: &str = "The model review allowed this.";
const ASKED: &str = "The model review asked you to decide.";
const EXHAUSTED: &str = "No review model was available. Please decide.";
const MALFORMED: &str = "The review model did not give a valid decision. Please decide.";
const CHANGED: &str = "The review settings or request changed. Please decide.";
const INVALID_SETTINGS: &str = "The review settings are invalid. Please decide.";

pub(crate) fn asks_owner(reason: &str) -> bool {
    matches!(reason, ASKED | EXHAUSTED | MALFORMED | CHANGED | INVALID_SETTINGS)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reviewer {
    pub provider_id: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewSettings {
    pub reviewers: Vec<Reviewer>,
    pub daily_limit_cents: u32,
    #[serde(skip)]
    revision: i64,
}

impl ReviewSettings {
    fn parse(value: &Value) -> Result<Self> {
        let invalid = || {
            Error::invalid(
                "Choose one to three different review models and a daily spending limit from $0.01 to $10.00.",
            )
        };
        let settings: Self = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
        let identifier = |s: &str| {
            !s.is_empty()
                && s.len() <= 160
                && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._/:".contains(&b))
        };
        if !(1..=MAX_REVIEWERS).contains(&settings.reviewers.len())
            || !(1..=1000).contains(&settings.daily_limit_cents)
            || settings.reviewers.iter().enumerate().any(|(i, r)| {
                !identifier(&r.provider_id) || !identifier(&r.model) || settings.reviewers[..i].contains(r)
            })
        {
            return Err(invalid());
        }
        Ok(settings)
    }
}

pub(crate) fn validate(value: &Value) -> Result<()> {
    if !value.is_null() {
        ReviewSettings::parse(value)?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Config {
    Off,
    Invalid,
    On(ReviewSettings),
}

pub(crate) fn config(db: &Connection) -> Result<Config> {
    Ok(match base::setting(db, KEY)? {
        None | Some(Value::Null) => Config::Off,
        Some(value) => match ReviewSettings::parse(&value) {
            Ok(mut settings) => {
                settings.revision = db.query_row(
                    "SELECT seq FROM events WHERE entity_id=? AND topic='settings' ORDER BY seq DESC LIMIT 1",
                    [KEY],
                    |r| r.get(0),
                ).optional()?.unwrap_or_default();
                Config::On(settings)
            }
            Err(_) => Config::Invalid,
        },
    })
}

pub fn is_current(db: &Connection, settings: &ReviewSettings) -> Result<bool> {
    Ok(config(db)? == Config::On(settings.clone()))
}

/// Keep the maximum cost of a dispatched request even if its response is lost.
pub fn reserve(tx: &Tx, settings: &ReviewSettings, micros: u64) -> Result<bool> {
    let day = tx.now.div_euclid(crate::DAY);
    let used = match base::setting(tx, BUDGET_KEY)? {
        Some(value) => {
            let (stored_day, used): (i64, u64) = serde_json::from_value(value)?;
            if day == stored_day { used } else { 0 }
        }
        None => 0,
    };
    let total = used.saturating_add(micros);
    if total > u64::from(settings.daily_limit_cents) * 10_000 {
        return Ok(false);
    }
    tx.execute(
        "INSERT INTO settings(key,value,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
        rusqlite::params![BUDGET_KEY, json!([day, total]).to_string(), tx.now],
    )?;
    Ok(true)
}

/// A built-in tool opts in explicitly. The review sees only these static kinds and flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    FileWrite,
    FolderCreate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Request {
    work: Work,
    hidden_path: bool,
    version_checked: bool,
    binary: bool,
    attach_to_reply: bool,
}

impl Work {
    pub(crate) fn prepare(self, input: &Value) -> Request {
        Request {
            work: self,
            hidden_path: input["path"]
                .as_str()
                .is_some_and(|p| p.split(['/', '\\']).any(|part| part.starts_with('.') && part != ".")),
            version_checked: input["expect_version"].is_number(),
            binary: input["base64"].is_string(),
            attach_to_reply: input["attach_to_reply"].as_bool().unwrap_or(false),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allow,
    Ask,
    Unavailable,
    Malformed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOutcome {
    Allowed,
    Asked,
    Exhausted,
    Malformed,
    Changed,
    InvalidSettings,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ReviewAudit {
    /// One verdict per attempted slot, in configured order. No provider text or call inputs.
    pub attempts: Vec<Verdict>,
    pub outcome: ReviewOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub configuration_revision: Option<i64>,
}

impl ReviewAudit {
    pub(crate) fn record(&self, tx: &Tx, ws: &str, id: i64) -> Result<()> {
        tx.emit(NewEvent::new(ws, TOPIC, "decided", &id.to_string(), serde_json::to_value(self)?))?;
        Ok(())
    }

    pub(crate) fn reason(&self) -> &'static str {
        match self.outcome {
            ReviewOutcome::Allowed => ALLOWED,
            ReviewOutcome::Asked => ASKED,
            ReviewOutcome::Exhausted => EXHAUSTED,
            ReviewOutcome::Malformed => MALFORMED,
            ReviewOutcome::Changed => CHANGED,
            ReviewOutcome::InvalidSettings => INVALID_SETTINGS,
        }
    }
}

/// The provider gives one isolated decision for an exact configured reviewer.
#[async_trait]
pub trait ReviewModel: Send + Sync {
    async fn decide(
        &self,
        ctx: &Ctx,
        settings: &ReviewSettings,
        reviewer: &Reviewer,
        request: Request,
        cancel: CancellationToken,
    ) -> Verdict;
}

pub struct ReviewService(pub Arc<dyn ReviewModel>);

pub(crate) async fn run(ctx: &Ctx, config: &Config, request: Request) -> Result<ReviewAudit> {
    let mut audit = ReviewAudit {
        attempts: vec![],
        outcome: ReviewOutcome::InvalidSettings,
        configuration_revision: None,
    };
    let Config::On(settings) = config else { return Ok(audit) };
    audit.configuration_revision = Some(settings.revision);
    audit.outcome = ReviewOutcome::Exhausted;
    let service = ctx.k.ext::<ReviewService>();
    for reviewer in &settings.reviewers {
        if ctx.cancel.is_cancelled() {
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        let verdict = if let Some(service) = &service {
            let cancel = ctx.cancel.child_token();
            let result = tokio::select! {
                biased;
                _ = ctx.cancel.cancelled() => return Err(Error::new(Code::Cancelled, "Stopped.")),
                r = tokio::time::timeout(TIMEOUT, service.0.decide(ctx, settings, reviewer, request, cancel.clone())) => r,
            };
            cancel.cancel();
            result.unwrap_or(Verdict::Unavailable)
        } else {
            Verdict::Unavailable
        };
        audit.attempts.push(verdict);
        audit.outcome = match verdict {
            Verdict::Allow => ReviewOutcome::Allowed,
            Verdict::Ask => ReviewOutcome::Asked,
            Verdict::Malformed => ReviewOutcome::Malformed,
            Verdict::Unavailable => continue,
        };
        break;
    }
    Ok(audit)
}

#[cfg(test)]
mod tests;
