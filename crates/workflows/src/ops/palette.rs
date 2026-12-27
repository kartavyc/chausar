//! What the editor and agents need to build with: kinds of step, tools, and values to pick from.

use super::library::pick;
use crate::def::*;
use crate::engine::store;
use crate::graph::{Plan, layout};
use crate::shape::{self, OfferGroup, Shape};
use crate::validate::{Catalog, keyed};
use chausar_kernel::rusqlite::OptionalExtension;
use chausar_kernel::{Ctx, Effect, Empty, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowPalette {
    pub kinds: Vec<PaletteKind>,
    pub tools: Vec<PaletteTool>,
    /// Apps it could use: id, name and whether it is connected.
    pub connectors: Vec<PaletteConnector>,
    /// What can set a workflow off or be waited for, in words.
    pub events: Vec<crate::events::KnownEvent>,
    /// Event topics seen so far in this workspace.
    pub topics: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PaletteKind {
    pub kind: Kind,
    pub title: String,
    pub about: String,
    /// Settings of a new step.
    pub config: Value,
    /// JSON Schema of the settings.
    pub schema: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PaletteTool {
    pub name: String,
    pub title: String,
    pub about: String,
    pub effect: Effect,
    /// The first part of the name, such as `objects` or `gmail`.
    pub area: String,
    pub connector: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PaletteConnector {
    pub id: String,
    pub title: String,
    pub connected: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToolByName {
    pub name: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowTool {
    pub name: String,
    pub title: String,
    pub about: String,
    pub effect: Effect,
    pub fields: Vec<ToolField>,
    /// JSON Schema, for a form.
    pub input_schema: Value,
    pub output_schema: Option<Value>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ToolField {
    pub name: String,
    pub label: String,
    pub about: Option<String>,
    /// In plain words: text, a number, a list.
    #[serde(rename = "type")]
    pub kind: String,
    pub required: bool,
    pub options: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowValuesQuery {
    /// The saved workflow, for examples from its latest run.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub definition: Option<Definition>,
    /// The step that wants a value.
    pub node_id: String,
    /// Take examples from this run.
    #[serde(default)]
    pub run_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DefinitionOnly {
    pub definition: Definition,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CodeTry {
    pub code: String,
    #[serde(default)]
    pub input: Value,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CodeTried {
    pub result: Value,
    pub logs: Vec<String>,
}

pub fn kinds() -> Vec<PaletteKind> {
    fn of<T: JsonSchema>() -> Value {
        chausar_kernel::schema_ts::standalone::<T>()
    }
    Kind::ALL
        .into_iter()
        .map(|kind| {
            let (schema, config) = match kind {
                Kind::Trigger => (of::<TriggerConfig>(), json!({"on": "manual"})),
                Kind::Agent | Kind::Model => (of::<AgentConfig>(), json!({"prompt": ""})),
                Kind::Tool | Kind::Browser | Kind::Computer | Kind::Media => (of::<ToolConfig>(), json!({"tool": "", "input": {}})),
                Kind::Condition => (of::<ConditionConfig>(), json!({"rules": [{"value": "", "op": "eq", "to": ""}], "match": "all"})),
                Kind::Switch => (of::<SwitchConfig>(), json!({"value": "", "cases": [{"id": "a", "label": "First", "op": "eq", "to": ""}]})),
                Kind::Each => (of::<EachConfig>(), json!({"items": ""})),
                Kind::Wait => (of::<WaitConfig>(), json!({"for": "1d"})),
                Kind::Human => (of::<HumanConfig>(), json!({"question": "", "choices": [{"id": "approve", "label": "Approve"}, {"id": "decline", "label": "Decline"}]})),
                Kind::Transform => (of::<TransformConfig>(), json!({"value": {}})),
                Kind::Workflow => (of::<SubworkflowConfig>(), json!({"workflow_id": "", "input": {}})),
                Kind::Http => (of::<HttpConfig>(), json!({"method": "GET", "url": ""})),
                Kind::Code => (of::<CodeConfig>(), json!({"code": "return input;", "input": {}})),
                Kind::End => (of::<EndConfig>(), json!({})),
            };
            PaletteKind { kind, title: kind.title().into(), about: kind.about().into(), config, schema }
        })
        .collect()
}
async fn palette(ctx: Ctx, _: Empty) -> Result<WorkflowPalette> {
    let cat = Catalog::load(&ctx).await?;
    let ws = ctx.workspace()?.to_string();
    let mut tools: Vec<PaletteTool> = cat
        .tools
        .values()
        .filter(|t| t.spec.agent && !t.spec.name.starts_with("tools."))
        .map(|t| {
            let area = t.spec.name.split('.').next().unwrap_or_default().to_string();
            PaletteTool {
                name: t.spec.name.clone(),
                title: t.spec.title.clone(),
                about: t.spec.description.chars().take(240).collect(),
                effect: t.spec.effect,
                connector: cat.connectors.contains_key(&area) && !t.exact,
                area,
            }
        })
        .collect();
    tools.sort_by(|a, b| a.name.cmp(&b.name));
    let topics = ctx.read(|c| {
        let mut q = c.prepare("SELECT DISTINCT topic FROM events WHERE workspace_id=? ORDER BY topic")?;
        Ok(q.query_map([&ws], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
    })?;
    Ok(WorkflowPalette {
        kinds: kinds(),
        tools,
        connectors: cat
            .connectors
            .into_iter()
            .map(|(id, (title, connected))| PaletteConnector { id, title, connected })
            .collect(),
        events: crate::events::known(),
        topics,
    })
}
async fn tool(ctx: Ctx, i: ToolByName) -> Result<WorkflowTool> {
    let spec = ctx.tool(&i.name).await?;
    let s = Shape::new(spec.input_schema.clone(), true);
    let needed = s.required();
    let hidden = keyed(&spec);
    let fields = s
        .properties()
        .into_iter()
        .filter(|(n, _)| !(hidden && n == "key"))
        .map(|(name, p)| ToolField {
            label: shape::title_case(&name),
            about: p.describe(),
            kind: p.types().map_or_else(|| "anything".into(), |t| shape::words(&t)),
            required: needed.contains(&name),
            options: p.options(),
            name,
        })
        .collect();
    Ok(WorkflowTool {
        name: spec.name,
        title: spec.title,
        about: spec.description,
        effect: spec.effect,
        fields,
        input_schema: spec.input_schema,
        output_schema: spec.output_schema,
    })
}
async fn values(ctx: Ctx, i: WorkflowValuesQuery) -> Result<Vec<OfferGroup>> {
    let ws = ctx.workspace()?.to_string();
    let def = pick(&ctx, i.id.as_deref(), None, i.definition)?;
    let plan = Plan::new(def);
    let n = plan.find(&i.node_id).ok_or_else(|| Error::not_found("step", &i.node_id))?;
    let samples = ctx.read(|c| {
        let run = match (&i.run_id, &i.id) {
            (Some(r), _) => Some(super::runs::mine(c, &ws, r)?),
            (None, Some(id)) => c
                .query_row("SELECT * FROM workflow_runs WHERE workspace_id=? AND workflow_id=? ORDER BY state='done' DESC, created_at DESC LIMIT 1", [&ws, id], store::load_run)
                .optional()?,
            _ => None,
        };
        let mut out = Map::new();
        if let Some(r) = run {
            for s in store::steps(c, &r.id)? {
                if let Some(v) = s.output {
                    out.entry(s.node_id).or_insert(v);
                }
            }
            out.insert("trigger".into(), r.input);
        }
        Ok(out)
    })?;
    Ok(shape::offers(&plan, n, &Catalog::load(&ctx).await?, &samples))
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(Op::read("workflows.palette", "List what workflows are made of").describe("Every kind of step with the settings it takes, the tools a step can use, and the apps that can be connected. Read it before writing a definition."), palette);
    o.add(
        Op::read("workflows.tool", "Read what a tool needs")
            .describe("The inputs of one tool in plain words and as a schema."),
        tool,
    );
    o.add(
        Op::read("workflows.values", "List the values a step can use")
            .describe("What earlier steps hand on, with examples from the latest run."),
        values,
    );
    o.add(
        Op::read("workflows.layout", "Tidy up a workflow")
            .describe("The same definition with its steps placed neatly."),
        |_: Ctx, mut i: DefinitionOnly| async move {
            layout(&mut i.definition);
            Ok(i.definition)
        },
    );
    o.add(
        Op::read("workflows.code_try", "Try a piece of code")
            .describe("Run the JavaScript of a code step on an example, in the same sandbox.")
            .ui_only(),
        |_: Ctx, i: CodeTry| async move {
            let out = tokio::task::spawn_blocking(move || crate::code::run(&i.code, &i.input)).await??;
            Ok(CodeTried { result: out.result, logs: out.logs })
        },
    );
}
