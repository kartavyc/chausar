//! Everything wrong with a definition, step by step, in words the owner can act on.

mod settings;
mod tools;
mod values;

pub use values::texts;

use crate::def::*;
use crate::graph::Plan;
use chausar_kernel::{Ctx, Effect, ToolSpec};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowProblem")]
pub struct Problem {
    /// The step it is about. Empty for the workflow as a whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// Which setting of the step, such as `input.title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
    /// Errors stop it from going live. Warnings do not.
    pub severity: Severity,
    pub code: ProblemCode,
    pub message: String,
    /// What to do about it.
    pub fix: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProblemSeverity")]
pub enum Severity {
    Error,
    Warning,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "WorkflowProblemCode")]
pub enum ProblemCode {
    NoStart,
    BadId,
    BadEdge,
    BadSettings,
    MissingInput,
    UnknownInput,
    WrongType,
    Unreachable,
    UnknownTool,
    OwnerOnly,
    NotConnected,
    Circle,
    CrossesLoop,
    EmptyLoop,
    NotRunYet,
    MayBeEmpty,
    UnknownValue,
    /// What it looks for can never be there.
    NeverHappens,
    BadExpression,
    BadSchedule,
    UnknownWorkflow,
    UnknownAgent,
    NoPath,
    /// Which tool, agent, connection or workflow it reaches is filled in while it runs.
    ChosenLater,
}

/// What the rest of Chausar offers right now.
#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub tools: HashMap<String, Tool>,
    /// id to title.
    pub workflows: BTreeMap<String, String>,
    /// `None` when the agents module is not there to ask.
    pub agents: Option<BTreeSet<String>>,
    /// Known connectors: id to title, and whether one is connected.
    pub connectors: BTreeMap<String, (String, bool)>,
    /// Object type to the schema of its fields.
    pub types: BTreeMap<String, Value>,
    /// Object type to what people call it.
    pub type_titles: BTreeMap<String, String>,
    /// Tools taken on trust: they will be there, but nothing is known about them yet.
    pub assumed: BTreeSet<String>,
    pub timezone: String,
    pub now: i64,
}
#[derive(Debug, Clone)]
pub struct Tool {
    pub spec: ToolSpec,
    /// A Chausar operation, whose schemas are exact, as opposed to an outside tool's.
    pub exact: bool,
}
impl Catalog {
    pub async fn load(ctx: &Ctx) -> chausar_kernel::Result<Catalog> {
        // Some lists come bare and some under a name.
        let list = async |op: &str, input: Value| -> Option<Vec<Value>> {
            ctx.k.ops().get(op)?;
            match ctx.call(op, input).await {
                Ok(Value::Array(a)) => Some(a),
                Ok(Value::Object(o)) => o.into_iter().find_map(|(_, v)| match v {
                    Value::Array(a) => Some(a),
                    _ => None,
                }),
                Ok(_) => None,
                Err(e) => {
                    tracing::debug!(op, error = ?e, "left out of the workflow catalogue");
                    None
                }
            }
        };
        let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        let ws = ctx.workspace()?.to_string();
        let mut tools: HashMap<String, Tool> = ctx
            .k
            .tools(ctx)
            .await?
            .into_iter()
            .map(|spec| (spec.name.clone(), Tool { exact: ctx.k.ops().get(&spec.name).is_some(), spec }))
            .collect();
        for o in ctx.k.ops().iter().filter(|o| !o.spec.agent) {
            tools.insert(o.spec.name.clone(), Tool { spec: o.spec.clone(), exact: true });
        }
        let agents = list("agents.list", json!({})).await;
        let connectors = list("connectors.list", json!({})).await.unwrap_or_default();
        let types = list("objects.types", json!({})).await.unwrap_or_default();
        let (workflows, timezone) = ctx.read(|c| {
            let mut q =
                c.prepare("SELECT id, title FROM workflows WHERE workspace_id=? AND state<>'archived'")?;
            let w = q.query_map([&ws], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            Ok((w, chausar_kernel::base::workspace(c, &ws)?.timezone))
        })?;
        Ok(Catalog {
            tools,
            workflows,
            agents: agents.map(|a| a.iter().filter_map(|v| text(v, "id")).collect()),
            connectors: connectors
                .iter()
                .filter_map(|v| {
                    let id = text(v, "id")?;
                    let title = text(v, "title").or_else(|| text(v, "name")).unwrap_or_else(|| id.clone());
                    Some((id, (title, v.get("connected").and_then(Value::as_bool).unwrap_or(false))))
                })
                .collect(),
            types: types
                .iter()
                .filter_map(|v| Some((text(v, "name")?, type_schema(v.get("fields")?))))
                .collect(),
            type_titles: types.iter().filter_map(|v| Some((text(v, "name")?, text(v, "title")?))).collect(),
            assumed: BTreeSet::new(),
            timezone,
            now: ctx.k.now(),
        })
    }
    pub fn fields(&self, object_type: &str) -> Value {
        self.types.get(object_type).cloned().unwrap_or(Value::Bool(true))
    }
    /// The connector a tool name belongs to, if it looks like one of theirs.
    pub fn connector_of(&self, tool: &str) -> Option<(&String, &(String, bool))> {
        self.connectors.get_key_value(tool.split('.').next()?)
    }
}
/// Business field kinds as JSON Schema.
pub fn type_schema(fields: &Value) -> Value {
    let mut props = Map::new();
    for f in fields.as_array().into_iter().flatten() {
        let Some(name) = f.get("name").or_else(|| f.get("id")).and_then(Value::as_str) else { continue };
        let t = match f.get("kind").and_then(Value::as_str).unwrap_or("") {
            "number" => json!({"type": ["number", "null"]}),
            "integer" => json!({"type": ["integer", "null"]}),
            "boolean" => json!({"type": ["boolean", "null"]}),
            "money" => {
                json!({"type": ["object", "null"], "properties": {"minor": {"type": "integer"}, "currency": {"type": "string"}}})
            }
            "multi_select" => json!({"type": ["array", "null"], "items": {"type": "string"}}),
            "text" | "long_text" | "select" | "email" | "phone" | "url" | "file" => {
                json!({"type": ["string", "null"]})
            }
            _ => Value::Bool(true),
        };
        props.insert(name.into(), t);
    }
    json!({"type": "object", "properties": props})
}

/// Whether a tool takes an optional `key` that makes a repeated call harmless. By convention that is
/// what `key` means on anything that leaves Chausar, and elsewhere when its description says so.
/// Steps fill it in by themselves.
pub fn keyed(spec: &ToolSpec) -> bool {
    let Some(k) = spec.input_schema.pointer("/properties/key") else { return false };
    let told = k.get("description").and_then(Value::as_str).unwrap_or_default();
    spec.effect.leaves_chausar() || told.starts_with("Same key")
}

pub fn blocks(problems: &[Problem]) -> bool {
    problems.iter().any(|p| p.severity == Severity::Error)
}

struct Check<'a> {
    plan: &'a Plan,
    cat: &'a Catalog,
    out: Vec<Problem>,
}
impl Check<'_> {
    /// A value as a person would point at it: the step by its title, then the parts.
    fn friendly(&self, path: &str) -> String {
        let mut parts = path.split('.');
        match (parts.next(), parts.next()) {
            (Some("nodes"), Some(id)) if let Some(i) = self.plan.find(id) => {
                let rest: Vec<&str> = parts.filter(|p| *p != "output").collect();
                let name = self.plan.node(i).label();
                if rest.is_empty() {
                    format!("\"{name}\"")
                } else {
                    format!("\"{name} > {}\"", rest.join(" > "))
                }
            }
            _ => crate::expr::friendly(path),
        }
    }
    fn add(
        &mut self,
        severity: Severity,
        code: ProblemCode,
        node: Option<usize>,
        field: Option<&str>,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) {
        let p = Problem {
            node: node.map(|n| self.plan.node(n).id.clone()),
            field: field.map(str::to_string),
            severity,
            code,
            message: message.into(),
            fix: fix.into(),
        };
        if !self.out.contains(&p) {
            self.out.push(p);
        }
    }
    fn error(
        &mut self,
        code: ProblemCode,
        n: usize,
        field: &str,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) {
        self.add(Severity::Error, code, Some(n), (!field.is_empty()).then_some(field), message, fix);
    }
    fn warn(
        &mut self,
        code: ProblemCode,
        n: usize,
        field: &str,
        message: impl Into<String>,
        fix: impl Into<String>,
    ) {
        self.add(Severity::Warning, code, Some(n), (!field.is_empty()).then_some(field), message, fix);
    }
}

pub fn validate(def: &Definition, cat: &Catalog) -> Vec<Problem> {
    let plan = Plan::new(def.clone());
    let mut c = Check { plan: &plan, cat, out: vec![] };
    structure(&mut c);
    let before: Vec<HashSet<usize>> = (0..def.nodes.len()).map(|i| plan.before(i)).collect();
    let guards = plan.guards();
    for (i, before) in before.iter().enumerate() {
        settings::settings(&mut c, i);
        values::references(&mut c, i, before, &guards);
    }
    if let Some(tz) = &def.settings.timezone
        && crate::schedule::zone(tz).is_err()
    {
        c.add(
            Severity::Error,
            ProblemCode::BadSettings,
            None,
            Some("settings.timezone"),
            format!("\"{tz}\" is not a time zone we know."),
            "Choose one from the list.",
        );
    }
    let order: HashMap<&str, usize> = def.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let mut out = c.out;
    out.sort_by_key(|p| {
        (p.severity == Severity::Warning, p.node.as_deref().and_then(|n| order.get(n)).copied())
    });
    out
}

fn structure(c: &mut Check) {
    use ProblemCode::*;
    let (plan, def) = (c.plan, &c.plan.def);
    let mut ids = HashSet::new();
    for (i, n) in def.nodes.iter().enumerate() {
        let ok = n.id.starts_with(|c: char| c.is_ascii_lowercase())
            && n.id.len() <= 48
            && n.id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !ok {
            c.error(
                BadId,
                i,
                "id",
                format!("\"{}\" cannot be used as a step's short name.", n.id),
                "Use lowercase letters, digits and underscores, starting with a letter.",
            );
        }
        if !ids.insert(&n.id) {
            c.error(
                BadId,
                i,
                "id",
                format!("Two steps are both called \"{}\".", n.id),
                "Rename one of them.",
            );
        }
    }
    if plan.triggers().next().is_none() {
        c.add(
            Severity::Error,
            NoStart,
            None,
            None,
            "Nothing starts this workflow.",
            "Add a Start step and choose what sets it off.",
        );
    }
    let mut seen = HashSet::new();
    for e in &def.edges {
        let (Some(f), Some(t)) = (plan.find(&e.from), plan.find(&e.to)) else {
            let have = plan.find(&e.from).or_else(|| plan.find(&e.to));
            c.add(
                Severity::Error,
                BadEdge,
                have,
                None,
                "A line leads to a step that is not there.",
                "Remove the line, or draw it to another step.",
            );
            continue;
        };
        let (from, to) = (plan.node(f), plan.node(t));
        if !seen.insert((f, e.port(), t)) {
            c.warn(
                BadEdge,
                f,
                "",
                format!("There are two lines from here to \"{}\".", to.label()),
                "Remove one.",
            );
        }
        if f == t {
            c.error(
                Circle,
                f,
                "",
                "This step leads to itself.",
                "Remove the line. To repeat something, use a Repeat step.",
            );
            continue;
        }
        if to.kind == Kind::Trigger {
            c.error(
                BadEdge,
                t,
                "",
                "A line leads into a Start step.",
                "Remove the line. Start steps only lead out.",
            );
        }
        let ways = ports(from);
        let plain_human = from.kind == Kind::Human && e.port() == OUT;
        if !ways.iter().any(|p| p.id == e.port()) && !plain_human {
            let names: Vec<&str> = ways
                .iter()
                .map(|p| if p.label.is_empty() { "the ordinary way on" } else { &p.label })
                .collect();
            let (m, fix) = if names.is_empty() {
                ("Nothing can follow a Finish step.".to_string(), "Remove the line.".to_string())
            } else if e.port.is_none() {
                (
                    format!("The line to \"{}\" does not say which answer it is for.", to.label()),
                    format!("Draw it from one of: {}.", names.join(", ")),
                )
            } else {
                (
                    format!(
                        "The line to \"{}\" leaves by \"{}\", which is not there any more.",
                        to.label(),
                        e.port()
                    ),
                    format!("Draw it from one of: {}.", names.join(", ")),
                )
            };
            c.error(BadEdge, f, "", m, fix);
        }
        // Loops are closed spaces: in through `item`, out through `done`.
        let (sf, st) = (plan.scope(f), plan.scope(t));
        let enters = from.kind == Kind::Each && e.port() == "item";
        let closes = to.kind == Kind::Each && plan.body(t).any(|b| b == f);
        if enters && st != Some(f) || !enters && !closes && sf != st {
            let (inside, name) = match (sf, st) {
                (_, Some(l)) if sf != Some(l) => ("into", plan.node(l).label()),
                (Some(l), _) => ("out of", plan.node(l).label()),
                _ => ("across", "Repeat"),
            };
            c.error(
                CrossesLoop,
                f,
                "",
                format!("The line to \"{}\" goes {inside} the middle of \"{name}\".", to.label()),
                "Steps inside a Repeat connect only to each other. Continue from its \"After all\" side.",
            );
        }
    }
    if !plan.circular.is_empty() {
        let names: Vec<&str> = plan.circular.iter().map(|i| plan.node(*i).label()).collect();
        c.error(
            Circle,
            plan.circular[0],
            "",
            format!("These steps lead round in a circle, so none can ever start: {}.", names.join(", ")),
            "Remove the line that goes back. To repeat steps, put them inside a Repeat step.",
        );
    }
    let reach = plan.reachable();
    for (i, n) in def.nodes.iter().enumerate() {
        if n.kind != Kind::Trigger && !reach.contains(&i) && !plan.circular.contains(&i) {
            c.error(
                Unreachable,
                i,
                "",
                "Nothing leads to this step, so it would never run.",
                "Draw a line to it from the step that should come before, or remove it.",
            );
        }
        if n.kind == Kind::Each && plan.body(i).next().is_none() {
            c.error(
                EmptyLoop,
                i,
                "",
                "There is nothing inside this Repeat.",
                "Draw a line from its \"For each\" side to the step to repeat.",
            );
        }
        if n.on_error() == OnError::Branch && !plan.edges_out(i).any(|(p, _)| p == "error") {
            c.warn(
                NoPath,
                i,
                "on_error",
                "It is set to take another path when it fails, but that path leads nowhere.",
                "Draw a line from \"If it fails\", or choose to stop instead.",
            );
        }
        if matches!(n.kind, Kind::Condition | Kind::Switch) && plan.edges_out(i).next().is_none() {
            c.warn(
                NoPath,
                i,
                "",
                "Neither answer leads anywhere.",
                "Draw a line from each answer that matters.",
            );
        }
        if n.retry.is_some_and(|r| r.attempts == 0 || r.attempts > 10) {
            c.error(
                BadSettings,
                i,
                "retry",
                "It can be tried 1 to 10 times.",
                "Choose a number from 1 to 10.",
            );
        }
    }
}

/// Whether running this step can be noticed outside, or changes something here.
pub fn effect(n: &Node, cat: &Catalog) -> Effect {
    match n.kind {
        k if k.is_tool() => n
            .config::<ToolConfig>()
            .ok()
            .and_then(|c| {
                // Behind the generic door is another tool. When it is only known later, it could be any.
                let (mut tool, mut input) = (c.tool, Value::Object(c.input));
                while tool.trim() == "tools.call" {
                    tool = input["name"].as_str().unwrap_or_default().to_string();
                    input = input["input"].take();
                }
                cat.tools.get(tool.trim()).map(|t| t.spec.effect)
            })
            .unwrap_or(Effect::Admin),
        Kind::Http => match n.config::<HttpConfig>().map(|c| c.method) {
            // Parts that are filled in can tell the other side something.
            Ok(Method::Get) if !crate::address::fills(&n.config) => Effect::Fetch,
            _ => Effect::Send,
        },
        Kind::Agent => Effect::Act,
        _ => Effect::Read,
    }
}
