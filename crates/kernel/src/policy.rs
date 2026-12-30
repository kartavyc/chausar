//! Standing permission. Every call by an agent or workflow is decided here, in code, before it runs.
//!
//! A matching `deny` wins. An old MCP tool grant needs fresh review after its access ID changes.
//! Otherwise an `allow` within its limits wins unless an `ask` has equal or greater specificity
//! or takes priority by origin. Without either, the autonomy level of the agent or workspace applies.
//! `deny` and `ask` match when anyone the call reaches is named; `allow` only when
//! everyone is. No `allow` covers `Admin`, and one covers `Delete` only by naming it. Reading passes
//! unless a rule here names it. Limits are counted in the same transaction that records the decision, so parallel
//! calls cannot overspend a mandate.

use crate::clock::{DAY, Ms};
use crate::db::{Tx, enum_col, enum_str, json_col, new_id};
use crate::error::{Error, Result};
use crate::event::NewEvent;
use crate::money::Money;
use crate::op::{Effect, Facts};
use chrono::{TimeZone, Timelike};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub(crate) mod agent_email;
pub(crate) mod defaults;
pub mod spending;
pub use agent_email::{AgentEmailAccess, AgentEmailGrant};

/// The agent module checks the original owner chat and the tools it may still use.
/// The last argument permits a waiting turn while its owner reviews the proposal.
pub struct ReplyLibraryAccess(pub fn(&crate::Ctx, &rusqlite::Connection, bool) -> Result<()>);
pub const PROPOSE_REPLY: &str = "inbox.propose_reply_change";

pub(crate) const NO_PERMISSION: &str = "No standing permission covers this yet.";

/// How far an agent may go without being asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Autonomy {
    /// Looks and recommends; changes nothing.
    Suggest,
    /// Does the work inside Chausar; asks before anything leaves it.
    #[default]
    Prepare,
    /// Also acts outside where a rule allows it.
    WithinLimits,
    /// Runs the agreed mandate; asks only for spending, deletion and new permissions.
    Autonomous,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Allow,
    Ask,
    Deny,
}

/// Which calls a rule is about. Empty lists match everything, so an unknown name is refused: a
/// misspelt `recipients` would otherwise cover everyone.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Scope {
    /// Operation or tool names; `gmail.*` matches a whole area.
    pub tools: Vec<String>,
    pub effects: Vec<Effect>,
    pub agent_ids: Vec<String>,
    pub workflow_ids: Vec<String>,
    pub connectors: Vec<String>,
    /// Exact recipients, or `@example.com` for a domain.
    pub recipients: Vec<String>,
    pub object_ids: Vec<String>,
}

/// What an `allow` may reach. An unknown name is refused: a misspelt limit would be no limit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    /// Largest single amount.
    pub max_each: Option<Money>,
    /// Largest total per rolling day.
    pub max_per_day: Option<Money>,
    /// Largest total in any 30 days, so nothing doubles up at the turn of a month.
    pub max_per_month: Option<Money>,
    pub count_per_day: Option<u32>,
    /// Local hours it may act in, `[9, 20]` meaning 09:00 to 19:59.
    pub hours: Option<(u32, u32)>,
    pub expires_at: Option<Ms>,
}

impl Limits {
    /// Whether it limits money. Spending is never allowed without such a limit.
    pub fn on_money(&self) -> bool {
        self.max_each.is_some() || self.max_per_day.is_some() || self.max_per_month.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Policy {
    pub id: String,
    pub workspace_id: String,
    /// The permission in the owner's words.
    pub title: String,
    pub rule: Rule,
    pub scope: Scope,
    pub limits: Limits,
    pub enabled: bool,
    /// Who created it: the owner, or a playbook the owner activated.
    pub origin: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PolicyInput {
    pub title: String,
    pub rule: Rule,
    #[serde(default)]
    pub scope: Scope,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default = "yes")]
    pub enabled: bool,
}
fn yes() -> bool {
    true
}

/// One call, as policy sees it.
pub struct Question<'a> {
    pub workspace_id: &'a str,
    pub agent_id: Option<&'a str>,
    pub workflow_id: Option<&'a str>,
    /// Every agent whose work this is (`Ctx::hands`): rules about any of them hold.
    pub authors: &'a [String],
    pub tool: &'a str,
    /// What the tool does as a rule, by its own declaration.
    pub usual: Effect,
    /// What this call does, which its input may raise: a web call that carries data out sends.
    pub effect: Effect,
    pub facts: &'a Facts,
    pub autonomy: Autonomy,
    pub timezone: &'a str,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Decision {
    pub rule: Rule,
    pub policy_id: Option<String>,
    /// Why, for the owner and the audit log.
    pub because: String,
}

pub(crate) fn matches_tool(pattern: &str, tool: &str) -> bool {
    pattern == "*"
        || pattern == tool
        || pattern
            .strip_suffix(".*")
            .is_some_and(|p| tool.strip_prefix(p).is_some_and(|r| r.starts_with('.')))
}
/// One way to write an address, the kernel's (`address::key_in`): the same person matches however
/// they were typed. What it cannot read, such as `@example.com`, is compared in lower case.
fn plain_address(a: &str, calling_code: Option<&str>) -> String {
    if let Ok(k) = crate::address::key_in(a, calling_code) {
        return k;
    }
    let a = a.trim();
    let a = a.rsplit_once('<').and_then(|(_, r)| r.split_once('>')).map_or(a, |(inside, _)| inside);
    let a = a.trim().to_lowercase();
    let digits: String = a.chars().filter(char::is_ascii_digit).collect();
    let phone = digits.len() >= 6 && a.chars().all(|c| c.is_ascii_digit() || " +-().".contains(c));
    if phone { digits } else { a }
}
fn matches_recipient(pattern: &str, who: &str, calling_code: Option<&str>) -> bool {
    let (p, w) = (plain_address(pattern, calling_code), plain_address(who, calling_code));
    p == w || (p.starts_with('@') && w.ends_with(&p))
}
impl Policy {
    /// Limits on what any rule can be about, however widely it is written.
    fn may_judge(&self, q: &Question) -> bool {
        let s = &self.scope;
        match (self.rule, q.effect) {
            // Nothing standing covers changing what may be done: that would be a key to every other.
            (Rule::Allow, Effect::Admin) => false,
            // Deleting is covered only when the rule says so, not by "everything in this area".
            (Rule::Allow, Effect::Delete) => {
                s.effects.contains(&Effect::Delete)
                    || q.usual == Effect::Delete && s.tools.iter().any(|t| t == q.tool)
            }
            // Whoever allowed a tool by name agreed to what it usually does. A call of it that sends,
            // publishes or spends although the tool as a rule does not is covered only by a rule that
            // says so; for spending, a limit in money says it (safety review seven, finding 68).
            (Rule::Allow, e) if e > q.usual && e > Effect::Act => {
                s.effects.contains(&e) || e == Effect::Spend && self.limits.on_money()
            }
            // "Ask first" means before doing something. Reading is questioned only by name.
            (Rule::Ask, Effect::Read | Effect::Fetch) => {
                s.effects.contains(&q.effect) || !s.connectors.is_empty() || s.tools.iter().any(|t| t != "*")
            }
            _ => true,
        }
    }
    fn covers(&self, q: &Question, calling_code: Option<&str>) -> bool {
        self.covers_call(q, calling_code)
            && self.scope.covers_objects(q.facts, self.rule)
            && (self.rule != Rule::Allow || !agent_email::is_scoped(self) || agent_email::matches(self, q))
    }
    fn covers_call(&self, q: &Question, calling_code: Option<&str>) -> bool {
        self.scope.matches_call(q)
            && self.scope.is_for(q, self.rule)
            && self.scope.reaches(q, self.rule, calling_code)
    }
    /// The reviewed MCP grant names one tool and its access ID. A replacement can reuse the tool
    /// name, so keep the other scope checks and require a fresh decision when the ID no longer fits.
    fn stale_mcp_grant(&self, q: &Question, calling_code: Option<&str>) -> bool {
        let s = &self.scope;
        self.rule == Rule::Allow
            && !agent_email::is_scoped(self)
            && matches!(s.tools.as_slice(), [tool] if tool == q.tool)
            && !s.object_ids.is_empty()
            && s.object_ids
                .iter()
                .all(|id| id.strip_prefix("access_").is_some_and(|suffix| !suffix.is_empty()))
            && q.facts.object_id.as_ref().is_none_or(|id| !s.object_ids.contains(id))
            && self.covers_call(q, calling_code)
            && self.may_judge(q)
    }
    /// Owner review still takes priority over a playbook's allow. An email permission from agent
    /// settings yields to any ask.
    fn takes_priority_over(&self, allow: &Policy, tool: &str) -> bool {
        agent_email::is_scoped(self)
            || agent_email::is_scoped(allow)
            || self.scope.specificity(tool) >= allow.scope.specificity(tool)
            || (self.origin == "owner" && allow.origin != "owner")
    }
}
impl Scope {
    /// Keep destination specificity first. For the same destination, a named tool is narrower
    /// than a tool group, a connector-wide rule or a rule for an effect.
    fn specificity(&self, tool: &str) -> (u8, u8) {
        let destination =
            if !self.object_ids.is_empty() || self.recipients.iter().any(|r| !r.trim().starts_with('@')) {
                2
            } else {
                u8::from(!self.recipients.is_empty())
            };
        let action = if self.tools.iter().any(|p| p == tool) {
            4
        } else if self.tools.iter().any(|p| p != "*" && matches_tool(p, tool)) {
            3
        } else if !self.connectors.is_empty() {
            2
        } else {
            u8::from(!self.effects.is_empty())
        };
        (destination, action)
    }
    /// Permission needs everyone to be named; a refusal or a question needs only one. `calling_code`
    /// is the workspace's own, for numbers written as they are dialled at home.
    fn reaches(&self, q: &Question, rule: Rule, calling_code: Option<&str>) -> bool {
        if self.recipients.is_empty() {
            return true;
        }
        let named = |who: &str| self.recipients.iter().any(|p| matches_recipient(p, who, calling_code));
        let mut all = q.facts.everyone().peekable();
        match rule {
            Rule::Allow => all.peek().is_some() && all.all(named),
            Rule::Ask | Rule::Deny => all.any(named),
        }
    }
    /// Whose calls it is about. A refusal or a question about one of the agents that had a hand in the
    /// work holds for it. Permission for one of them, or for the workflow, does not lend the others
    /// more than they have, so it counts only when it is for everyone or names every one of them.
    fn is_for(&self, q: &Question, rule: Rule) -> bool {
        let opt = |list: &[String], v: Option<&str>| {
            list.is_empty() || v.is_some_and(|v| list.iter().any(|x| x == v))
        };
        let named = |a: &String| self.agent_ids.contains(a);
        let agents = match (q.authors, rule) {
            ([], _) => opt(&self.agent_ids, q.agent_id),
            (all, Rule::Allow) => {
                (self.agent_ids.is_empty() && self.workflow_ids.is_empty()) || all.iter().all(named)
            }
            (all, _) => self.agent_ids.is_empty() || all.iter().any(named),
        };
        agents && opt(&self.workflow_ids, q.workflow_id)
    }
    /// What it is about, apart from who calls and who it goes to.
    fn matches(&self, q: &Question, rule: Rule) -> bool {
        self.matches_call(q) && self.covers_objects(q.facts, rule)
    }

    fn matches_call(&self, q: &Question) -> bool {
        (self.tools.is_empty() || self.tools.iter().any(|p| matches_tool(p, q.tool)))
            && (self.effects.is_empty() || self.effects.contains(&q.effect))
            && (self.connectors.is_empty()
                || q.facts.connector.as_ref().is_some_and(|c| self.connectors.contains(c)))
    }

    fn covers_objects(&self, facts: &Facts, rule: Rule) -> bool {
        if self.object_ids.is_empty() {
            return true;
        }
        let mut objects = facts.object_id.iter().chain(&facts.object_ids).peekable();
        let named = |id: &String| self.object_ids.contains(id);
        match rule {
            Rule::Allow => objects.peek().is_some() && objects.all(named),
            Rule::Ask | Rule::Deny => objects.any(named),
        }
    }
}

/// What the autonomy level alone says.
pub fn by_level(level: Autonomy, effect: Effect) -> Rule {
    use {Autonomy::*, Effect::*};
    match (effect, level) {
        (Read | Fetch, _) => Rule::Allow,
        (Write | Act, Suggest) => Rule::Ask,
        (Write | Act, _) => Rule::Allow,
        (Send | Publish, Autonomous) => Rule::Allow,
        (Send | Publish | Delete | Spend | Admin, _) => Rule::Ask,
    }
}

fn load(r: &rusqlite::Row) -> rusqlite::Result<Policy> {
    Ok(Policy {
        id: r.get("id")?,
        workspace_id: r.get("workspace_id")?,
        title: r.get("title")?,
        rule: enum_col(r, "rule")?,
        scope: json_col(r, "scope")?,
        limits: json_col(r, "limits")?,
        enabled: r.get("enabled")?,
        origin: r.get("origin")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn list(c: &rusqlite::Connection, ws: &str) -> Result<Vec<Policy>> {
    let mut q = c.prepare_cached("SELECT * FROM policies WHERE workspace_id=? ORDER BY created_at")?;
    Ok(q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?)
}
pub fn get(c: &rusqlite::Connection, id: &str) -> Result<Policy> {
    c.query_row("SELECT * FROM policies WHERE id=?", [id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("permission", id))
}
/// What a rule does, in words made from the rule itself: its title is whatever its author wrote.
pub fn describe(rule: Rule, s: &Scope, l: &Limits) -> String {
    let verb = match rule {
        Rule::Allow => "Allow without asking",
        Rule::Ask => "Always ask first",
        Rule::Deny => "Never allow",
    };
    let kinds = |e: &Effect| match e {
        Effect::Read => "reading",
        Effect::Fetch => "looking things up outside",
        Effect::Write => "changing records",
        Effect::Act => "acting in apps and files",
        Effect::Delete => "deleting",
        Effect::Send => "sending",
        Effect::Publish => "publishing",
        Effect::Spend => "spending",
        Effect::Admin => "changing what Chausar may do",
    };
    let mut what: Vec<String> = s.effects.iter().map(|e| kinds(e).to_string()).collect();
    if s.tools.iter().any(|t| t == "*") || (s.tools.is_empty() && what.is_empty()) {
        what.insert(0, "every tool".into());
    } else if !s.tools.is_empty() {
        let tools = s.tools.join(", ");
        what = vec![if what.is_empty() { tools } else { format!("{} with {tools}", what.join(", ")) }];
    }
    let mut parts = vec![what.join(", ")];
    let mut add = |yes: bool, text: String| {
        if yes {
            parts.push(text);
        }
    };
    add(!s.recipients.is_empty(), format!("to {}", s.recipients.join(", ")));
    add(!s.connectors.is_empty(), format!("through {}", s.connectors.join(", ")));
    add(!s.object_ids.is_empty(), format!("only for {} chosen records", s.object_ids.len()));
    let who = s.agent_ids.len() + s.workflow_ids.len();
    add(who == 0, "for every agent and workflow".into());
    add(who > 0, format!("for {who} chosen agents or workflows"));
    let money = |m: &Option<Money>| m.as_ref().map(Money::display).unwrap_or_default();
    add(l.max_each.is_some(), format!("up to {} each time", money(&l.max_each)));
    add(l.max_per_day.is_some(), format!("up to {} a day", money(&l.max_per_day)));
    add(l.max_per_month.is_some(), format!("up to {} in 30 days", money(&l.max_per_month)));
    add(l.count_per_day.is_some(), format!("at most {} a day", l.count_per_day.unwrap_or_default()));
    if let Some((a, b)) = l.hours {
        add(true, format!("from {a}:00 to {b}:00"));
    }
    add(rule == Rule::Allow && l.expires_at.is_none(), "with no end date".into());
    format!("{verb}: {}", parts.join("; "))
}

/// A rule in full, one line for each thing `decide` matches on, every name spelt out: what is read
/// before a yes to it (`permissions.save`, `permissions.remove`). Nothing is matched that is not here.
pub fn in_full(
    k: &crate::Kernel,
    c: &rusqlite::Connection,
    ws: &str,
    rule: Rule,
    s: &Scope,
    l: &Limits,
) -> Vec<crate::shown::Shown> {
    use crate::shown::Shown;
    let name = |id: &str| -> String {
        k.stamp(c, ws, id)
            .ok()
            .flatten()
            .and_then(|s| s.name)
            .map_or_else(|| id.to_string(), |n| format!("{n} ({id})"))
    };
    let tool = |t: &str| -> String {
        if t == "*" {
            return "every tool".into();
        }
        match k.ops().get(t) {
            Some(o) => format!("{} ({t})", o.spec.title),
            None if t.ends_with(".*") => format!("everything in {}", t.trim_end_matches(".*")),
            None => t.to_string(),
        }
    };
    let list = |v: Vec<String>, none: &str| if v.is_empty() { none.to_string() } else { v.join("\n") };
    let money = |m: &Option<Money>| m.as_ref().map(Money::display);
    let mut out = vec![
        Shown::new(
            "Rule",
            match rule {
                Rule::Allow => "Allow without asking",
                Rule::Ask => "Always ask first",
                Rule::Deny => "Never allow",
            },
        ),
        Shown::new("Tools", list(s.tools.iter().map(|t| tool(t)).collect(), "every tool")),
    ];
    if !s.effects.is_empty() {
        out.push(Shown::new(
            "Only when it",
            s.effects
                .iter()
                .map(|e| crate::db::enum_str(e).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(", "),
        ));
    }
    if rule == Rule::Allow {
        // What `may_judge` leaves out: the reader would otherwise take the tools' names for the whole.
        let named = |e: &Effect| s.effects.contains(e) || *e == Effect::Spend && l.on_money();
        let beyond = ![Effect::Send, Effect::Publish, Effect::Spend].iter().all(named);
        let always = |t: &String| k.ops().get(t).is_some_and(|o| o.spec.effect > Effect::Act);
        if beyond && !(s.effects.is_empty() && !s.tools.is_empty() && s.tools.iter().all(always)) {
            out.push(Shown::new(
                "Still asks",
                "when a tool would send, publish, spend or delete although it usually does not and this rule does not name it",
            ));
        }
    }
    if rule == Rule::Allow && (l.on_money() || s.effects.contains(&Effect::Spend)) {
        out.push(Shown::new("Still asks", "about every payment on a web page, whatever this rule says"));
    }
    let who: Vec<String> = s.agent_ids.iter().chain(&s.workflow_ids).map(|id| name(id)).collect();
    out.push(Shown::new("For", list(who, "every agent and workflow")));
    out.push(Shown::new("To", list(s.recipients.clone(), "anyone")));
    out.push(Shown::new("Through", list(s.connectors.clone(), "any account")));
    out.push(Shown::new("About", list(s.object_ids.iter().map(|id| name(id)).collect(), "anything")));
    let mut limits = vec![];
    if let Some(m) = money(&l.max_each) {
        limits.push(format!("up to {m} each time"));
    }
    if let Some(m) = money(&l.max_per_day) {
        limits.push(format!("up to {m} a day"));
    }
    if let Some(m) = money(&l.max_per_month) {
        limits.push(format!("up to {m} in 30 days"));
    }
    if let Some(n) = l.count_per_day {
        limits.push(format!("at most {n} a day"));
    }
    if let Some((a, b)) = l.hours {
        limits.push(format!("from {a}:00 to {b}:00"));
    }
    limits.push(match l.expires_at {
        Some(at) => format!(
            "until {}",
            chrono::Utc
                .timestamp_millis_opt(at)
                .single()
                .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string())
                .unwrap_or_default()
        ),
        None => "with no end date".into(),
    });
    out.push(Shown::new("Limits", limits.join("\n")));
    out
}

pub fn save(tx: &Tx, ws: &str, id: Option<&str>, p: PolicyInput, origin: &str) -> Result<Policy> {
    if let Some(id) = id
        && let Ok(old) = get(tx, id)
    {
        if old.workspace_id != ws {
            return Err(Error::not_found("permission", id));
        }
        if agent_email::is_scoped(&old) {
            return Err(Error::conflict("Remove this email permission before replacing it."));
        }
    }
    if p.title.trim().is_empty() {
        return Err(Error::invalid("Give the permission a name."));
    }
    if p.rule == Rule::Allow && p.scope == Scope::default() {
        return Err(Error::invalid("Say what this permission covers."));
    }
    if p.rule == Rule::Allow && p.scope.effects.contains(&Effect::Admin) {
        return Err(Error::invalid(
            "Changing what Chausar may do always needs you, so it cannot be allowed in advance.",
        ));
    }
    if p.limits.hours.is_some_and(|(a, b)| a > 23 || b > 24 || a == b) {
        return Err(Error::invalid("Choose a start and end hour between 0 and 24."));
    }
    let kind = if id.is_some() { "updated" } else { "created" };
    let id = id.map_or_else(|| new_id("pol"), str::to_string);
    tx.execute(
        "INSERT INTO policies(id,workspace_id,title,rule,scope,limits,enabled,origin,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?9)
         ON CONFLICT(id) DO UPDATE SET title=?3, rule=?4, scope=?5, limits=?6, enabled=?7, updated_at=?9 WHERE workspace_id=?2",
        params![id, ws, p.title.trim(), enum_str(&p.rule)?, serde_json::to_string(&p.scope)?, serde_json::to_string(&p.limits)?, p.enabled, origin, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "policies", kind, &id, serde_json::json!({})))?;
    get(tx, &id)
}

/// Whether any rule here could refuse or question reading, including an old MCP tool grant.
pub(crate) fn reading_is_restricted(c: &rusqlite::Connection, ws: &str) -> Result<bool> {
    Ok(c.prepare_cached(
        "SELECT 1 FROM policies WHERE workspace_id=? AND enabled=1 AND (
            rule<>'allow' OR EXISTS (
                SELECT 1 FROM json_each(policies.scope, '$.object_ids') WHERE value GLOB 'access_?*'
            )
        ) LIMIT 1",
    )?
    .exists([ws])?)
}

/// Optional details from a plain read with no input-dependent facts. Omit
/// them on a matching restriction, without creating an approval on inspection.
pub fn unrestricted_read(ctx: &crate::Ctx, db: &rusqlite::Connection, tool: &str) -> Result<bool> {
    if !matches!(ctx.actor, crate::Actor::Agent { .. } | crate::Actor::Workflow { .. }) {
        return Ok(true);
    }
    if let Some(tools) = ctx.actor.reach().and_then(|r| r.tools.as_ref())
        && !tools.iter().any(|p| matches_tool(p, tool))
    {
        return Ok(false);
    }
    let ws = ctx.workspace()?;
    if !reading_is_restricted(db, ws)? {
        return Ok(true);
    }
    let q = Question {
        workspace_id: ws,
        agent_id: ctx.actor.agent_id(),
        workflow_id: ctx.actor.workflow_id(),
        authors: &ctx.hands(db)?,
        tool,
        usual: Effect::Read,
        effect: Effect::Read,
        facts: &Facts::default(),
        // Neither time zones nor autonomy levels restrict ordinary reads.
        autonomy: Autonomy::Suggest,
        timezone: "UTC",
    };
    let now = ctx.k.now();
    Ok(!list(db, ws)?.iter().any(|p| {
        p.enabled
            && p.rule != Rule::Allow
            && p.limits.expires_at.is_none_or(|t| t > now)
            && p.covers(&q, None)
            && p.may_judge(&q)
    }))
}

/// Decide and, when an allowance is used, count it.
pub fn decide(tx: &Tx, q: &Question) -> Result<Decision> {
    let decision = preview(tx, q)?;
    count_allowance(tx, q, &decision)?;
    Ok(decision)
}

/// Count only the final automatic allowance, after any additional review.
pub(crate) fn count_allowance(tx: &Tx, q: &Question, decision: &Decision) -> Result<()> {
    if q.effect > Effect::Fetch
        && decision.rule == Rule::Allow
        && let Some(id) = &decision.policy_id
    {
        tx.execute(
            "INSERT INTO policy_uses(policy_id,at,amount_minor,currency) VALUES(?,?,?,?)",
            params![
                id,
                tx.now,
                q.facts.amount.as_ref().map(|m| m.minor),
                q.facts.amount.as_ref().map(|m| &m.currency)
            ],
        )?;
    }
    Ok(())
}

/// Work out what policy permits in this transaction without using up an allowance.
pub(crate) fn preview(tx: &Tx, q: &Question) -> Result<Decision> {
    judge(tx, tx.now, q, true)
}

/// Recheck an authorized delivery. Its quota was counted already. Revocations,
/// changed windows and new restrictions still apply.
pub fn recheck(c: &rusqlite::Connection, now: Ms, q: &Question) -> Result<Decision> {
    judge(c, now, q, false)
}

fn judge(c: &rusqlite::Connection, now: Ms, q: &Question, check_quota: bool) -> Result<Decision> {
    let live: Vec<Policy> = list(c, q.workspace_id)?
        .into_iter()
        .filter(|p| p.enabled && p.limits.expires_at.is_none_or(|t| t > now))
        .collect();
    let cc = crate::address::calling_code_of(c, q.workspace_id)?;
    let rules: Vec<&Policy> = live.iter().filter(|p| p.covers(q, cc) && p.may_judge(q)).collect();
    let say = |rule, p: Option<&Policy>, because: String| Decision {
        rule,
        policy_id: p.map(|p| p.id.clone()),
        because,
    };
    if let Some(p) = rules.iter().copied().find(|p| p.rule == Rule::Deny) {
        return Ok(say(Rule::Deny, Some(p), format!("\"{}\" does not allow it.", p.title)));
    }
    if let Some(payment) = &q.facts.payment {
        payment.preview(c, now, q.workspace_id, q.tool)?;
    }
    // Nobody who asked to be forgotten is written to again, whatever a rule allows.
    if q.effect >= Effect::Send {
        let keys: Vec<String> =
            q.facts.everyone().map(|w| crate::address::key_in(w, cc).unwrap_or_default()).collect();
        if crate::forget::forgotten(c, q.workspace_id, &keys)?.contains(&true) {
            return Ok(say(
                Rule::Deny,
                None,
                "This person asked to be forgotten, so Chausar does not contact them.".into(),
            ));
        }
    }
    if q.facts.connector.as_deref() == Some("mcp")
        && q.tool.strip_prefix("mcp.").is_some_and(|name| name.contains('.'))
        && let Some(p) = live.iter().find(|p| p.stale_mcp_grant(q, cc))
    {
        return Ok(say(Rule::Ask, Some(p), "The review settings or request changed. Please decide.".into()));
    }
    // A rule about a person cannot be checked against nobody, so the owner looks.
    if q.effect == Effect::Send && q.facts.everyone().next().is_none() {
        let about_people = |p: &&Policy| {
            p.rule != Rule::Allow
                && !p.scope.recipients.is_empty()
                && p.scope.matches(q, p.rule)
                && p.scope.is_for(q, p.rule)
        };
        if let Some(p) = live.iter().find(about_people) {
            let why = format!("Chausar cannot tell who this goes to, and \"{}\" may apply.", p.title);
            return Ok(say(Rule::Ask, Some(p), why));
        }
    }
    // Like checkout, an explicit media review must be decided before counting an allowance.
    if q.effect == Effect::Spend
        && let Some(media) = q.facts.media_review
        && (media.asks)(c, q.workspace_id, media.kind)?
    {
        return Ok(say(Rule::Ask, None, "The approval setting for this workspace asks first.".into()));
    }
    let asks = |p: &Policy| format!("\"{}\" asks first.", p.title);
    let (mut over, mut closer) = (None, None);
    for p in rules.iter().copied().filter(|p| p.rule == Rule::Allow) {
        if let Some(a) =
            rules.iter().copied().find(|a| a.rule == Rule::Ask && a.takes_priority_over(p, q.tool))
        {
            closer = Some(a);
            continue;
        }
        // Limits are on doing things: looking neither uses them up nor runs out of them.
        if q.effect <= Effect::Fetch {
            return Ok(say(Rule::Allow, Some(p), format!("Covered by \"{}\".", p.title)));
        }
        match within(c, now, p, q, check_quota)? {
            None => return Ok(say(Rule::Allow, Some(p), format!("Covered by \"{}\".", p.title))),
            Some(why) => over = Some((p, why)),
        }
    }
    if let Some(p) = closer {
        return Ok(say(Rule::Ask, Some(p), asks(p)));
    }
    if let Some((p, why)) = over {
        return Ok(say(Rule::Ask, Some(p), format!("\"{}\" {why}", p.title)));
    }
    if let Some(p) = rules.iter().copied().find(|p| p.rule == Rule::Ask) {
        return Ok(say(Rule::Ask, Some(p), asks(p)));
    }
    // It has permission, but whoever asked it for this does not.
    let lent = |p: &&Policy| {
        p.rule == Rule::Allow
            && q.authors.len() > 1
            && p.scope.agent_ids.iter().any(|a| q.authors.contains(a))
            && p.scope.matches(q, p.rule)
            && p.scope.reaches(q, p.rule, cc)
            && p.may_judge(q)
    };
    Ok(match by_level(q.autonomy, q.effect) {
        Rule::Allow if defaults::asks(c, q.workspace_id, q.effect)? => {
            say(Rule::Ask, None, "The approval setting for this workspace asks first.".into())
        }
        Rule::Allow => say(Rule::Allow, None, "Part of its normal work.".into()),
        rule if q.effect == Effect::Admin => {
            say(rule, None, "Changing what Chausar may do always needs you.".into())
        }
        rule => say(
            rule,
            None,
            match live.iter().find(lent) {
                Some(p) => format!("\"{}\" does not cover everyone who had a hand in this.", p.title),
                None => NO_PERMISSION.into(),
            },
        ),
    })
}

/// `None` when the call fits, otherwise how it does not.
fn within(
    c: &rusqlite::Connection,
    now: Ms,
    p: &Policy,
    q: &Question,
    count: bool,
) -> Result<Option<String>> {
    let l = &p.limits;
    if let Some((from, to)) = l.hours {
        let tz: chrono_tz::Tz = q.timezone.parse().unwrap_or(chrono_tz::Asia::Kolkata);
        let hour = tz.timestamp_millis_opt(now).single().map_or(0, |t| t.hour());
        let inside = if from < to { (from..to).contains(&hour) } else { hour >= from || hour < to };
        if !inside {
            return Ok(Some(format!("only covers {from}:00 to {to}:00.")));
        }
    }
    let since = now - DAY;
    if count && let Some(max) = l.count_per_day {
        let n: u32 = c.query_row(
            "SELECT count(*) FROM policy_uses WHERE policy_id=? AND at>?",
            params![p.id, since],
            |r| r.get(0),
        )?;
        if n >= max {
            return Ok(Some(format!("covers {max} a day, and today's are used.")));
        }
    }
    let spending = l.on_money();
    let Some(amount) = &q.facts.amount else {
        // A spending rule must not cover a call whose amount we cannot see.
        return Ok((spending || q.effect == Effect::Spend).then(|| "needs a known amount.".into()));
    };
    if q.effect == Effect::Spend && !spending {
        return Ok(Some("has no spending limit set.".into()));
    }
    if q.effect == Effect::Spend && q.facts.quoted {
        return Ok(Some("covers no payment on a web page: Chausar asks about every one, because only a person can tell what the page costs.".into()));
    }
    let month = now - 30 * DAY;
    for (max, since, per) in [
        (&l.max_each, None, " each"),
        (&l.max_per_day, Some(since), " a day"),
        (&l.max_per_month, Some(month), " a month"),
    ] {
        let Some(max) = max else { continue };
        if max.currency != amount.currency {
            return Ok(Some(format!("is in {}, not {}.", max.currency, amount.currency)));
        }
        let before: i64 = if count && let Some(since) = since {
            c.query_row(
                "SELECT coalesce(sum(amount_minor),0) FROM policy_uses WHERE policy_id=? AND at>? AND currency=?",
                params![p.id, since, amount.currency],
                |r| r.get(0),
            )?
        } else {
            0
        };
        if before.saturating_add(amount.minor) > max.minor {
            return Ok(Some(format!("covers up to {}{per}.", max.display())));
        }
    }
    Ok(None)
}
