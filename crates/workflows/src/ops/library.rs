//! Making, changing, checking and publishing workflows.

use super::runs::{RunRow, last_runs};
use crate::def::{Definition, Kind, TriggerConfig};
use crate::diff::{Change, diff};
use crate::engine::store;
use crate::hands::{self, Hand, Hands, Part, same};
use crate::hooks::{self, Hook};
use crate::library::{self, Version, Workflow, WorkflowSave};
use crate::machines::{WorkflowEvent, WorkflowMachine, WorkflowState};
use crate::validate::{Catalog, Problem, blocks, validate};
use crate::{step_ai, trigger};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Autonomy, ById, Ctx, DONE, Done, Effect, Error, Facts, Ms, Op, Result, Setup, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowSaved {
    #[serde(flatten)]
    pub workflow: Workflow,
    /// The content of the newest version as a fingerprint. Send it back when publishing.
    pub hash: String,
    /// A draft may be saved unfinished. It cannot go live while one of these is an error.
    pub problems: Vec<Problem>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowView {
    #[serde(flatten)]
    pub workflow: Workflow,
    /// The version that was asked for, or the newest.
    pub shown_version: u32,
    /// Return this with the version hash after reviewing the selected agent accounts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_ai_review: Option<String>,
    /// Its content as a fingerprint. Send it back when publishing.
    pub hash: String,
    pub definition: Definition,
    pub problems: Vec<Problem>,
    pub hooks: Vec<Hook>,
    /// The next time a schedule sets it off.
    pub next_at: Option<Ms>,
    /// The live version differs from the newest one.
    pub unpublished: bool,
    /// Who else wrote, changed or fed the version shown. Empty when all of it is the owner's.
    pub hands: Hands,
    /// What starts it and every step with its settings, a line each: what publishing says yes to.
    pub reads: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowsQuery {
    pub search: Option<String>,
    pub folder: Option<String>,
    /// Include the ones that were put away.
    pub archived: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowsList {
    pub workflows: Vec<WorkflowRow>,
    pub folders: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowRow {
    #[serde(flatten)]
    pub workflow: Workflow,
    /// What sets it off, in words: "Every weekday at 09:00".
    pub starts: Vec<String>,
    /// The kinds of its steps, in order.
    pub kinds: Vec<Kind>,
    pub next_at: Option<Ms>,
    pub last_run: Option<RunRow>,
    /// Runs waiting for the owner.
    pub needs_you: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowGet {
    pub id: String,
    #[serde(default)]
    pub version: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowVersions {
    pub id: String,
    /// Only versions below this number within the latest 50.
    #[serde(default)]
    pub before: Option<u32>,
}
/// Either a saved workflow or a definition.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowCheck {
    pub id: Option<String>,
    pub version: Option<u32>,
    pub definition: Option<Definition>,
    /// Things that will exist by the time it runs, such as what a playbook is about to install.
    pub assume: Assume,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "WorkflowAssume")]
pub struct Assume {
    pub agents: Vec<String>,
    /// id to title.
    pub workflows: BTreeMap<String, String>,
    /// Record types: name to its fields, as in `objects.type_save`.
    pub types: BTreeMap<String, Value>,
    /// Apps it may use, connected or not: id to title. Their tools become a warning, not an error.
    pub connectors: BTreeMap<String, String>,
    /// Tools by name that cannot be seen here yet. They are taken as they are, without checking
    /// their input.
    pub tools: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowChecked {
    /// Nothing stops it from going live.
    pub ok: bool,
    pub problems: Vec<Problem>,
    /// What each step can do to the world.
    pub effects: BTreeMap<String, Effect>,
    /// What sets it off, in words.
    pub starts: Vec<String>,
    /// All it does, a line each, as `workflows.get` reads it out.
    pub reads: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowAt {
    pub id: String,
    pub version: u32,
    /// Revision of the current draft after saving any pending edits.
    #[serde(default)]
    pub revision: Option<u32>,
    /// Content hash of the historical version shown in the restore review.
    #[serde(default)]
    pub hash: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowPublish {
    pub id: String,
    /// The newest unless set.
    #[serde(default)]
    pub version: Option<u32>,
    /// The `hash` of the version you looked at. Refused when the content is another one, so a yes is
    /// only ever for what was seen. The owner may leave it out.
    #[serde(default)]
    pub hash: Option<String>,
    /// Sent by the workflow's own screen once the owner read every step there (`reads`): then even
    /// what a playbook wrote becomes theirs. Counts only with the `hash` of what was read, for the
    /// owner themselves, under no other yes.
    #[serde(default)]
    pub read: bool,
    /// The account review returned by workflows.get for a version with step AI choices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_ai_review: Option<String>,
}
/// Two versions of a saved workflow, or a saved version against a definition.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowDiffQuery {
    pub id: String,
    /// The live version unless set, or the one before `to` when nothing is live.
    pub from: Option<u32>,
    /// The newest version unless set.
    pub to: Option<u32>,
    /// Instead of `to`: changes not saved yet.
    pub definition: Option<Definition>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowDiff {
    pub from: u32,
    pub to: Option<u32>,
    pub changes: Vec<Change>,
}
/// A workflow as a file: no ids of this Chausar, no secrets.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowFile {
    /// Always `chausar.workflow`.
    pub format: String,
    pub version: u32,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub definition: Definition,
    /// What it needs to run.
    #[serde(default)]
    pub needs: WorkflowNeeds,
    /// The playbooks whose words are in it (`playbook:...`). Importing keeps them as hands, so a
    /// workflow exported and imported again is still not the owner's until read on its own screen.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub written_by: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct WorkflowNeeds {
    pub tools: Vec<String>,
    pub connectors: Vec<String>,
    pub agents: Vec<String>,
    pub workflows: Vec<String>,
    /// Names of web secrets to save again.
    pub secrets: Vec<String>,
}
const FORMAT: &str = "chausar.workflow";

impl Assume {
    fn add_to(self, cat: &mut Catalog) {
        if let Some(a) = &mut cat.agents {
            a.extend(self.agents);
        }
        cat.workflows.extend(self.workflows);
        for (name, fields) in self.types {
            cat.types.insert(name, crate::validate::type_schema(&fields));
        }
        for (id, title) in self.connectors {
            cat.connectors.entry(id).or_insert((title, false));
        }
        cat.assumed.extend(self.tools);
    }
}

/// The starts of a definition, in words.
pub fn starts(def: &Definition, cat: Option<&Catalog>) -> Vec<String> {
    let on = |n: &crate::def::Node| n.config::<TriggerConfig>().ok();
    def.nodes
        .iter()
        .filter(|n| n.kind == Kind::Trigger)
        .filter_map(on)
        .map(|t| match t {
            TriggerConfig::Manual {} => "When you run it".into(),
            TriggerConfig::Schedule { schedule, .. } => schedule.review(),
            TriggerConfig::Webhook { ref only, .. } if !only.is_empty() => {
                let all =
                    only.iter().map(|r| format!("{} = {}", r.path, r.equals)).collect::<Vec<_>>().join(", ");
                format!("When its web address is called and all these match exactly: {all}")
            }
            TriggerConfig::Webhook { .. } => "When its web address is called".into(),
            TriggerConfig::Object { object_type, change, .. } => {
                let what = cat
                    .and_then(|c| c.type_titles.get(&object_type))
                    .cloned()
                    .unwrap_or_else(|| object_type.replace('_', " "));
                let how = match change.as_slice() {
                    [] => "is created".to_string(),
                    all => {
                        let w = |c: &String| match c.as_str() {
                            "created" => "is created",
                            "updated" => "changes",
                            "state" => "moves to another stage",
                            "linked" => "is linked",
                            "archived" => "is archived",
                            _ => "changes",
                        };
                        all.iter().map(w).collect::<Vec<_>>().join(" or ")
                    }
                };
                format!("When a record of type {} {how}", what.to_lowercase())
            }
            TriggerConfig::Message {
                bot_address: Some(address),
                sender: Some(sender),
                mailbox: Some(account),
                ..
            } => {
                let mailbox = account.connection_id;
                format!(
                    "When mail from a verified sender matching {sender} arrives for {address} on {mailbox}"
                )
            }
            TriggerConfig::Message { channel: Some(c), .. } => format!("When a message arrives by {c}"),
            TriggerConfig::Message { .. } => "When a message arrives".into(),
            TriggerConfig::Event { topic, event_kind, .. } => {
                format!("When this happens: {topic} {}", event_kind.unwrap_or_default()).trim().to_string()
            }
        })
        .collect()
}

/// The definition someone means: the one given, or a saved version.
pub fn pick(
    ctx: &Ctx,
    id: Option<&str>,
    version: Option<u32>,
    given: Option<Definition>,
) -> Result<Definition> {
    match (given, id) {
        (Some(d), _) => Ok(d),
        (None, Some(id)) => {
            let ws = ctx.workspace()?.to_string();
            ctx.read(|c| {
                let w = library::get(c, &ws, id)?;
                library::definition(c, id, version.unwrap_or(w.version))
            })
        }
        (None, None) => Err(Error::invalid("Say which workflow, or give a definition.")),
    }
}

async fn save(ctx: Ctx, i: WorkflowSave) -> Result<WorkflowSaved> {
    save_from(ctx, i, None).await
}
/// `from` is who wrote the definition, when it was not given here by the caller.
async fn save_from(ctx: Ctx, i: WorkflowSave, from: Option<Hands>) -> Result<WorkflowSaved> {
    let ws = ctx.workspace()?.to_string();
    let by = hands::caller(&ctx, Part::Wrote).await;
    let w = ctx.write(|tx| {
        if let Some(def) = &i.definition {
            step_ai::editing(&ctx, tx, i.id.as_deref(), def, i.origin.as_deref())?;
        }
        library::save(tx, &ws, i, by, from)
    })?;
    let hash = ctx.read(|c| library::hash_of(c, &w.id, w.version))?;
    let def = ctx.read(|c| store::definition(c, &hash))?;
    let mut problems = validate(&def, &Catalog::load(&ctx).await?);
    let _ = step_ai::problems(&ctx, &def, None, &mut problems)?;
    Ok(WorkflowSaved { workflow: w, hash, problems })
}
async fn get(ctx: Ctx, i: WorkflowGet) -> Result<WorkflowView> {
    let ws = ctx.workspace()?.to_string();
    let (w, version, hash, definition, live, hooks, next_at, hands) = ctx.read(|c| {
        let w = library::get(c, &ws, &i.id)?;
        let v = i.version.unwrap_or(w.version);
        let hands = library::hands_of(c, &w.id, v)?;
        let hash = library::hash_of(c, &w.id, v)?;
        let def = store::definition(c, &hash)?;
        let newest = library::hash_of(c, &w.id, w.version)?;
        let live = w.live_version.map(|l| library::hash_of(c, &w.id, l)).transpose()?;
        let next = trigger::of_workflow(c, &w.id)?.into_iter().filter_map(|t| t.next_at).min();
        Ok((
            w,
            v,
            hash,
            def,
            live.is_some_and(|l| l != newest),
            hooks::list(c, &ws, Some(&i.id))?,
            next,
            hands,
        ))
    })?;
    let cat = Catalog::load(&ctx).await?;
    let mut problems = validate(&definition, &cat);
    let step_ai_review = step_ai::problems(
        &ctx,
        &definition,
        (w.live_version == Some(version)).then_some(w.id.as_str()),
        &mut problems,
    )?;
    let reads = reads(&definition, &cat);
    Ok(WorkflowView {
        workflow: w,
        shown_version: version,
        step_ai_review,
        hash,
        definition,
        problems,
        hooks,
        next_at,
        unpublished: live,
        hands,
        reads,
    })
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileStartsIn {
    /// The kind of record the file brings in.
    pub object_type: String,
    /// The file makes new records.
    #[serde(default)]
    pub created: bool,
    /// The file changes records on file.
    #[serde(default)]
    pub updated: bool,
}

fn list(ctx: &Ctx, i: WorkflowsQuery) -> Result<WorkflowsList> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|c| {
        let mut last = last_runs(c, &ws)?;
        let waiting = super::runs::needing_you(c, &ws)?;
        let all = library::list(c, &ws, i.archived)?;
        let folders: BTreeSet<String> = all.iter().filter_map(|w| w.folder.clone()).collect();
        let find = i.search.as_deref().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty());
        let mut rows = vec![];
        for w in all {
            let hit =
                |s: &String| format!("{} {}", w.title, w.description).to_lowercase().contains(s.as_str());
            if find.as_ref().is_some_and(|s| !hit(s)) || i.folder.is_some() && i.folder != w.folder {
                continue;
            }
            let def = library::definition(c, &w.id, w.live_version.unwrap_or(w.version))?;
            rows.push(WorkflowRow {
                starts: starts(&def, None),
                kinds: def.nodes.iter().map(|n| n.kind).collect(),
                next_at: trigger::of_workflow(c, &w.id)?.into_iter().filter_map(|t| t.next_at).min(),
                last_run: last.remove(&w.id),
                needs_you: waiting.get(&w.id).copied().unwrap_or(0),
                workflow: w,
            });
        }
        Ok(WorkflowsList { workflows: rows, folders: folders.into_iter().collect() })
    })
}
async fn check(ctx: Ctx, i: WorkflowCheck) -> Result<WorkflowChecked> {
    let def = pick(&ctx, i.id.as_deref(), i.version, i.definition)?;
    let mut cat = Catalog::load(&ctx).await?;
    i.assume.add_to(&mut cat);
    let mut problems = validate(&def, &cat);
    let _ = step_ai::problems(&ctx, &def, None, &mut problems)?;
    Ok(WorkflowChecked {
        ok: !blocks(&problems),
        effects: def.nodes.iter().map(|n| (n.id.clone(), crate::validate::effect(n, &cat))).collect(),
        starts: starts(&def, Some(&cat)),
        reads: reads(&def, &cat),
        problems,
    })
}
/// What someone asks to publish: the workflow, the version and its content.
pub(super) fn meant(c: &Connection, ws: &str, i: &WorkflowPublish) -> Result<(Workflow, u32, String)> {
    let w = library::get(c, ws, &i.id)?;
    let version = i.version.unwrap_or(w.version);
    let hash = library::hash_of(c, &w.id, version)?;
    Ok((w, version, hash))
}
/// Whether it could go live now: what was looked at, and nothing wrong with it.
async fn publishable(ctx: &Ctx, i: &WorkflowPublish) -> Result<(u32, String, Vec<Problem>, bool)> {
    let ws = ctx.workspace()?.to_string();
    let (w, version, hash) = ctx.read(|c| meant(c, &ws, i))?;
    same(&ctx.actor, i.hash.as_deref(), &hash)?;
    let def = ctx.read(|c| store::definition(c, &hash))?;
    ctx.read(|db| step_ai::require_review(ctx, db, &w.id, &def, i.read && i.hash.is_some()))?;
    let bot_mail = def.nodes.iter().any(|n| n.kind == Kind::Trigger && n.config.contains_key("bot_address"));
    if bot_mail && (!hands::is_owner(&ctx.actor) || ctx.approval().is_some()) {
        return Err(Error::new(chausar_kernel::Code::Denied, "Only the owner can route mail to an agent."));
    }
    let mut problems = validate(&def, &Catalog::load(ctx).await?);
    let _ = step_ai::problems(ctx, &def, None, &mut problems)?;
    if let Some(first) = problems.iter().find(|p| p.severity == crate::validate::Severity::Error) {
        let at = first.node.as_ref().and_then(|n| def.node(n)).map(|n| format!("\"{}\": ", n.label()));
        let n = problems.iter().filter(|p| p.severity == crate::validate::Severity::Error).count();
        let more = if n > 1 { format!(" There are {} more.", n - 1) } else { String::new() };
        return Err(Error::invalid(format!(
            "\"{}\" is not ready yet. {}{}{more}",
            w.title,
            at.unwrap_or_default(),
            first.message
        ))
        .recovery(first.fix.clone())
        .data(json!({"problems": problems})));
    }
    Ok((version, hash, problems, bot_mail))
}
async fn publish(ctx: Ctx, i: WorkflowPublish) -> Result<WorkflowSaved> {
    let ws = ctx.workspace()?.to_string();
    let (version, hash, problems, bot_mail) = publishable(&ctx, &i).await?;
    let w = ctx.write(|tx| {
        let (now, v, h) = meant(tx, &ws, &i)?;
        if (v, &h) != (version, &hash) {
            return Err(Error::conflict("It was changed while you were publishing.")
                .recovery("Look at the change, then publish again."));
        }
        let plan = store::plan(tx, &hash)?;
        step_ai::require_review(&ctx, tx, &now.id, &plan.def, i.read && i.hash.is_some())?;
        let published = library::publish(
            tx,
            &now,
            version,
            hands::agreed(&ctx),
            hands::read_it(&ctx, i.read && i.hash.is_some()),
        )?;
        step_ai::bind(&ctx, tx, &published.id, &plan.def, i.step_ai_review.as_deref())?;
        if bot_mail {
            trigger::bot_mail::pin(&ctx.k, tx, &published)?;
        }
        Ok(published)
    })?;
    Ok(WorkflowSaved { workflow: w, hash, problems })
}
/// Everything a yes to publishing allows: what sets it off and what each step does with what.
async fn publish_facts(ctx: Ctx, v: Value) -> Facts {
    let found = async {
        let i: WorkflowPublish = chausar_kernel::op::parse(v)?;
        let ws = ctx.workspace()?.to_string();
        let (w, version, hash) = ctx.read(|c| meant(c, &ws, &i))?;
        let def = ctx.read(|c| store::definition(c, &hash))?;
        let cat = Catalog::load(&ctx).await?;
        let by = ctx.read(|c| library::version_author(c, &w.id, version))?;
        let starts = starts(&def, Some(&cat)).join(", or ");
        let says = format!(
            "Let \"{}\" run by itself, version {version}, last changed by {by}. It starts: {starts}. {}",
            w.title,
            steps(&def)
        );
        Ok::<_, Error>((says, Some(hash)))
    };
    let unread = |_| ("Publish a workflow that cannot be read".into(), None);
    let (summary, content) = found.await.unwrap_or_else(unread);
    Facts { summary: Some(summary), content, ..Default::default() }
}
/// Every step in words, with its settings.
fn steps(def: &Definition) -> String {
    let out = step_lines(def);
    if out.is_empty() { "It does nothing.".into() } else { format!("Its steps: {}.", out.join("; ")) }
}
/// What sets it off and every step, a line each.
fn reads(def: &Definition, cat: &Catalog) -> Vec<String> {
    let mut out = vec![format!("It starts: {}.", starts(def, Some(cat)).join(", or "))];
    out.extend(step_lines(def));
    out
}
pub(super) fn step_lines(def: &Definition) -> Vec<String> {
    let mut out = vec![];
    for n in def.nodes.iter().filter(|n| n.kind != Kind::Trigger) {
        let mut c = n.config.clone();
        let does = match (n.kind.is_tool(), c.remove("tool"), c.remove("input")) {
            (true, Some(t), Some(Value::Object(i))) => {
                c = i;
                format!("{} ", crate::expr::text(&t))
            }
            (_, tool, input) => {
                c.extend(
                    [("tool", tool), ("input", input)]
                        .into_iter()
                        .filter_map(|(k, v)| Some((k.to_string(), v?))),
                );
                String::new()
            }
        };
        c.retain(|_, v| !v.is_null());
        let with = crate::expr::listed(&c);
        let words = format!("{}. {} ({}) {does}{with}", out.len() + 1, n.label(), n.kind.as_str());
        out.push(words.trim().to_string());
    }
    out.extend(
        def.nodes.iter().filter(|n| n.paused).map(|n| format!("Paused the branch at \"{}\".", n.label())),
    );
    out
}
#[derive(Deserialize, JsonSchema)]
struct WorkflowPause {
    id: String,
    /// Revision shown when Pause was chosen. An older window cannot stop replacement work.
    #[serde(default)]
    revision: Option<u32>,
}

fn switch(ctx: &Ctx, id: &str, e: WorkflowEvent, revision: Option<u32>) -> Result<Workflow> {
    let ws = ctx.workspace()?.to_string();
    ctx.write(|tx| {
        let w = library::get(tx, &ws, id)?;
        if matches!(e, WorkflowEvent::Pause) && w.state != WorkflowState::Live {
            return Ok(w);
        }
        library::check_revision(&w, revision)?;
        library::pause(tx, &w, e)
    })
}
fn bring_back(tx: &Tx, ws: &str, id: &str) -> Result<Workflow> {
    tx.advance::<WorkflowMachine>(&library::get(tx, ws, id)?.id, WorkflowEvent::Restore, None)?;
    library::get(tx, ws, id)
}
fn compare(ctx: &Ctx, i: WorkflowDiffQuery) -> Result<WorkflowDiff> {
    let ws = ctx.workspace()?.to_string();
    ctx.read(|c| {
        let w = library::get(c, &ws, &i.id)?;
        let to = i.to.unwrap_or(w.version);
        let from = i
            .from
            .or(w.live_version)
            .unwrap_or_else(|| if i.definition.is_some() { w.version } else { to.saturating_sub(1).max(1) });
        let old = library::definition(c, &w.id, from)?;
        let (new, to) = match i.definition {
            Some(d) => (d, None),
            None => (library::definition(c, &w.id, to)?, Some(to)),
        };
        Ok(WorkflowDiff { from, to, changes: diff(&old, &new) })
    })
}
fn needs(def: &Definition) -> WorkflowNeeds {
    let mut sets: [BTreeSet<String>; 5] = Default::default();
    for n in &def.nodes {
        let text = |k: &str| n.config.get(k).and_then(Value::as_str).map(str::to_string);
        if let Some(t) = text("tool").filter(|_| n.kind.is_tool()) {
            sets[1].extend(t.split_once('.').map(|x| x.0.to_string()));
            sets[0].insert(t);
        }
        sets[2].extend(text("agent_id").filter(|_| n.kind == Kind::Agent));
        sets[3].extend(text("workflow_id").filter(|_| n.kind == Kind::Workflow));
        let secrets = n.config.get("secrets").and_then(Value::as_object).filter(|_| n.kind == Kind::Http);
        sets[4].extend(secrets.into_iter().flatten().filter_map(|(_, v)| v.as_str().map(str::to_string)));
    }
    let [tools, connectors, agents, workflows, secrets] = sets.map(|s| s.into_iter().collect::<Vec<_>>());
    WorkflowNeeds { tools, connectors, agents, workflows, secrets }
}
/// Every `files` list in a tool's input, however deep: the attachments of a message.
fn without_files(v: &mut Value) {
    match v {
        Value::Object(o) => {
            o.remove("files");
            o.values_mut().for_each(without_files);
        }
        Value::Array(a) => a.iter_mut().for_each(without_files),
        _ => {}
    }
}
fn export(ctx: &Ctx, i: WorkflowGet) -> Result<WorkflowFile> {
    let ws = ctx.workspace()?.to_string();
    let known = |c: &str| ctx.k.ops().iter().any(|o| o.spec.name.starts_with(&format!("{c}.")));
    ctx.read(|c| {
        let w = library::get(c, &ws, &i.id)?;
        let version = i.version.unwrap_or(w.version);
        let mut definition = library::definition(c, &w.id, version)?;
        crate::portable::clear_accounts(&mut definition);
        // A file belongs to the workspace it is in and to the customer it is about. What is shared
        // or exported carries the steps, never the files a message was attached to.
        for n in &mut definition.nodes {
            if n.config.get("tool").and_then(Value::as_str).is_some_and(|t| t.starts_with("outreach."))
                && let Some(input) = n.config.get_mut("input")
            {
                without_files(input);
            }
        }
        let written_by =
            hands::packages(&library::hands_of(c, &w.id, version)?).into_iter().map(|h| h.who).collect();
        let mut needs = needs(&definition);
        needs.connectors.retain(|c| !known(c));
        Ok(WorkflowFile {
            format: FORMAT.into(),
            version: 1,
            title: w.title,
            description: w.description,
            definition,
            needs,
            written_by,
        })
    })
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowDuplicate {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
}

pub fn register(s: &mut Setup) {
    s.machine::<WorkflowMachine>();
    let o = &mut s.ops;
    o.add(
        Op::write("workflows.save", "Save a workflow").describe("Create a workflow or change one. A changed definition becomes a new version; the version that is live keeps running until you publish. Returns what is still wrong with it. Read workflows.palette for the kinds of step and their settings, or use workflows.draft to turn a description into a definition."),
        save,
    );
    o.add(
        Op::read("workflows.get", "Open a workflow").describe(
            "One workflow with its definition, what is wrong with it, its web addresses and its next time.",
        ),
        get,
    );
    o.add(
        Op::read("workflows.list", "List workflows"),
        |c: Ctx, i: WorkflowsQuery| async move { list(&c, i) },
    );
    o.add(
        Op::read("workflows.started_by_file", "See which workflows a client's file would start")
            .describe("The live workflows that accepting a client's file would start: one run each for the whole file, never one for each record."),
        |c: Ctx, i: FileStartsIn| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| crate::trigger::started_by_file(db, &ws, &i.object_type, i.created, i.updated))
        },
    );
    o.add(Op::read("workflows.validate", "Check a workflow").describe("Everything wrong with a definition or a saved workflow, per step, in plain words with a fix. `assume` adds things that will exist by the time it runs."), check);
    o.add(
        Op::read("workflows.versions", "List the versions of a workflow").describe(
            "Returns the latest 50 versions, newest first. The before filter only narrows that list.",
        ),
        |c: Ctx, i: WorkflowVersions| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| library::versions(db, &library::get(db, &ws, &i.id)?, i.before))
                as Result<Vec<Version>>
        },
    );
    o.add(
        Op::write("workflows.restore", "Go back to an earlier version").describe(
            "Restores one of the latest 50 versions as a new draft. What runs does not change until you publish.",
        ),
        |c: Ctx, i: WorkflowAt| async move {
            let ws = c.workspace()?.to_string();
            let by = hands::caller(&c, Part::Wrote).await;
            c.write(|tx| {
                if !hands::read_it(&c, true) {
                    library::get(tx, &ws, &i.id)?;
                    let def = library::definition(tx, &i.id, i.version)?;
                    step_ai::editing(&c, tx, Some(&i.id), &def, None)?;
                }
                library::restore_reviewed(tx, &ws, &i.id, i.version, i.revision, i.hash.as_deref(), by)
            })
        },
    );
    o.add(Op::read("workflows.diff", "Compare two versions").describe("What changed, in plain words, between two versions or between a saved version and changes not saved yet."), |c: Ctx, i: WorkflowDiffQuery| async move { compare(&c, i) });
    o.add(
        Op::new(Effect::Admin, "workflows.publish", "Publish a workflow").describe(
            "Make a version live, so its triggers start real runs. Send back the `hash` of the version as you saw it. Refused while anything is wrong with it.",
        )
        .facts_in(publish_facts)
        .shows_or(super::yes::publish)
        .ready(|c, v| async move {
            publishable(&c, &chausar_kernel::op::parse(v)?).await.map(|_| ())
        }),
        publish,
    );
    o.add(
        Op::write("workflows.pause", "Pause a workflow")
            .describe("Nothing starts it until it is published again. Runs already going finish.")
            .idempotent(),
        |c: Ctx, i: WorkflowPause| async move { switch(&c, &i.id, WorkflowEvent::Pause, i.revision) },
    );
    o.add(
        Op::write("workflows.archive", "Put a workflow away")
            .describe("Stops it and takes it off the list. Its versions and history are kept."),
        |c: Ctx, i: ById| async move { switch(&c, &i.id, WorkflowEvent::Archive, None) },
    );
    o.add(Op::write("workflows.unarchive", "Bring a workflow back"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| bring_back(tx, &ws, &i.id))
    });
    o.add(Op::write("workflows.duplicate", "Copy a workflow"), |c: Ctx, i: WorkflowDuplicate| async move {
        let ws = c.workspace()?.to_string();
        let (w, def, from) = c.read(|db| {
            let w = library::get(db, &ws, &i.id)?;
            let def = library::definition(db, &w.id, w.version)?;
            let from = library::hands_of(db, &w.id, w.version)?;
            Ok((w, def, from))
        })?;
        let title = i.title.unwrap_or_else(|| format!("{} copy", w.title));
        save_from(
            c,
            WorkflowSave {
                title: Some(title),
                description: Some(w.description),
                folder: w.folder,
                definition: Some(def),
                ..Default::default()
            },
            Some(from),
        )
        .await
    });
    o.add(
        Op::read("workflows.export", "Export a workflow")
            .describe("The workflow as one file to keep or share, with a list of what it needs. No secrets."),
        |c: Ctx, i: WorkflowGet| async move { export(&c, i) },
    );
    o.add(
        Op::write("workflows.import", "Import a workflow")
            .describe("Creates a draft from an exported file. Nothing runs until you publish it."),
        |c: Ctx, mut f: WorkflowFile| async move {
            if f.format != FORMAT || f.version != 1 {
                return Err(Error::invalid("This is not a workflow file that this Chausar can read.")
                    .recovery("Export it again from an up to date Chausar."));
            }
            crate::portable::reset_accounts(&mut f.definition);
            // Whoever wrote the file is not the owner until the owner has looked and published it.
            let mut from = vec![Hand::new("import", Part::Wrote, Autonomy::Prepare)];
            for who in &f.written_by {
                hands::join(&mut from, hands::package(Some(who)));
            }
            save_from(
                c,
                WorkflowSave {
                    title: Some(f.title),
                    description: Some(f.description),
                    definition: Some(f.definition),
                    origin: Some("import".into()),
                    ..Default::default()
                },
                Some(from),
            )
            .await
        },
    );
    o.add(
        Op::new(Effect::Delete, "workflows.remove", "Delete a workflow")
            .describe("Deletes an archived workflow with its versions. Its runs stay in the history.")
            .shows_or(
                |c: Ctx, v: Value| async move { removal_shown(&c, v["id"].as_str().unwrap_or_default()) },
            ),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            let agreed = c.agreed()?;
            c.write(|tx| {
                let w = library::get(tx, &ws, &i.id)?;
                if w.state != WorkflowState::Archived {
                    return Err(Error::conflict("Put it away first.")
                        .recovery("Archive the workflow, then delete it."));
                }
                // Exactly what the owner's yes named goes, or nothing.
                chausar_kernel::shown::hold_to_all(agreed.as_ref(), GONE, &gone(tx, &w)?)?;
                for t in trigger::of_workflow(tx, &w.id)? {
                    c.k.vault().remove_prefix(tx, &format!("hook:{}:", t.id))?;
                }
                tx.execute("DELETE FROM workflows WHERE id=?", [&w.id])?;
                tx.emit(chausar_kernel::NewEvent::new(
                    &ws,
                    "workflows",
                    "removed",
                    &w.id,
                    json!({"title": w.title}),
                ))?;
                Ok::<Done, Error>(DONE)
            })
        },
    );
}

/// What deleting a workflow takes away for good, named in the question and held to it.
const GONE: &str = "Gone for good";

/// A moment in words, in UTC.
fn day(ms: Ms) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%-d %B %Y, %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// The workflow with its saved versions, and each start with the address or key it is called by.
fn gone(c: &Connection, w: &Workflow) -> Result<Vec<chausar_kernel::shown::Item>> {
    let versions: i64 =
        c.query_row("SELECT COUNT(*) FROM workflow_versions WHERE workflow_id=?", [&w.id], |r| r.get(0))?;
    let mut out = vec![chausar_kernel::shown::Item {
        id: w.id.clone(),
        version: format!("{}:{}", w.revision, w.updated_at),
        name: w.title.clone(),
        detail: format!("the workflow and its {versions} saved versions"),
        ..Default::default()
    }];
    for t in trigger::of_workflow(c, &w.id)? {
        out.push(chausar_kernel::shown::Item {
            version: serde_json::to_string(&(&t.config, t.enabled)).unwrap_or_default(),
            name: format!("its start at step {}", t.node_id),
            detail: "with the address or key it is called by".into(),
            id: t.id,
            ..Default::default()
        });
    }
    Ok(out)
}

/// `workflows.remove`: its name, when it last ran, what stops with it, what goes for good, what stays.
fn removal_shown(c: &Ctx, id: &str) -> Result<Vec<chausar_kernel::shown::Shown>> {
    use chausar_kernel::shown::{self, Shown};
    let ws = c.workspace()?.to_string();
    c.read(|db| {
        let w = library::get(db, &ws, id)?;
        let (runs, last): (i64, Option<Ms>) = db.query_row(
            "SELECT COUNT(*), MAX(created_at) FROM workflow_runs WHERE workflow_id=?",
            [&w.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut out = vec![
            Shown::new("Workflow", w.title.clone()),
            Shown::new("Last ran", last.map_or_else(|| "Never".to_string(), day)),
        ];
        let mut q = db.prepare(
            "SELECT title FROM routines WHERE workspace_id=? AND state NOT IN ('removed','finished') AND instr(body, ?) > 0",
        )?;
        let routines: Vec<String> =
            q.query_map([&ws, &w.id], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
        for r in routines {
            out.push(Shown::new("Stops with it", format!("The routine \"{r}\" runs it and will fail from now on")));
        }
        out.extend(shown::all_of(GONE, &gone(db, &w)?, None)?);
        out.push(Shown::new("Stays", format!("Its {runs} runs stay in the history.")));
        Ok(out)
    })
}
