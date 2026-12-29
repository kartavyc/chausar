//! A simple editor for a strict subset of workflows. A proposal has no power to listen,
//! replace a live version or see a key. The normal publish and vault operations do those.
use crate::def::{AgentConfig, Definition, HookCheck, HookFilter, TriggerConfig};
use crate::hands::{self, Part};
use crate::library::{self, Workflow, WorkflowSave};
use crate::machines::WorkflowState;
use crate::validate::{Catalog, Severity, validate};
use crate::{hooks, trigger};
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Actor, Ctx, Empty, Error, Ms, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

mod access;

const START: &str = "incoming_event";

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WebRoutineDraft {
    /// Include both fields when editing. Another person's newer draft wins.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub revision: Option<u32>,
    pub title: String,
    pub agent_id: String,
    /// Instructions only. Chausar supplies the untrusted event body separately.
    pub prompt: String,
    #[serde(default)]
    pub check: HookCheck,
    /// All must match. For an event type, use path "type".
    #[serde(default)]
    pub only: Vec<HookFilter>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WebRoutine {
    pub id: String,
    pub draft: WebRoutineDraft,
    pub version: u32,
    pub hash: String,
    pub state: WorkflowState,
    /// An older version can still be answering while the latest is a draft.
    pub unpublished: bool,
    pub path: String,
    pub last_at: Option<Ms>,
    pub enabled: bool,
    pub configured: bool,
}

impl WebRoutineDraft {
    fn definition(&self) -> Result<Definition> {
        let start = TriggerConfig::Webhook { check: self.check, dedupe: None, only: self.only.clone() };
        Ok(serde_json::from_value(json!({
            "nodes":[
              {"kind":"trigger","id":START,"config":start,"position":{"x":60,"y":100}},
              {"kind":"agent","id":"respond","config":{
                "agent_id":self.agent_id,"prompt":self.prompt,"context":"{{ trigger.body }}"
              },"position":{"x":400,"y":100}}
            ],
            "edges":[{"from":START,"to":"respond"}]
        }))?)
    }
    fn read(c: &Connection, w: &Workflow) -> Result<Option<Self>> {
        let def = library::definition(c, &w.id, w.version)?;
        let Some(TriggerConfig::Webhook { check, only, .. }) = def.node(START).and_then(|n| n.config().ok())
        else {
            return Ok(None);
        };
        let Some(AgentConfig { agent_id: Some(agent_id), prompt, .. }) =
            def.node("respond").and_then(|n| n.config().ok())
        else {
            return Ok(None);
        };
        let out = Self {
            id: Some(w.id.clone()),
            revision: Some(w.revision),
            title: w.title.clone(),
            agent_id,
            prompt,
            check,
            only,
        };
        // Moving nodes in the canvas does not change what they do. Any added step, retry,
        // connection, input or changed context must be reviewed in the full editor.
        let mut expected = out.definition()?;
        for n in &mut expected.nodes {
            if let Some(old) = def.node(&n.id) {
                n.position = old.position;
            }
        }
        Ok((expected == def).then_some(out))
    }
}

fn one(c: &Connection, w: &Workflow) -> Result<Option<WebRoutine>> {
    let Some(t) = trigger::of_workflow(c, &w.id)?.into_iter().find(|t| t.node_id == START) else {
        return Ok(None);
    };
    let Some(draft) = WebRoutineDraft::read(c, w)? else { return Ok(None) };
    // A draft can share a node ID with a live schedule. Its ticks are not deliveries
    // and the routine screen must not offer to pause the schedule.
    let (enabled, last_at) = match t.config {
        TriggerConfig::Webhook { .. } => (t.enabled, t.last_at),
        _ => (false, None),
    };
    Ok(Some(WebRoutine {
        draft,
        id: w.id.clone(),
        version: w.version,
        hash: library::hash_of(c, &w.id, w.version)?,
        state: w.state,
        unpublished: w.live_version.is_some_and(|v| v != w.version),
        path: format!("/hooks/{}", t.id),
        last_at,
        enabled,
        configured: hooks::configured(c, &t.id)?,
    }))
}

/// A chat can prepare a draft only in an owner's own conversation. Never trust a run ID,
/// sender or permission supplied in a model argument or an event.
async fn direct(ctx: &Ctx) -> Result<()> {
    if hands::is_owner(&ctx.actor) {
        return Ok(());
    }
    if let Actor::Agent { run_id, agent_id } = &ctx.actor {
        let run = ctx.call("runs.get", json!({"id":run_id})).await?;
        if run["kind"] == "chat"
            && run["actor"]["kind"] == "owner"
            && run["root_run_id"].as_str() == Some(run_id.as_str())
            && run["agent_id"].as_str() == Some(agent_id.as_str())
            && run["parent_run_id"].is_null()
            && run["depth"] == 0
        {
            return Ok(());
        }
    }
    Err(Error::invalid("Only the owner can request this from a direct chat."))
}

async fn draft(ctx: Ctx, i: WebRoutineDraft) -> Result<WebRoutine> {
    direct(&ctx).await?;
    let ws = ctx.workspace()?;
    if i.id.is_some() != i.revision.is_some() {
        return Err(Error::conflict("Open the latest draft before changing this routine."));
    }
    if i.title.trim().is_empty()
        || i.title.len() > 512
        || i.prompt.trim().is_empty()
        || i.prompt.len() > 16_384
        || i.agent_id.trim().is_empty()
        || crate::expr::is_template(&i.prompt)
        || crate::expr::is_template(&i.agent_id)
    {
        return Err(Error::invalid("Choose an agent and use a short name and plain instructions.")
            .recovery("The event is included automatically. Leave out template expressions."));
    }
    let mut definition = i.definition()?;
    let cat = Catalog::load(&ctx).await?;
    if !cat.agents.as_ref().is_some_and(|a| a.contains(&i.agent_id)) {
        return Err(
            Error::invalid("The agent chosen here is no longer there.").recovery("Choose another agent.")
        );
    }
    if let Some(p) = validate(&definition, &cat).into_iter().find(|p| p.severity == Severity::Error) {
        return Err(Error::invalid(p.message).recovery(p.fix));
    }
    let by = hands::caller(&ctx, Part::Wrote).await;
    ctx.write(|tx| {
        if let Some(id) = &i.id {
            let old = library::get(tx, ws, id)?;
            let Some(previous) = one(tx, &old)? else {
                return Err(Error::conflict("This routine now needs the full workflow editor."));
            };
            if old.state == WorkflowState::Archived
                || (previous.draft.agent_id != i.agent_id && !hands::is_owner(&ctx.actor))
            {
                return Err(Error::conflict("Open the latest draft before changing this routine."));
            }
            let saved = library::definition(tx, id, old.version)?;
            for n in &mut definition.nodes {
                if let Some(old) = saved.node(&n.id) {
                    n.position = old.position;
                }
            }
        }
        let start = TriggerConfig::Webhook { check: i.check, only: i.only, dedupe: None };
        let w = library::save(
            tx,
            ws,
            WorkflowSave {
                id: i.id,
                revision: i.revision,
                title: Some(i.title),
                definition: Some(definition),
                ..Default::default()
            },
            by,
            None,
        )?;
        // Never change a live listener here. Publishing installs the reviewed filters.
        if !trigger::of_workflow(tx, &w.id)?.iter().any(|t| t.node_id == START) {
            trigger::put(tx, &w, START, &start)?;
        }
        one(tx, &w)?.ok_or_else(|| Error::internal("missing incoming routine after save"))
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct WebhookExample {
    #[serde(default)]
    check: HookCheck,
    only: Vec<HookFilter>,
    /// A fictional JSON body. No URL, credentials or delivery ID are needed.
    example: String,
}

pub fn register(s: &mut Setup) {
    access::register(s);
    s.ops.add(
        Op::read("routines.webhook_preview", "Check webhook filters").ui_only().owner_only(),
        |ctx: Ctx, i: WebhookExample| async move {
            if !hands::is_owner(&ctx.actor) || ctx.approval().is_some() {
                return Err(Error::new(chausar_kernel::Code::Denied, "Only the owner can do this directly."));
            }
            ctx.workspace()?;
            hooks::preview(i.check, &i.only, &i.example)
        },
    );
    s.ops.add(
        Op::read("routines.webhooks", "List routines started by other apps").describe(
            "Drafts and live routines, including their version, filters and local path. No secrets.",
        ),
        |ctx: Ctx, _: Empty| async move {
            let ws = ctx.workspace()?;
            ctx.read(|c| {
                library::list(c, ws, false)?
                    .iter()
                    .filter_map(|w| one(c, w).transpose())
                    .collect::<Result<Vec<WebRoutine>>>()
            })
        },
    );
    s.ops.add(Op::write("routines.webhook_draft","Prepare a routine started by another app")
        .describe("On the owner's direct request, create or edit a draft only. Use agents.list for agent_id. Include id and revision from routines.webhooks when editing. Use plain prompt text. Event data is supplied separately. For an event type, use only: [{\"path\":\"type\",\"equals\":\"order.created\"}]. Use dotted object fields or JSON Pointer paths like /items/0/sku. Match text, numbers, booleans or explicit null exactly. Never request a secret or publish it. The owner reviews the draft under Routines."), draft);
}
