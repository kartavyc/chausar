//! Which workspaces someone may see, as one rule for everyone who is not the owner.
//!
//! An agent or a workflow works in its own workspace. A person at a paired device works in the
//! workspaces the owner chose for them, one per call. To either, another workspace does not exist:
//! not by name, by count, or by the id of anything in it, and not in an error.
//!
//! Three layers keep it so, all in `Ctx::call`, so a module cannot forget them:
//! 1. **The door.** A person's call names one of their workspaces, or it is `not_found`. Without
//!    one, only the operations in [`WITHOUT_A_WORKSPACE`] marked harmless or limiting run.
//! 2. **The rule.** [`Ctx::bound`], [`Ctx::here`] and [`Ctx::limited_to`] are what the kernel's
//!    own operations use, for agents and people alike. Modules use the same three.
//! 3. **The net, for people.** Every record id in what they send and in what comes back is looked
//!    up (in the event log, then in every table with `id` and `workspace_id`). An id that belongs
//!    only to workspaces they may not see goes in as a made-up one, so the call answers exactly as
//!    for an id that never existed; in an answer it drops the list item, or the whole answer, that
//!    carries it. Every `not_found` they get reads the same, and so does any error about an id
//!    nobody knows.
//!
//! Inside a workspace the owner can also choose which agents a person may use ([`agents`]).

use crate::error::{Code, Error, Result};
use crate::kernel::{Actor, Ctx, Kernel};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

pub(crate) mod actions;
pub mod agents;
pub mod readers;

/// The workspaces someone may see.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Theirs {
    /// Every workspace, also ones made later.
    Every,
    /// These and no others.
    These(BTreeSet<String>),
}
impl Theirs {
    pub fn contains(&self, ws: &str) -> bool {
        match self {
            Theirs::Every => true,
            Theirs::These(s) => s.contains(ws),
        }
    }
}

/// How the server tells which workspaces a paired device was given: `Ok(None)` when there is no
/// such device, which then sees nothing.
pub type PeopleFn = Arc<dyn Fn(&Connection, &str) -> Result<Option<Theirs>> + Send + Sync>;

/// What an operation that runs without asking for the caller's workspace does for someone who is not
/// the owner. Every such operation is named in [`WITHOUT_A_WORKSPACE`]; a test lists them from the
/// registry (`crates/engine/tests/teammates.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Without {
    /// Says nothing about any workspace: the same answer for everyone.
    Harmless,
    /// Limits itself to their workspaces (the reason says how).
    Limits,
    /// Refused to anyone who is not the owner and does not see every workspace.
    Refused,
}

/// Operations that run without asking for the caller's workspace, decided one by one. A name ending
/// in `.*` covers the whole area.
pub const WITHOUT_A_WORKSPACE: &[(&str, Without, &str)] = &[
    ("people.me", Without::Limits, "names only the workspaces this device may see"),
    (
        "workspaces.sync_collections",
        Without::Limits,
        "versions only the workspaces visible through workspaces.list",
    ),
    ("servers.route_ticket", Without::Limits, "adds an expiring guard to the authenticated device only"),
    ("workspaces.list", Without::Limits, "lists only the workspaces this device may see"),
    ("system.operations", Without::Harmless, "the engine's operations, the same for everyone"),
    ("system.machines", Without::Harmless, "the engine's state machines, the same for everyone"),
    ("tools.call", Without::Limits, "the named tool is a call of its own, with every check"),
    ("tools.search", Without::Limits, "tool sources answer for the caller's workspace"),
    ("view.check", Without::Harmless, "checks a page the caller sent, reads no record"),
    ("view.show", Without::Harmless, "shows what the caller sent, reads no record"),
    ("agents.templates", Without::Harmless, "Chausar's own agent templates"),
    ("agents.background_reviews", Without::Refused, "the owner's AI account and spending consent"),
    ("agents.set_background_reviews", Without::Refused, "the owner's AI account and spending consent"),
    ("agents.background_review_notice", Without::Refused, "a private notice for the owner"),
    ("content.presets", Without::Harmless, "Chausar's own sizes and styles"),
    ("content.templates", Without::Harmless, "Chausar's own templates"),
    ("content.tools", Without::Harmless, "which free tools this engine has, the same for everyone"),
    ("dashboards.templates", Without::Harmless, "Chausar's own dashboard templates"),
    (
        "dashboards.reader_state",
        Without::Limits,
        "reads only this reader’s state on the page opened by its share link",
    ),
    (
        "dashboards.reader_save",
        Without::Limits,
        "writes only this reader’s state on the page opened by its share link",
    ),
    (
        "dashboards.ai_usage",
        Without::Refused,
        "what the AI used and cost, from usage.summary, which is refused too",
    ),
    ("sites.designs", Without::Harmless, "Chausar's own website designs"),
    ("sites.publish_targets", Without::Harmless, "which ways online this engine has, the same for everyone"),
    ("workflows.guide", Without::Harmless, "how to write a workflow"),
    ("workflows.layout", Without::Harmless, "lays out the workflow the caller sent"),
    ("money.gstin_check", Without::Harmless, "checks the number the caller sent, reads no record"),
    ("money.tax_suggest", Without::Harmless, "works out tax from what the caller sent"),
    (
        "connections.record_belongs",
        Without::Limits,
        "a record and itself, or records of the caller's workspace",
    ),
    ("workspaces.create", Without::Refused, "a new workspace is the owner's to make"),
    ("system.health", Without::Refused, "counts work and requests in every workspace"),
    ("system.resources", Without::Refused, "the machine's own memory, disk and programs"),
    ("system.logs", Without::Refused, "the engine's log speaks of every workspace"),
    ("system.backup", Without::Refused, "a copy of every workspace"),
    ("settings.get", Without::Refused, "the engine's own settings, shared by every workspace"),
    ("usage.summary", Without::Refused, "can be asked for any workspace or all of them"),
    ("account.*", Without::Refused, "the owner’s optional email account on this engine"),
    ("audit.forwarding_status", Without::Refused, "the owner's audit destination and delivery state"),
    ("audit.forwarding_enable", Without::Refused, "only the owner can set the audit destination"),
    ("audit.forwarding_disable", Without::Refused, "only the owner can stop forwarding the audit log"),
    ("devices.preview_leave_server", Without::Limits, "reviews only the caller’s membership"),
    ("devices.leave_server", Without::Limits, "ends only the caller’s membership"),
    ("devices.sign_out", Without::Limits, "disconnects only the calling device"),
    ("devices.*", Without::Refused, "the owner's devices"),
    ("servers.*", Without::Refused, "the owner's other engines, with every workspace"),
    ("transfer.*", Without::Refused, "moves whole workspaces"),
    ("diagnostics.*", Without::Refused, "the engine's own test work"),
    ("billing.*", Without::Refused, "the owner’s billing account on this engine"),
    ("providers.*", Without::Refused, "the owner's AI accounts, shared by every workspace"),
    ("mcp.offers", Without::Refused, "lists the owner's engine-wide tool server offers"),
    ("mcp.offer_assign", Without::Refused, "the owner's assignments across workspaces"),
    ("mcp.offer_remove", Without::Refused, "withdraws an offer across all workspaces"),
    ("market.identity", Without::Refused, "the owner's publishing identity"),
    ("market.sources", Without::Refused, "the owner's catalogue sources"),
    ("market.source_refresh", Without::Refused, "the owner's catalogue sources"),
    ("market.export", Without::Refused, "packs what the owner made"),
    ("computer.*", Without::Refused, "the owner's screen shows every workspace"),
    ("browser.*", Without::Refused, "the owner's browser can show signed-in sessions"),
    ("voice.*", Without::Refused, "the owner's microphone and recordings"),
];

/// What `WITHOUT_A_WORKSPACE` says about `op`, if anything.
pub fn decided(op: &str) -> Option<(Without, &'static str)> {
    WITHOUT_A_WORKSPACE.iter().find(|(n, ..)| covers(n, op)).map(|(_, w, why)| (*w, *why))
}
fn covers(pattern: &str, op: &str) -> bool {
    match pattern.strip_suffix(".*") {
        Some(area) => op.split_once('.').is_some_and(|(a, _)| a == area),
        None => pattern == op,
    }
}

/// News without a workspace that someone who is not the owner may still hear: `(topic, kind)` of
/// durable events and `(channel, kind)` of signals. Each says nothing about any workspace.
pub const HARMLESS_EVENTS: &[(&str, &str)] = &[
    ("settings", "updated"),
    ("providers", "updated"),
    ("providers", "deleted"),
    ("providers", "state"),
    ("market", "catalogue"),
];
pub const HARMLESS_SIGNALS: &[(&str, &str)] = &[("system", "disk_low")];

/// The one answer someone who is not the owner gets for anything that is not there, whether it never
/// existed or belongs to a workspace they may not see.
pub fn nothing_here() -> Error {
    Error::new(Code::NotFound, "That is not in this workspace.")
        .recovery("Check that the right workspace is open, or ask the owner.")
}

impl Kernel {
    /// The workspaces `actor` may see when working in `ws`. The owner and Chausar itself see all.
    pub fn theirs(&self, actor: &Actor, ws: Option<&str>) -> Result<Theirs> {
        match actor {
            Actor::Owner | Actor::System { .. } => Ok(Theirs::Every),
            Actor::Agent { .. } | Actor::Workflow { .. } => {
                Ok(Theirs::These(ws.map(str::to_string).into_iter().collect()))
            }
            Actor::Person { device_id, .. } => match self.people_fn() {
                // An engine without devices (a kernel test) has nobody to limit.
                None => Ok(Theirs::Every),
                Some(f) => Ok(self.db().read(|c| f(c, device_id))?.unwrap_or(Theirs::These(BTreeSet::new()))),
            },
        }
    }
    /// Whether an event may go to `actor`, whose workspaces are `theirs`.
    pub fn may_hear(&self, actor: &Actor, theirs: &Theirs, e: &crate::Event) -> bool {
        // A person's decision to track a teammate's work belongs to their own list.
        // Clients refresh the list through its reader-scoped operation.
        if e.topic == "chat_follow_ups" {
            return false;
        }
        if !self.reader_event(actor, e) {
            return false;
        }
        if matches!(actor, Actor::Owner | Actor::System { .. }) {
            return true;
        }
        // The activity log has the same boundary. Even an old event may contain a sign-in URL.
        if e.topic.starts_with("browser_") || e.topic == "agent_calls" {
            return false;
        }
        let ok = match &e.workspace_id {
            Some(ws) => theirs.contains(ws) && self.theirs(actor, Some(ws)).is_ok_and(|now| now.contains(ws)),
            None => HARMLESS_EVENTS.contains(&(e.topic.as_str(), e.kind.as_str())),
        };
        ok && !self.foreign_in(theirs, &serde_json::to_value(e).unwrap_or(Value::Null), &mut HashMap::new())
            && match self.agent_scope(actor, e.workspace_id.as_deref()) {
                Ok(None) => true,
                Ok(Some(scope)) => self.event_for_scope(&scope, e),
                Err(_) => false,
            }
    }
    /// Whether a signal may go to `actor`.
    pub fn may_hear_signal(&self, actor: &Actor, theirs: &Theirs, s: &crate::Signal) -> bool {
        if !self.reader_signal(actor, s) {
            return false;
        }
        if matches!(actor, Actor::Owner | Actor::System { .. }) {
            return true;
        }
        // A wildcard subscription hears every tab without ever calling browser.watch. Keep the
        // whole channel private, including temporary print tabs, dialogs and profile stop notices.
        if ["tab_", "print_", "browser:"].iter().any(|prefix| s.channel.starts_with(prefix)) {
            return false;
        }
        let ok = match &s.workspace_id {
            Some(ws) => theirs.contains(ws) && self.theirs(actor, Some(ws)).is_ok_and(|now| now.contains(ws)),
            None => HARMLESS_SIGNALS.contains(&(s.channel.as_str(), s.kind.as_str())),
        };
        ok && !self.foreign_in(theirs, &Value::String(s.channel.clone()), &mut HashMap::new())
            && !self.foreign_in(theirs, &s.data, &mut HashMap::new())
            && match self.agent_scope(actor, s.workspace_id.as_deref()) {
                Ok(None) => true,
                Ok(Some(scope)) => self.signal_for_scope(&scope, s),
                Err(_) => false,
            }
    }

    /// The workspaces a record id belongs to: from the event log, else from the tables that have
    /// `id` and `workspace_id`. Empty when it is unknown or belongs to none.
    /// Records that belong to no workspace but exist (providers): known, not foreign.
    fn is_global(&self, id: &str) -> bool {
        self.db()
            .read(|c| {
                Ok(c.query_row("SELECT 1 FROM events WHERE entity_id=? LIMIT 1", [id], |_| Ok(()))
                    .optional()?
                    .is_some())
            })
            .unwrap_or(false)
    }
    fn owners_of(&self, id: &str) -> BTreeSet<String> {
        let found = self.db().read(|c| {
            if id.starts_with("ws_") {
                let is_ws = c
                    .query_row("SELECT 1 FROM workspaces WHERE id=?", [id], |_| Ok(()))
                    .optional()?
                    .is_some();
                if is_ws {
                    return Ok([id.to_string()].into());
                }
            }
            let mut q = c.prepare_cached(
                "SELECT DISTINCT workspace_id FROM events WHERE entity_id=? AND workspace_id IS NOT NULL",
            )?;
            let mut out: BTreeSet<String> =
                q.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            if out.is_empty() {
                out = self.owner_in_tables(c, id)?;
            }
            Ok(out)
        });
        found.unwrap_or_default()
    }
    fn owner_in_tables(&self, c: &Connection, id: &str) -> Result<BTreeSet<String>> {
        let cache = self.ext::<Cache>().ok_or_else(|| Error::internal("people cache missing"))?;
        let tables = {
            let mut g = cache.tables.lock().unwrap_or_else(|p| p.into_inner());
            if g.is_none() {
                *g = Some(tables_with_owner(c)?);
            }
            g.clone().unwrap_or_default()
        };
        let prefix = id.split('_').next().unwrap_or_default().to_string();
        // A prefix is a search hint, not a table identity. For example a queued
        // message and a copy in a branch both use msg_ without a creation event.
        // Try known tables first, then learn any other table that uses the prefix.
        let known = cache
            .prefixes
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&prefix)
            .cloned()
            .unwrap_or_default();
        let mut out = BTreeSet::new();
        for t in known.iter().chain(tables.iter().filter(|t| !known.contains(t))) {
            let ws: Option<Option<String>> = c
                .query_row(&format!("SELECT workspace_id FROM \"{t}\" WHERE id=?"), [id], |r| r.get(0))
                .optional()?;
            if let Some(ws) = ws {
                if !known.contains(t) {
                    let mut prefixes = cache.prefixes.lock().unwrap_or_else(|p| p.into_inner());
                    let names = prefixes.entry(prefix).or_default();
                    if !names.contains(t) {
                        names.push(t.clone());
                    }
                }
                out.extend(ws);
                break;
            }
        }
        Ok(out)
    }
    /// Whether `v` carries the id of anything that belongs only to workspaces outside `theirs`.
    pub(crate) fn foreign_in(&self, theirs: &Theirs, v: &Value, seen: &mut HashMap<String, bool>) -> bool {
        if *theirs == Theirs::Every {
            // Someone who sees every workspace can still not see records of none; those are few,
            // engine-wide (providers), and harmless, so nothing to look up.
            return false;
        }
        match v {
            Value::String(s) => ids_in(s).into_iter().any(|id| {
                if let Some(f) = seen.get(id) {
                    return *f;
                }
                let owners = self.owners_of(id);
                let f = !owners.is_empty() && !owners.iter().any(|w| theirs.contains(w));
                seen.insert(id.to_string(), f);
                f
            }),
            Value::Array(a) => a.iter().any(|x| self.foreign_in(theirs, x, seen)),
            Value::Object(m) => m.iter().any(|(k, x)| {
                self.foreign_in(theirs, &Value::String(k.clone()), seen) || self.foreign_in(theirs, x, seen)
            }),
            _ => false,
        }
    }
    /// Drop every list item that carries another workspace's id; `Err` when what is left still does.
    pub(crate) fn keep_theirs(&self, theirs: &Theirs, v: Value) -> Result<Value> {
        let mut seen = HashMap::new();
        let v = self.prune(theirs, v, &mut seen);
        if self.foreign_in(theirs, &v, &mut seen) { Err(nothing_here()) } else { Ok(v) }
    }
    fn prune(&self, theirs: &Theirs, v: Value, seen: &mut HashMap<String, bool>) -> Value {
        match v {
            Value::Array(a) => {
                let mut out = Vec::with_capacity(a.len());
                for x in a {
                    if !self.foreign_in(theirs, &x, seen) {
                        out.push(self.prune(theirs, x, seen));
                    }
                }
                Value::Array(out)
            }
            Value::Object(m) => {
                Value::Object(m.into_iter().map(|(k, x)| (k, self.prune(theirs, x, seen))).collect())
            }
            v => v,
        }
    }
}

/// Learned once per engine: which tables say whose a record is, and which tables to try first for each id prefix.
#[derive(Default)]
pub(crate) struct Cache {
    tables: Mutex<Option<Vec<String>>>,
    prefixes: Mutex<HashMap<String, Vec<String>>>,
}
fn tables_with_owner(c: &Connection) -> Result<Vec<String>> {
    let mut q = c.prepare(
        "SELECT m.name FROM sqlite_master m WHERE m.type='table' AND m.name NOT LIKE 'sqlite_%'
         AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name='id')
         AND EXISTS (SELECT 1 FROM pragma_table_info(m.name) WHERE name='workspace_id') ORDER BY m.name",
    )?;
    Ok(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

/// Record ids anywhere in text. Team posts also have stable 64-digit message IDs.
pub fn ids_in(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(off) = s[i..].find('_') {
        let u = i + off;
        let mut start = u;
        while start > 0 && (b[start - 1].is_ascii_lowercase() || b[start - 1].is_ascii_digit()) {
            start -= 1;
        }
        let hex_id = |end: usize| {
            end <= b.len()
                && b[u + 1..end].iter().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
                && b.get(end).is_none_or(|c| !c.is_ascii_alphanumeric())
        };
        let hex_end = if &b[start..u] == b"msg" && hex_id(u + 65) { u + 65 } else { u + 33 };
        if start < u && b[start].is_ascii_lowercase() && hex_id(hex_end) {
            out.push(&s[start..hex_end]);
            i = hex_end;
        } else {
            i = u + 1;
        }
    }
    out
}

impl Ctx {
    /// Whether this caller works in one workspace at a time, where another does not exist: agents,
    /// workflows and people at paired devices. Not the owner, not Chausar's own steps.
    pub fn bound(&self) -> bool {
        !matches!(self.actor, Actor::Owner | Actor::System { .. })
    }
    /// The workspace a list is limited to: the caller's own for anyone bound, otherwise the one open
    /// (`None` is every workspace, for the owner).
    pub fn limited_to(&self) -> Result<Option<String>> {
        if self.bound() { self.workspace().map(|w| Some(w.to_string())) } else { Ok(self.workspace_opt()) }
    }
    /// To anyone bound, what belongs to another workspace, or to none, does not exist.
    pub fn here(&self, ws: Option<&str>, what: &str, id: &str) -> Result<()> {
        if self.bound() && (ws.is_none() || ws != self.workspace_opt().as_deref()) {
            return Err(if matches!(self.actor, Actor::Person { .. }) {
                nothing_here()
            } else {
                Error::not_found(what, id)
            });
        }
        Ok(())
    }
    /// The door for a person: the workspace they work in must be one of theirs. `need` says whether
    /// the operation may run with none.
    pub fn admit(&self, may_go_without: bool) -> Result<Theirs> {
        let theirs = self.k.theirs(&self.actor, self.workspace_opt().as_deref())?;
        if !matches!(self.actor, Actor::Person { .. }) {
            return Ok(theirs);
        }
        match self.workspace_opt() {
            Some(ws) if theirs.contains(&ws) && self.read(|c| crate::base::workspace(c, &ws)).is_ok() => {
                Ok(theirs)
            }
            Some(_) => Err(nothing_here()),
            None if may_go_without => Ok(theirs),
            None => Err(Error::invalid("Choose a workspace first.")),
        }
    }
}

/// The door for a person's call, before anything is looked up for it: an operation kept from
/// everyone but the owner, a workspace that is not theirs, or the id of something in one, ends it.
pub(crate) fn door(c: &Ctx, name: &str, mut input: Value) -> Result<(Door, Value)> {
    let decided = decided(name);
    let theirs = c.admit(decided.is_some())?;
    // A stale member session must not learn whether a post exists from the
    // difference between a missing record and a chat permission error.
    if name == "messages.remove"
        && let Actor::Person { device_id, role: crate::Role::Member } = &c.actor
        && !c.k.db().read(|db| c.k.db().member_can_write_in(db, device_id, c.workspace()?))?
    {
        return Err(nothing_here());
    }
    // Someone who sees every workspace (as all did before the owner could choose) keeps what they had.
    if theirs != Theirs::Every && matches!(decided, Some((Without::Refused, _))) {
        return Err(Error::new(Code::Denied, "Only the owner can use this.")
            .recovery("Ask the owner if you need it."));
    }
    let mut door = Door { theirs, unknown: false, stand_ins: vec![], chosen: None };
    // This text is copied verbatim to the calling reader's private note. It
    // never identifies a record, so preserve it through the record checks.
    let note = if name == "dashboards.reader_save" {
        input.pointer_mut("/change/note").map(Value::take)
    } else {
        None
    };
    let input = if door.theirs == Theirs::Every { input } else { own_workspaces(c, &mut door, input)? };
    let mut input = agents::door(c, name, &mut door, input)?;
    if let (Some(note), Some(field)) = (note, input.pointer_mut("/change/note")) {
        *field = note;
    }
    Ok((door, input))
}
fn own_workspaces(c: &Ctx, door: &mut Door, input: Value) -> Result<Value> {
    // Another workspace's id goes in as one that never existed, so the call answers exactly as it
    // would for a made-up one: nothing to learn from the difference.
    let mut text = input.to_string();
    for id in ids_in(&input.to_string()) {
        let owners = c.k.owners_of(id);
        if owners.is_empty() {
            door.unknown |= !c.k.is_global(id);
        } else if !owners.iter().any(|w| door.theirs.contains(w)) {
            text = door.stand_in(id, text);
        }
    }
    if door.stand_ins.is_empty() { Ok(input) } else { Ok(serde_json::from_str(&text)?) }
}
/// What the door found out about a call.
pub(crate) struct Door {
    pub theirs: Theirs,
    /// It names an id that belongs to nothing known (or stands in for another workspace's).
    unknown: bool,
    /// Made-up ids put in place of another workspace's, and what they stood for.
    stand_ins: Vec<(String, String)>,
    /// The owner's choice of agents for this person here, when there is one.
    chosen: Option<agents::Chosen>,
}
impl Door {
    pub(crate) fn check_current(&self, ctx: &Ctx, db: &Connection) -> Result<()> {
        if let (Actor::Person { device_id, .. }, Some(ws), Some(theirs)) =
            (&ctx.actor, ctx.workspace_opt(), ctx.k.people_fn())
            && !theirs(db, device_id)?.is_some_and(|t| t.contains(&ws))
        {
            return Err(nothing_here());
        }
        agents::check_current(ctx, db, self.chosen.as_ref())
    }
    pub(crate) fn list_item_visible(&self, k: &Kernel, item: &impl serde::Serialize) -> Result<bool> {
        let item = serde_json::to_value(item)?;
        Ok(!k.foreign_in(&self.theirs, &item, &mut HashMap::new())
            && self.chosen.as_ref().is_none_or(|chosen| !agents::hides_list_item(k, chosen, &item)))
    }
    /// Put a made-up id in place of `id` everywhere in `text`.
    fn stand_in(&mut self, id: &str, text: String) -> String {
        let made_up = crate::db::new_id(id.split('_').next().unwrap_or("id"));
        let text = text.replace(id, &made_up);
        self.stand_ins.push((made_up, id.to_string()));
        self.unknown = true;
        text
    }
    /// Put back what the caller sent, after the answer was checked.
    fn restore(&self, v: Value) -> Value {
        if self.stand_ins.is_empty() {
            return v;
        }
        let mut text = v.to_string();
        for (stand_in, id) in &self.stand_ins {
            text = text.replace(stand_in.as_str(), id);
        }
        serde_json::from_str(&text).unwrap_or(v)
    }
}

/// What a person's call answers: only what belongs to their workspaces, and one `not_found` for
/// everything that is not there. An operation that never asked for their workspace and is not
/// decided in `WITHOUT_A_WORKSPACE` answers nothing to someone limited to some workspaces: it could
/// be about any of them.
pub(crate) fn answer(run: &Ctx, name: &str, door: &Door, out: Result<Value>) -> Result<Value> {
    if !matches!(name, "devices.sign_out" | "devices.leave_server") {
        run.read(|db| agents::check_grant(run, db, door.chosen.as_ref()))?;
    }
    let theirs = &door.theirs;
    match out {
        Ok(_) if *theirs != Theirs::Every && !run.asked_for_workspace() && decided(name).is_none() => {
            tracing::error!(
                op = name,
                "an operation ran without the caller's workspace; add it to WITHOUT_A_WORKSPACE"
            );
            Err(Error::new(Code::Denied, "Only the owner can use this.")
                .recovery("Ask the owner if you need it."))
        }
        Ok(mut v) => {
            let note = if matches!(name, "dashboards.reader_state" | "dashboards.reader_save") {
                v.pointer_mut("/state/note").map(Value::take)
            } else {
                None
            };
            let v = run.k.keep_theirs(theirs, v)?;
            let v = match &door.chosen {
                Some(chosen) => agents::answer(&run.k, chosen, v)?,
                None => v,
            };
            let mut v = door.restore(v);
            if let (Some(note), Some(field)) = (note, v.pointer_mut("/state/note")) {
                *field = note;
            }
            Ok(v)
        }
        Err(e) if e.code == Code::NotFound || door.unknown => Err(nothing_here()),
        Err(e) => {
            let words = Value::Array(vec![
                Value::String(e.message.clone()),
                Value::String(e.recovery.clone().unwrap_or_default()),
                e.data.clone().unwrap_or(Value::Null),
            ]);
            let hidden = run.k.foreign_in(theirs, &words, &mut HashMap::new())
                || door.chosen.as_ref().is_some_and(|chosen| agents::tells(&run.k, chosen, &words));
            if hidden { Err(nothing_here()) } else { Err(e) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_are_found_anywhere_in_text() {
        let a = "agt_0193c2a4e1b27c8e9f0a1b2c3d4e5f60";
        let w = "ws_0193c2a4e1b27c8e9f0a1b2c3d4e5f61";
        assert_eq!(ids_in(a), vec![a]);
        assert_eq!(ids_in(&format!("computer:{w}")), vec![w]);
        assert_eq!(ids_in(&format!("{a} and {w}.")), vec![a, w]);
        assert!(ids_in("snake_case words").is_empty());
        assert!(ids_in(&format!("{a}0")).is_empty(), "a longer run is not an id");
        assert!(ids_in("_0193c2a4e1b27c8e9f0a1b2c3d4e5f60").is_empty());
    }
    #[test]
    fn a_whole_area_is_one_decision() {
        assert_eq!(decided("devices.list").map(|d| d.0), Some(Without::Refused));
        assert_eq!(decided("workspaces.list").map(|d| d.0), Some(Without::Limits));
        assert!(decided("agents.list").is_none());
    }
}
