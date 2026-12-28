//! The install, resume, activate, pause and remove operations.

use super::plan::{self, Item, ItemKind, Plan};
use super::{InstallEvent, InstallMachine, lease};
use crate::format::Playbook;
use crate::{load, report::Report, store};
use chausar_kernel::{Ctx, Effect, Error, Op, Result, Setup, new_id};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Pending,
    Done,
    /// Its module is not in this engine yet, or it needs an item that is waiting.
    Waiting,
    Failed,
    Removed,
    /// Left in place on removal (record types keep their records).
    Kept,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    #[serde(flatten)]
    pub item: Item,
    pub status: ItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default)]
    pub active: bool,
    /// The hash of the exact version saved, for switching it on and off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// What the part looked like right after the playbook last saved it (`keep::stamp`). When it
    /// looks different now, a person changed it, and it stays as they left it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// Off until the owner turns it on themselves: they paused it, or an update added it.
    /// Switching the playbook on passes it by.
    #[serde(default)]
    pub held: bool,
    /// A person removed it after the install; it stays removed.
    #[serde(default)]
    pub removed_by_owner: bool,
    /// The package's newer version of a part the owner changed, offered beside it, not put in
    /// its place.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered: Option<Value>,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct Source {
    /// A playbook folder on this computer.
    #[serde(default)]
    pub path: Option<String>,
    /// Or its files by relative path.
    #[serde(default)]
    pub files: Option<BTreeMap<String, String>>,
}
impl Source {
    pub(crate) fn files(&self) -> Result<(BTreeMap<String, String>, Value)> {
        match (&self.path, &self.files) {
            (Some(p), _) => Ok((
                load::read_dir(&PathBuf::from(p)).map_err(Error::invalid)?,
                json!({"kind": "folder", "path": p}),
            )),
            (None, Some(f)) => Ok((f.clone(), json!({"kind": "files"}))),
            _ => Err(Error::invalid("Give a playbook folder or its files.")),
        }
    }
}

pub(crate) fn parse(files: &BTreeMap<String, String>) -> Result<Playbook> {
    let mut r = Report::default();
    // The checker keeps parsing after a broken section so it can explain all errors.
    // Never use that partial plan to preview, install or replace the owner's work.
    let mut pb = load::load(files, &mut r).filter(|_| r.errors() == 0).ok_or_else(|| {
        let first = r
            .problems
            .iter()
            .find(|p| p.level == crate::report::Level::Error)
            .map(|p| format!(" {}: {}", p.file, p.message))
            .unwrap_or_default();
        Error::invalid(format!("This playbook does not load.{first} Run playbooks.check for the full list."))
    })?;
    // A file cannot choose a local account, even if it knows a valid connection id.
    for p in &mut pb.manifest.parameters {
        if p.kind == crate::format::ParamKind::Connection {
            p.default = None;
        }
    }
    Ok(pb)
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct PreviewInput {
    #[serde(flatten)]
    pub source: Source,
    #[serde(default)]
    pub answers: BTreeMap<String, Value>,
}
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Preview {
    pub title: String,
    pub summary: String,
    pub plan: Plan,
    /// Questions still to answer, with the question text.
    pub questions: Vec<Value>,
    pub invalid: Vec<String>,
    /// Engine compatibility, from `requires.engine`.
    pub compatible: bool,
    /// What the author could not confirm from an official text, and why: the owner reads it
    /// before agreeing. Kept out of anything a customer reads.
    pub check_before_relying: Vec<String>,
    /// What the owner's yes covers: these files and these answers. Give it back to install;
    /// if anything changed since, installing refuses and asks for a new preview.
    pub fingerprint: String,
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct InstallInput {
    /// A listing on this server. Its exact files must still be offered when installation starts.
    #[serde(default)]
    pub shared_source: Option<String>,
    #[serde(flatten)]
    pub source: Source,
    pub answers: BTreeMap<String, Value>,
    /// The fingerprint of the preview the owner agreed to.
    pub fingerprint: String,
}
#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ById {
    pub installation: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct View {
    pub installation: String,
    pub playbook: String,
    pub version: String,
    pub title: String,
    pub state: String,
    pub explain: String,
    pub items: Vec<Placed>,
    /// Modules this engine lacks; their items wait and are made on resume once the module is in.
    pub waiting_for: Vec<String>,
    pub connections: Vec<plan::Connection>,
    pub first_delivery: Vec<String>,
    pub error: Option<String>,
    /// Its own rules that are not on now, each in words from the rule itself: said first.
    #[serde(default)]
    pub off: Vec<String>,
}

pub(crate) fn compatible(pb: &Playbook) -> bool {
    let Ok(req) = semver::VersionReq::parse(&pb.manifest.requires.engine) else { return false };
    semver::Version::parse(env!("CARGO_PKG_VERSION")).is_ok_and(|v| req.matches(&v))
}

pub(crate) fn items_of(inst: &store::Installation) -> Vec<Placed> {
    inst.items.iter().filter_map(|v| serde_json::from_value(v.clone()).ok()).collect()
}

fn save_items(c: &Ctx, id: &str, items: &[Placed], error: Option<&str>) -> Result<()> {
    let j = serde_json::to_string(items).map_err(Error::internal)?;
    c.write(|tx| {
        tx.execute(
            "UPDATE market_installations SET items=?1, error=?2, updated_at=max(?3, updated_at+1) WHERE id=?4",
            params![j, error, tx.now, id],
        )?;
        Ok(())
    })
}

fn advance(c: &Ctx, id: &str, e: InstallEvent, why: Option<&str>) -> Result<()> {
    c.write(|tx| {
        // Reviews use the timestamp as a revision, including when two writes share a clock tick.
        let updated_at: i64 =
            tx.query_row("SELECT updated_at FROM market_installations WHERE id=?1", [id], |r| r.get(0))?;
        tx.advance::<InstallMachine>(id, e, why)?;
        tx.execute(
            "UPDATE market_installations SET updated_at=max(updated_at, ?2) WHERE id=?1",
            params![id, updated_at.saturating_add(1)],
        )?;
        Ok(())
    })
}

fn created(items: &[Placed]) -> BTreeMap<String, String> {
    items
        .iter()
        .filter(|p| p.status == ItemStatus::Done)
        .filter_map(|p| p.id.clone().map(|i| (p.item.key.clone(), i)))
        .collect()
}

/// The id an owner's operation returned for what it made.
pub(crate) fn id_in(out: &Value) -> Option<String> {
    ["id", "name"].iter().find_map(|k| out.get(*k).and_then(Value::as_str).map(str::to_string))
}

/// The owner's connections, for questions of kind `connection`: `{connection_id, label, connector}`.
async fn connections(c: &Ctx) -> Vec<Value> {
    if c.k.ops().get("connections.list").is_none() {
        return vec![];
    }
    let v = c.call("connections.list", json!({})).await.unwrap_or_default();
    let list = v.get("connections").or(Some(&v)).and_then(Value::as_array).cloned().unwrap_or_default();
    list.iter()
        .filter(|x| x["state"].as_str().is_none_or(|s| s == "ready"))
        .filter(|x| x["belongs_to"].is_null() && x["orphaned"] != true)
        .map(|x| json!({"connection_id": x["id"], "label": x["label"], "connector": x["connector"], "account": x["account"]}))
        .collect()
}

/// For tests only: runs inside playbooks.install after the yes was checked, just before the files
/// are read, so a test can change them there.
#[doc(hidden)]
pub static BEFORE_READ: std::sync::Mutex<Option<fn()>> = std::sync::Mutex::new(None);

/// Under a yes: the bytes read now are exactly those the yes is tied to, both the content the kernel
/// bound and the digest on the line the owner read (`label`), or nothing is done (safety finding 70).
pub(crate) fn tied(
    agreed: Option<&chausar_kernel::Facts>,
    content: &str,
    label: &str,
    shown: &str,
) -> Result<()> {
    let Some(f) = agreed else { return Ok(()) };
    let line = f.shown.iter().find(|s| s.label == label).and_then(|s| s.digest.as_deref());
    if f.content.as_deref() == Some(content) && line == Some(shown) {
        return Ok(());
    }
    Err(Error::new(
        chausar_kernel::Code::Conflict,
        "The playbook's files are not the ones the owner said yes to.",
    )
    .recovery("Ask again, so the owner can read what is there now."))
}

/// Answers to `connection` questions that name no connection the owner has.
async fn unknown_connections(c: &Ctx, pb: &Playbook, answers: &BTreeMap<String, Value>) -> Vec<String> {
    // Without the connections module nothing can be checked here; using the connection checks it.
    if c.k.ops().get("connections.list").is_none() {
        return vec![];
    }
    let have = connections(c).await;
    pb.manifest
        .parameters
        .iter()
        .filter(|p| p.kind == crate::format::ParamKind::Connection)
        .filter_map(|p| {
            let a = answers.get(&p.id)?.as_str()?;
            (!have.iter().any(|h| h["connection_id"] == a))
                .then(|| format!("{}: there is no connection {a}; choose one of yours", p.id))
        })
        .collect()
}

/// Make every item not yet made, in order, saving after each. Stops at the first failure.
/// While a playbook is on, a workflow that only starts by hand (or from a routine) is published as
/// soon as it is saved and has nothing wrong with it. An install publishes nothing: what is not
/// switched on cannot be started by anybody (safety finding 69).
pub async fn settle(c: &Ctx, op: &str, input: &Value, out: &Value) {
    if op != "workflows.save" {
        return;
    }
    let nodes = input.pointer("/definition/nodes").and_then(Value::as_array).cloned().unwrap_or_default();
    let by_hand = nodes
        .iter()
        .filter(|n| n.get("kind").and_then(Value::as_str) == Some("trigger"))
        .all(|n| n.pointer("/config/on").and_then(Value::as_str) == Some("manual"));
    let clean = !out
        .get("problems")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|p| p.get("severity").and_then(Value::as_str) == Some("error"));
    if let (true, true, Some(id)) = (by_hand, clean, id_in(out)) {
        let _ = c.call("workflows.publish", json!({"id": id, "hash": out["hash"]})).await;
    }
}

async fn make(c: &Ctx, inst: &str, items: &mut [Placed]) -> std::result::Result<(), String> {
    for i in 0..items.len() {
        if matches!(items[i].status, ItemStatus::Done | ItemStatus::Removed | ItemStatus::Kept) {
            continue;
        }
        let op = items[i].item.op.clone();
        if c.k.ops().get(&op).is_none() {
            let m = crate::check::tools::module_of(&op).unwrap_or("unknown").to_string();
            items[i].status = ItemStatus::Waiting;
            items[i].note = Some(format!("Waits for the {m} module."));
            items[i].item.missing_module = Some(m);
            continue;
        }
        let input = match plan::resolve_refs(&items[i].item.input, &created(items), inst) {
            Ok(v) => v,
            Err(why) => {
                items[i].status = ItemStatus::Waiting;
                items[i].note = Some(format!("Waits until {why}."));
                continue;
            }
        };
        match c.call(&op, crate::check::probe::no_nulls(input)).await {
            Ok(out) => {
                items[i].status = ItemStatus::Done;
                items[i].id = id_in(&out);
                items[i].hash = out.get("hash").and_then(Value::as_str).map(str::to_string);
                items[i].note = None;
                items[i].item.missing_module = None;
                if let Some(id) = items[i].id.clone() {
                    items[i].base = super::keep::stamp(c, items[i].item.kind, &id).await;
                }
                let _ = save_items(c, inst, items, None);
            }
            Err(e) => {
                items[i].status = ItemStatus::Failed;
                items[i].note = Some(e.message.clone());
                let msg = format!("{} could not be made: {}", items[i].item.title, e.message);
                let _ = save_items(c, inst, items, Some(&msg));
                return Err(msg);
            }
        }
    }
    let _ = save_items(c, inst, items, None);
    Ok(())
}

pub(crate) fn view(c: &Ctx, id: &str) -> Result<View> {
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| store::get(db, &ws, id))?;
    let mut items = items_of(&inst);
    // What is on is read from what IS on, not from what was installed.
    let live = super::keep::policies(c);
    let mut off = vec![];
    for p in items.iter_mut().filter(|p| p.item.kind == ItemKind::Permission && p.status == ItemStatus::Done)
    {
        let Some(id) = &p.id else { continue };
        match live.get(id) {
            Some(pol) => {
                p.active = pol.enabled;
                if !pol.enabled && inst.state == "active" {
                    off.push(format!(
                        "This rule of its own is off: {}",
                        chausar_kernel::policy::describe(pol.rule, &pol.scope, &pol.limits)
                    ));
                }
            }
            None => {
                p.active = false;
                if inst.state == "active" {
                    off.push("One of its own rules was removed in Permissions; it is not in force.".into());
                }
            }
        }
    }
    let mut waiting_for: Vec<String> = items.iter().filter_map(|p| p.item.missing_module.clone()).collect();
    waiting_for.sort();
    waiting_for.dedup();
    let (connections, first_delivery) = match parse(&inst.files) {
        Ok(pb) => {
            let p = plan::plan(&c.k, &pb, &inst.answers.clone().into_iter().collect());
            (p.connections, p.first_delivery)
        }
        Err(_) => (vec![], vec![]),
    };
    let explain = <InstallMachine as chausar_kernel::machine::Machine>::parse(&inst.state)
        .map(<InstallMachine as chausar_kernel::machine::Machine>::explain)
        .unwrap_or("")
        .to_string();
    Ok(View {
        installation: inst.id,
        playbook: inst.ref_id,
        version: inst.version,
        title: inst.title,
        state: inst.state,
        explain,
        items,
        waiting_for,
        connections,
        first_delivery,
        error: inst.error,
        off,
    })
}

async fn run_install(c: &Ctx, id: &str) -> Result<View> {
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| store::get(db, &ws, id))?;
    let mut items = items_of(&inst);
    match make(c, id, &mut items).await {
        Ok(()) => advance(c, id, InstallEvent::Finish, None)?,
        Err(e) => advance(c, id, InstallEvent::Fail, Some(&e))?,
    }
    view(c, id)
}

/// Switch items on (`on`) or off, for activate and pause.
async fn switch(c: &Ctx, id: &str, on: bool) -> Result<Vec<String>> {
    let ws = c.workspace()?.to_string();
    let inst = c.read(|db| store::get(db, &ws, id))?;
    let mut items = items_of(&inst);
    let live = super::keep::policies(c);
    let mut problems = Vec::new();
    for p in items.iter_mut().filter(|p| p.status == ItemStatus::Done) {
        let Some(item_id) = p.id.clone() else { continue };
        // What a person changed after the install stays as they left it: a part they removed
        // stays removed, one they paused while the playbook was on stays paused.
        if super::keep::reading(p.item.kind).switches {
            match super::keep::live(c, p.item.kind, &item_id).await {
                None => {
                    p.status = ItemStatus::Removed;
                    p.removed_by_owner = true;
                    p.active = false;
                    p.note = Some("You removed it, so it stays removed.".into());
                    continue;
                }
                Some(l) if !on && l.on == Some(false) => {
                    if inst.state == "active" {
                        p.held = true;
                    }
                    p.active = false;
                    continue;
                }
                Some(_) if on && p.held => continue,
                Some(l) if !on && l.on == Some(true) => p.held = false,
                Some(_) => {}
            }
        }
        let call = match p.item.kind {
            // Switched on, its agents work by its skills (`yes::activate` says them whole).
            ItemKind::Skill if on => super::keep::skill_waiting(c, p)
                .await
                .map(|v| ("skills.accept", json!({"id": item_id, "version": v}))),
            ItemKind::Permission => {
                // Only on or off changes: the rule stays exactly as the owner has it now.
                // A removed one is never made again here (it was passed by above).
                let Some(l) = live.get(&item_id) else { continue };
                let policy = json!({"title": l.title, "rule": l.rule, "scope": l.scope, "limits": l.limits, "enabled": on});
                Some(("permissions.save", json!({"id": item_id, "policy": policy})))
            }
            k => k.activation().map(|(a, b)| {
                let mut input = json!({"id": item_id});
                // Switching on names the exact version that was saved and shown.
                if let (true, Some(h)) = (on, &p.hash) {
                    input["hash"] = json!(h);
                }
                (if on { a } else { b }, input)
            }),
        };
        let Some((op, input)) = call else { continue };
        match c.call(op, input).await {
            Ok(_) => p.active = on,
            Err(e) => problems.push(format!("{}: {}", p.item.title, e.message)),
        }
    }
    save_items(c, id, &items, None)?;
    Ok(problems)
}

pub fn register(s: &mut Setup) {
    s.machine::<InstallMachine>();
    s.ops.add(
        Op::read("playbooks.preview", "Preview a playbook")
            .describe("Everything installing would create, the permissions it asks for, what it does outside Chausar, the connections it needs, the questions still to answer and the first-delivery checklist. Nothing is changed."),
        |c: Ctx, i: PreviewInput| async move {
            let (files, _) = i.source.files()?;
            let pb = parse(&files)?;
            let p = plan::plan(&c.k, &pb, &i.answers);
            let (missing, mut invalid) = plan::answers_problems(&pb, &i.answers);
            invalid.extend(unknown_connections(&c, &pb, &i.answers).await);
            let have = connections(&c).await;
            let questions = pb
                .manifest
                .parameters
                .iter()
                .filter(|x| missing.contains(&x.id))
                .map(|x| {
                    let mut q = json!({"id": x.id, "question": x.question, "help": x.help, "kind": x.kind, "options": x.options});
                    if x.kind == crate::format::ParamKind::Connection {
                        q["choices"] = json!(have);
                    }
                    q
                })
                .collect();
            Ok(Preview {
                title: pb.manifest.title.clone(),
                summary: pb.manifest.summary.clone(),
                compatible: compatible(&pb),
                check_before_relying: pb.business.check_before_relying.clone(),
                plan: p,
                questions,
                invalid,
                fingerprint: super::grants::fingerprint(&files, &i.answers),
            })
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.install", "Install a playbook")
            // A yes covers this package and these answers and nothing else: if the files or the
            // folder change before it runs, it does not run.
            .facts(|input| {
                let mut f = chausar_kernel::Facts::default();
                if let Ok(i) = serde_json::from_value::<InstallInput>(input.clone())
                    && let Ok((files, _)) = i.source.files() {
                        f.content = Some(super::grants::fingerprint(&files, &i.answers));
                    }
                f
            })
            .shows_or(super::yes::install)
            .describe("Create the playbook's record types, skills, agents, workflows, routines, dashboards and permissions through their owners' operations, all paused. Items whose module is missing wait and are made on resume. Nothing runs until playbooks.activate.")
            .timeout(300),
        |c: Ctx, i: InstallInput| async move {
            // Under the owner's yes to everything shown, its parts are made as the owner; asked
            // by someone else without one, each part asks again.
            let agreed = c.agreed()?;
            let c = crate::catalog::hands(&c);
            let ws = c.workspace()?.to_string();
            if let Some(hook) = *BEFORE_READ.lock().unwrap_or_else(|e| e.into_inner()) {
                hook();
            }
            // Read once; everything below uses these bytes and no others.
            let (files, mut source) = i.source.files()?;
            // What is installed is what was previewed: the same files and the same answers.
            let now = super::grants::fingerprint(&files, &i.answers);
            if now != i.fingerprint {
                return Err(Error::new(chausar_kernel::Code::Conflict, "The playbook or the answers changed since the preview the owner agreed to.")
                    .recovery("Preview it again and agree to what it shows now."));
            }
            tied(agreed.as_ref(), &now, "Playbook", &now)?;
            let pb = parse(&files)?;
            let refusals = super::grants::problems(&c.k, &pb);
            if !refusals.is_empty() {
                return Err(Error::new(chausar_kernel::Code::Denied, format!(
                    "This playbook asks for more than a playbook may: {}",
                    refusals.iter().map(|r| r.2.clone()).collect::<Vec<_>>().join(" ")
                )).data(json!({"refusals": refusals.iter().map(|r| json!({"file": r.0, "path": r.1, "message": r.2})).collect::<Vec<_>>()})));
            }
            if !compatible(&pb) {
                return Err(Error::invalid(format!(
                    "This playbook needs engine {}; this engine is {}.",
                    pb.manifest.requires.engine,
                    env!("CARGO_PKG_VERSION")
                )));
            }
            let (missing, mut invalid) = plan::answers_problems(&pb, &i.answers);
            invalid.extend(unknown_connections(&c, &pb, &i.answers).await);
            if !missing.is_empty() {
                return Err(Error::missing("answers", format!("Answer these first: {}.", missing.join(", ")))
                    .data(json!({"need": "answers", "missing": missing})));
            }
            if !invalid.is_empty() {
                return Err(Error::invalid(format!("These answers need fixing: {}.", invalid.join("; "))));
            }
            let p = plan::plan(&c.k, &pb, &i.answers);
            let items: Vec<Placed> = p
                .items
                .into_iter()
                .map(|item| Placed {
                    item,
                    status: ItemStatus::Pending,
                    id: None,
                    note: None,
                    active: false,
                    hash: None,
                    base: None,
                    held: false,
                    removed_by_owner: false,
                    offered: None,
                })
                .collect();
            let id = new_id("ins");
            let _lease = lease::acquire(&c, &id, true)?;
            let files_j = serde_json::to_string(&files).map_err(Error::internal)?;
            let answers: Map<String, Value> = i.answers.into_iter().collect();
            c.write(|tx| {
                if let Some(ref listing) = i.shared_source {
                    source = crate::catalog::community::playbook(tx, listing, &files)?;
                }
                tx.execute(
                    "INSERT INTO market_installations(id, workspace_id, kind, ref_id, version, title, state, source, files, base_files, answers, items, created_at, updated_at)
                     VALUES (?1, ?2, 'playbook', ?3, ?4, ?5, 'installing', ?6, ?7, ?7, ?8, ?9, ?10, ?10)",
                    params![
                        id, ws, pb.manifest.id, pb.manifest.version, pb.manifest.title,
                        source.to_string(), files_j, Value::Object(answers).to_string(),
                        serde_json::to_string(&items).unwrap_or_default(), tx.now
                    ],
                )?;
                Ok(())
            })?;
            run_install(&c, &id).await
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.resume", "Carry on installing")
            .describe("Carry on a half-finished install, or make the items that were waiting for a module.")
            .shows_or(super::yes::resume)
            .timeout(300),
        |c: Ctx, i: ById| async move {
            let _lease = lease::existing(&c, &i.installation, true)?;
            advance(&c, &i.installation, InstallEvent::Resume, None)?;
            run_install(&c, &i.installation).await
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.activate", "Switch a playbook on")
            .describe("Publish its workflows, resume its routines and turn its permissions on.")
            .shows_or(super::yes::activate),
        |c: Ctx, i: ById| async move {
            let c = crate::catalog::hands(&c);
            let _lease = lease::existing(&c, &i.installation, true)?;
            // Looked at before anything is switched: one that is on already is left as it is.
            let ws = c.workspace()?.to_string();
            let inst = c.read(|db| store::get(db, &ws, &i.installation))?;
            if !matches!(inst.state.as_str(), "installed" | "paused") {
                return Err(Error::new(
                    chausar_kernel::Code::NotAllowedNow,
                    "Only a finished install that is not on can be switched on.",
                ));
            }
            let problems = switch(&c, &i.installation, true).await?;
            if !problems.is_empty() {
                let _ = switch(&c, &i.installation, false).await;
                return Err(Error::invalid(format!("Not switched on: {}.", problems.join("; "))));
            }
            advance(&c, &i.installation, InstallEvent::Activate, None)?;
            view(&c, &i.installation)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.pause", "Pause a playbook").describe(
            "Pause its workflows and routines and turn its permissions off. Records are untouched.",
        ),
        |c: Ctx, i: ById| async move {
            let _lease = lease::existing(&c, &i.installation, true)?;
            let problems = switch(&c, &i.installation, false).await?;
            advance(&c, &i.installation, InstallEvent::Pause, None)?;
            let mut v = view(&c, &i.installation)?;
            if !problems.is_empty() {
                v.error = Some(problems.join("; "));
            }
            Ok(v)
        },
    );
    s.ops.add(
        Op::new(Effect::Admin, "playbooks.remove", "Remove a playbook")
            .describe("Undo an install, finished or not: take away the agents, workflows, routines, dashboards, skills and permissions it made, newest first. Record types and records are kept.")
            .timeout(300)
            .shows_or(super::yes::remove),
        |c: Ctx, i: ById| async move {
            let _lease = lease::existing(&c, &i.installation, true)?;
            let ws = c.workspace()?.to_string();
            // Exactly the parts the yes named, as they were then, or nothing goes.
            let was = c.read(|db| store::get(db, &ws, &i.installation))?;
            let now = super::yes::removal_items(&c, &was).await;
            chausar_kernel::shown::hold_to_all(c.agreed()?.as_ref(), super::yes::TAKEN_AWAY, &now)?;
            advance(&c, &i.installation, InstallEvent::Remove, None)?;
            let inst = c.read(|db| store::get(db, &ws, &i.installation))?;
            let mut items = items_of(&inst);
            let mut failed = None;
            for p in items.iter_mut().rev() {
                if p.status != ItemStatus::Done {
                    if matches!(p.status, ItemStatus::Pending | ItemStatus::Waiting | ItemStatus::Failed) {
                        p.status = ItemStatus::Removed;
                    }
                    continue;
                }
                let (Some(op), Some(item_id)) = (p.item.kind.removal(), p.id.clone()) else {
                    p.status = ItemStatus::Kept;
                    continue;
                };
                match c.call(op, json!({"id": item_id})).await {
                    Ok(_) => p.status = ItemStatus::Removed,
                    Err(e) => {
                        failed = Some(format!("{} could not be removed: {}", p.item.title, e.message));
                        break;
                    }
                }
            }
            save_items(&c, &i.installation, &items, failed.as_deref())?;
            match failed {
                None => advance(&c, &i.installation, InstallEvent::Done, None)?,
                Some(e) => advance(&c, &i.installation, InstallEvent::Fail, Some(&e))?,
            }
            view(&c, &i.installation)
        },
    );
    s.ops.add(Op::read("playbooks.installed", "Installed playbooks"), |c: Ctx, _i: Value| async move {
        let ws = c.workspace()?.to_string();
        let list = c.read(|db| store::list(db, &ws, Some("playbook")))?;
        Ok(json!({"installations": list.into_iter().map(|x| json!({
            "installation": x.id, "playbook": x.ref_id, "version": x.version, "title": x.title,
            "shared_source": x.source["shared_source"],
            "state": x.state, "error": x.error, "updated_at": x.updated_at,
        })).collect::<Vec<_>>()}))
    });
    s.ops.add(Op::read("playbooks.installation", "One installed playbook"), |c: Ctx, i: ById| async move {
        view(&c, &i.installation)
    });
}
