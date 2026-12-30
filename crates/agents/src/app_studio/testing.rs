//! The only executable part of a test is our fixed set of preview actions. Resolve the
//! project from the live chat, never from a path or blueprint supplied by the agent.
mod simulation;

use super::{blueprint, bound_chat, busy, history, restore, stale, tree};
use crate::{agent, conversation, only, run, toolbox};
use chausar_files::{
    Store, blocking,
    model::{File, FileState},
    paths::RelPath,
};
use chausar_kernel::{Actor, Code, Ctx, Error, Op, Result, Setup};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const TOOL: &str = "app_studio.test";
const MARKER: &str = "project.godot";

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
enum AppTestStep {
    Increment {
        block_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        times: Option<u8>,
    },
    Decrement {
        block_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        times: Option<u8>,
    },
    Type {
        block_id: String,
        text: String,
    },
    PressKey {
        block_id: String,
        key: AppTestKey,
    },
    Toggle {
        block_id: String,
    },
    Choose {
        block_id: String,
        value: String,
    },
    AddItem {
        block_id: String,
        label: String,
    },
    ToggleItem {
        block_id: String,
        index: u32,
    },
    PressAction {
        block_id: String,
    },
}

#[derive(Deserialize, Serialize, JsonSchema)]
enum AppTestKey {
    Enter,
    ArrowUp,
    ArrowDown,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
enum AppTestAssertion {
    StateEquals { state_key: String, expected: Value },
    ListLength { state_key: String, expected: u32 },
    ListDoneCount { state_key: String, expected: u32 },
    MetricEquals { block_id: String, expected: String },
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct AppTestFile {
    id: String,
    version: u32,
    sha256: String,
}

impl From<&File> for AppTestFile {
    fn from(file: &File) -> Self {
        Self { id: file.id.clone(), version: file.version, sha256: file.sha256.clone() }
    }
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct AppTestSource {
    app: AppTestFile,
    metadata: AppTestFile,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct AppStudioTestIn {
    /// Omit in the project's own chat. Required for a person.
    slug: Option<String>,
    /// Pass the source returned by inspection to refuse a newer or replaced project.
    source: Option<AppTestSource>,
    /// Choose one saved check, or provide your own steps and optional assertions.
    check_id: Option<String>,
    steps: Option<Vec<AppTestStep>>,
    assertions: Option<Vec<AppTestAssertion>>,
    /// May shorten the two-second simulation limit.
    max_duration_ms: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct AppStudioTestReport {
    slug: String,
    runtime: String,
    source: Option<AppTestSource>,
    /// unavailable, ready, passed, failed, steps_completed, empty or time_limit.
    status: String,
    /// Only a simulation can have a result. Inspection and unavailable runtimes never do.
    result: Option<Value>,
    controls: Option<Value>,
    checks: Option<Value>,
    reason: Option<String>,
    recovery: Option<String>,
}

fn denied() -> Error {
    Error::new(Code::Denied, "This piece of work may not use that tool.")
}

fn invalid() -> Error {
    Error::invalid("This app cannot be tested in App Studio.")
        .recovery("Check the project and app files in Files, or try a local sample app.")
}

struct Caller {
    slug: String,
    chat: Option<String>,
}

fn caller(c: &Ctx, db: &Connection, requested: Option<&str>) -> Result<Caller> {
    let ws = c.workspace()?;
    if c.is_local_script() || c.approval().is_some() {
        return Err(denied());
    }
    match &c.actor {
        Actor::Owner | Actor::Person { .. } => {
            let slug = requested.filter(|s| history::valid_slug(s)).ok_or_else(invalid)?;
            Ok(Caller { slug: slug.into(), chat: None })
        }
        Actor::Agent { agent_id, run_id } => {
            let turn = run::in_workspace(db, ws, run_id).map_err(|_| denied())?;
            if turn.agent_id != *agent_id
                || turn.kind != run::RunKind::Chat
                || turn.parent_run_id.is_some()
                || turn.task_id.is_some()
                || !matches!(turn.actor, Actor::Owner | Actor::Person { .. })
                || !run::holds(db, run_id, turn.turn)?
            {
                return Err(denied());
            }
            let agent = agent::in_workspace(db, ws, agent_id)?;
            if agent.state != agent::AgentState::Active
                || [TOOL, "files.read", "files.get"].iter().any(|name| {
                    !only::within(turn.tools.as_deref(), name)
                        || !toolbox::profile_allows(&agent.profile.tools, name)
                })
            {
                return Err(denied());
            }
            let chat = conversation::in_workspace(db, ws, &turn.conversation_id)?;
            let slug = &chat.about.as_ref().ok_or_else(denied)?.id;
            if !history::valid_slug(slug)
                || requested.is_some_and(|s| s != slug)
                || chat.agent_ids != [agent_id.as_str()]
                || chat.state != conversation::ConversationState::Open
                || bound_chat(db, ws, slug, &chat.id).is_err()
            {
                return Err(denied());
            }
            Ok(Caller { slug: slug.clone(), chat: Some(chat.id) })
        }
        _ => Err(denied()),
    }
}

async fn file(c: &Ctx, slug: &str, name: &str) -> Result<Option<File>> {
    let path = format!("{}/{name}", tree::folder(slug));
    let file: File = match c.call("files.get", json!({"path":path})).await {
        Ok(v) => serde_json::from_value(v)?,
        Err(e) if e.code == Code::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    if file.path != path
        || file.workspace_id != c.workspace()?
        || file.state != FileState::Live
        || file.draft
        || file.withheld.is_some()
    {
        return Err(invalid());
    }
    Ok(Some(file))
}

async fn read(c: &Ctx, file: &File, limit: u64) -> Result<String> {
    if file.size > limit {
        return Err(invalid());
    }
    let value = c.call("files.read", json!({"path":file.path, "version":file.version})).await?;
    let text = value["text"].as_str().ok_or_else(invalid)?;
    if value["file"]["id"] != file.id || history::digest(text.as_bytes()) != file.sha256 {
        return Err(stale(file.version));
    }
    Ok(text.into())
}

fn unavailable(slug: String, godot: bool) -> AppStudioTestReport {
    let (runtime, reason, recovery) = if godot {
        ("godot", "Godot is unavailable in App Studio. No test ran.", "Open this project in Godot to try it.")
    } else {
        (
            "external",
            "App Studio cannot test this kind of project. No test ran.",
            "Open this project in its own app to try it.",
        )
    };
    AppStudioTestReport {
        slug,
        runtime: runtime.into(),
        status: "unavailable".into(),
        reason: Some(reason.into()),
        recovery: Some(recovery.into()),
        source: None,
        result: None,
        controls: None,
        checks: None,
    }
}

async fn test(c: Ctx, i: AppStudioTestIn) -> Result<AppStudioTestReport> {
    let Caller { slug, chat } = c.read(|db| caller(&c, db, i.slug.as_deref()))?;
    // An imported folder need not contain either of the two managed JSON files.
    // The marker is only a file identity. Never read a script or look for a host executable.
    let godot = file(&c, &slug, MARKER).await?.is_some();
    let Some(metadata) = file(&c, &slug, tree::PROJECT).await? else {
        return if godot && i.source.is_none() { Ok(unavailable(slug, true)) } else { Err(invalid()) };
    };
    let meta: Value =
        serde_json::from_str(&read(&c, &metadata, history::MAX_METADATA).await?).map_err(|_| invalid())?;
    if meta["schemaVersion"].as_u64() != Some(1)
        || meta["slug"] != slug
        || chat.as_ref().is_some_and(|id| meta["conversationId"].as_str() != Some(id.as_str()))
    {
        return Err(invalid());
    }
    if godot || meta["runtime"] != "declarative" {
        if i.source.is_some() {
            return Err(stale(metadata.version));
        }
        if godot || meta["runtime"] == "godot" {
            return Ok(unavailable(slug, true));
        }
        return if meta["runtime"] == "external" { Ok(unavailable(slug, false)) } else { Err(invalid()) };
    }
    let app = file(&c, &slug, tree::APP).await?.ok_or_else(invalid)?;
    let source = AppTestSource { app: (&app).into(), metadata: (&metadata).into() };
    if i.source.as_ref().is_some_and(|s| s != &source) {
        return Err(stale(app.version));
    }
    let raw = read(&c, &app, history::MAX_BLUEPRINT).await?;
    if chat.is_some() {
        blueprint::check_model_input(&raw, "")?;
    }
    let bp = blueprint::parse(&raw).map_err(|_| invalid())?;
    let mut report = AppStudioTestReport {
        slug: slug.clone(),
        runtime: "declarative".into(),
        status: "ready".into(),
        source: Some(source),
        result: None,
        reason: None,
        recovery: None,
        controls: None,
        checks: None,
    };
    let mut checks = bp["checks"].as_array().cloned().unwrap_or_default();
    for (index, check) in checks.iter_mut().enumerate() {
        let id = check["id"].as_str().unwrap_or("").trim();
        check["id"] = if id.is_empty() { json!(format!("check_{}", index + 1)) } else { json!(id) };
    }
    let check = match (i.check_id, i.steps, i.assertions) {
        (None, None, None) => {
            report.controls = Some(bp["blocks"].clone());
            report.checks = Some(json!(
                checks.iter().map(|v| json!({"id":v["id"], "name":v["name"]})).collect::<Vec<_>>()
            ));
            None
        }
        (Some(id), None, None) => Some(checks.into_iter().find(|v| v["id"] == id).ok_or_else(bad_steps)?),
        (None, steps, assertions) => {
            let check = json!({"name":"custom", "steps":steps.unwrap_or_default(), "assertions":assertions.unwrap_or_default()});
            let text = check.to_string();
            if chat.is_some() {
                blueprint::check_model_input(&text, "")?;
            }
            if !blueprint::check(&check) || text.len() > history::MAX_BLUEPRINT as usize {
                return Err(bad_steps());
            }
            Some(check)
        }
        _ => return Err(bad_steps()),
    };
    if let Some(check) = check {
        let (status, result) = simulation::run(&bp, &check, i.max_duration_ms.unwrap_or(2000).min(2000));
        report.status = status.into();
        report.result = Some(result);
    }

    // Recheck the project and the authority of this turn together before releasing the result.
    blocking(move || {
        let ws = c.workspace()?;
        let roots = Store::new(c.k.clone()).roots(ws)?;
        let marker = RelPath::parse(&format!("{}/{MARKER}", tree::folder(&slug)))?;
        c.write(|tx| {
            if c.cancel.is_cancelled() || caller(&c, tx, Some(&slug))?.chat != chat {
                return Err(denied());
            }
            if let Some(linked) = meta["conversationId"].as_str().filter(|id| !id.is_empty()) {
                bound_chat(tx, ws, &slug, linked).map_err(|_| invalid())?;
            }
            if let Actor::Agent { run_id, .. } = &c.actor
                && !crate::access::run_is_allowed(tx, &run::in_workspace(tx, ws, run_id)?)?
            {
                return Err(denied());
            }
            if restore::pending(tx, ws, &slug)?.is_some() {
                return Err(busy());
            }
            if roots.resolve(&marker)?.disk.try_exists()?
                || !history::current_file(tx, ws, &roots, &metadata)?
                || !history::current_file(tx, ws, &roots, &app)?
            {
                return Err(stale(app.version));
            }
            Ok(report)
        })
    })
    .await
}

fn bad_steps() -> Error {
    Error::invalid("Choose a saved check or up to 50 steps and 50 expected results.")
        .recovery("Check the control names and try fewer steps.")
}

pub(super) fn register(setup: &mut Setup) {
    setup.ops.add(
        Op::read(TOOL, "Test a saved app")
            .discover_when(|c| {
                matches!(c.actor, Actor::Owner | Actor::Person { .. })
                    || c.read(|db| caller(c, db, None)).is_ok()
            })
            .shows_or(|_, _| async { Err(denied()) })
            .describe(
                "In the current App Studio chat, inspect with {}. Pass the returned source with check_id \
                 or steps and optional assertions. Simulate pointer and keyboard actions on local controls \
                 (blockId, zero-based visible row index, Enter or arrow keys), at most 50 steps and 2 seconds. \
                 Only passed verifies expectations. Never runs code or native projects.",
            ),
        test,
    );
}
