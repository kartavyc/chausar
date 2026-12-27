//! Declarative screens an agent may put in a chat, a dashboard or a report.
//!
//! The schema is closed: unknown types and fields are refused, size and depth are capped, and a
//! button can only name an operation that exists and that the owner could press without giving
//! away control of Chausar. The honest name of what a button does is filled in here, from the
//! registry, never by the agent.

mod form;

use chausar_kernel::{Ctx, Effect, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_NODES: usize = 400;
const MAX_DEPTH: usize = 8;
const MAX_TEXT: usize = 20_000;
const MAX_ROWS: usize = 1_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tone {
    Neutral,
    Good,
    Warn,
    Bad,
    Info,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextSize {
    Small,
    Normal,
    Heading,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChartKind {
    Line,
    Bar,
    Area,
    Pie,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    LongText,
    Number,
    Date,
    Select,
    MultiSelect,
    Checkbox,
    Email,
    Phone,
}

/// Pressing it is the owner calling this operation with this input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Press {
    pub op: String,
    #[serde(default)]
    pub input: Value,
    /// What it really does, filled in by Chausar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub does: Option<String>,
    /// Filled in by Chausar. Anything past `write` should be confirmed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Effect>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Column {
    pub key: String,
    pub label: String,
    /// Right-align numbers.
    #[serde(default)]
    pub numeric: bool,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Series {
    pub key: String,
    pub label: String,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListItem {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub press: Option<Press>,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormField {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

/// A piece of interface described as data. No HTML and no code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum View {
    /// Top to bottom.
    Stack {
        items: Vec<View>,
    },
    /// Side by side, wrapping on small screens.
    Row {
        items: Vec<View>,
    },
    /// Plain text or simple Markdown.
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        size: Option<TextSize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<Tone>,
    },
    /// One number that matters.
    Stat {
        label: String,
        value: String,
        /// Change since last time, such as "+12%".
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<Tone>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
    /// Rows are objects keyed by column.
    Table {
        columns: Vec<Column>,
        rows: Vec<serde_json::Map<String, Value>>,
    },
    /// `data` is a list of points: `x` names the label field and each series names a number field.
    Chart {
        kind: ChartKind,
        x: String,
        series: Vec<Series>,
        data: Vec<serde_json::Map<String, Value>>,
    },
    List {
        items: Vec<ListItem>,
        #[serde(default)]
        ordered: bool,
    },
    /// The filled-in fields are merged into `submit.input`.
    Form {
        fields: Vec<FormField>,
        submit: Press,
        label: String,
    },
    Button {
        label: String,
        press: Press,
    },
    /// A file in this workspace. Web addresses are not loaded.
    Image {
        file_id: String,
        alt: String,
    },
    /// `value` out of `max` (100 when left out).
    Progress {
        label: String,
        value: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        max: Option<f64>,
    },
    Badge {
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<Tone>,
    },
}

impl View {
    /// Parse and check a view from outside this crate (an agent, a package, an import).
    pub async fn parse(c: &Ctx, spec: Value) -> Result<View> {
        let mut v: View = serde_json::from_value(spec).map_err(|e| {
            Error::invalid("That view is not valid.")
                .recovery(format!("{e}. Allowed types: stack, row, text, stat, table, chart, list, form, button, image, progress, badge."))
        })?;
        v.check(c).await?;
        Ok(v)
    }
    /// Enforce limits and fill in what buttons really do.
    pub async fn check(&mut self, c: &Ctx) -> Result<()> {
        let (mut nodes, mut buttons) = (0, vec![]);
        self.walk(1, &mut nodes, &mut buttons)?;
        for p in buttons {
            press(c, p).await?;
        }
        Ok(())
    }
    fn walk<'a>(
        &'a mut self,
        depth: usize,
        nodes: &mut usize,
        buttons: &mut Vec<&'a mut Press>,
    ) -> Result<()> {
        *nodes += 1;
        let too_big = |what: &str| {
            Err(Error::invalid(format!("That view has {what}. Show less, or save a file and link it.")))
        };
        if depth > MAX_DEPTH {
            return too_big("too many levels");
        }
        if *nodes > MAX_NODES {
            return too_big("too many pieces");
        }
        match self {
            View::Stack { items } | View::Row { items } => {
                for i in items {
                    i.walk(depth + 1, nodes, buttons)?;
                }
            }
            View::Text { text, .. } if text.len() > MAX_TEXT => return too_big("too much text"),
            View::Table { columns, rows } => {
                if columns.is_empty() || columns.len() > 30 {
                    return Err(Error::invalid("A table needs between 1 and 30 columns."));
                }
                if rows.len() > MAX_ROWS {
                    return too_big("too many rows");
                }
            }
            View::Chart { series, data, x, .. } => {
                if series.is_empty() || data.is_empty() {
                    return Err(Error::invalid("A chart needs at least one series and one point."));
                }
                if data.len() > MAX_ROWS {
                    return too_big("too many points");
                }
                for (i, p) in data.iter().enumerate() {
                    if !p.contains_key(x) {
                        return Err(Error::invalid(format!("Point {} has no \"{x}\".", i + 1)));
                    }
                    if let Some(s) =
                        series.iter().find(|s| !p.get(&s.key).is_none_or(|v| v.is_number() || v.is_null()))
                    {
                        return Err(Error::invalid(format!(
                            "\"{}\" must be a number in every point.",
                            s.key
                        )));
                    }
                }
            }
            View::List { items, .. } => {
                if items.len() > MAX_ROWS {
                    return too_big("too many items");
                }
                buttons.extend(items.iter_mut().filter_map(|i| i.press.as_mut()));
            }
            View::Form { fields, submit, label } => {
                form::check(fields, submit, label)?;
                buttons.push(submit);
            }
            View::Button { press: p, .. } => buttons.push(p),
            View::Progress { value, max, .. } if !(value.is_finite() && max.unwrap_or(100.0) > 0.0) => {
                return Err(Error::invalid("Progress needs a number and a maximum above zero."));
            }
            _ => {}
        }
        Ok(())
    }
    /// The words in it, for search and for models reading the history.
    pub fn plain(&self) -> String {
        match self {
            View::Stack { items } | View::Row { items } => {
                items.iter().map(View::plain).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n")
            }
            View::Text { text, .. } => text.clone(),
            View::Stat { label, value, delta, .. } => {
                format!("{label}: {value}{}", delta.as_ref().map(|d| format!(" ({d})")).unwrap_or_default())
            }
            View::Table { columns, rows } => {
                let cell = |v: Option<&Value>| match v {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Null) | None => String::new(),
                    Some(v) => v.to_string(),
                };
                let head = columns.iter().map(|c| c.label.clone()).collect::<Vec<_>>().join(" | ");
                let body = rows
                    .iter()
                    .take(50)
                    .map(|r| columns.iter().map(|c| cell(r.get(&c.key))).collect::<Vec<_>>().join(" | "));
                std::iter::once(head).chain(body).collect::<Vec<_>>().join("\n")
            }
            View::Chart { series, .. } => {
                format!("[chart: {}]", series.iter().map(|s| s.label.as_str()).collect::<Vec<_>>().join(", "))
            }
            View::List { items, .. } => items
                .iter()
                .map(|i| {
                    format!("- {}{}", i.title, i.text.as_ref().map(|t| format!(": {t}")).unwrap_or_default())
                })
                .collect::<Vec<_>>()
                .join("\n"),
            View::Form { fields, .. } => {
                format!("[form: {}]", fields.iter().map(|f| f.label.as_str()).collect::<Vec<_>>().join(", "))
            }
            View::Image { alt, .. } => format!("[image: {alt}]"),
            View::Button { label, .. } => format!("[button: {label}]"),
            View::Progress { label, value, .. } => format!("{label}: {value}"),
            View::Badge { label, .. } => label.clone(),
        }
    }
}

/// A button borrows the owner's authority, so it may not change permissions or answer requests,
/// and it says what it does in Chausar's words, not the agent's.
async fn press(c: &Ctx, p: &mut Press) -> Result<()> {
    let op = c.k.ops().get(&p.op).ok_or_else(|| {
        Error::invalid(format!("There is no operation called \"{}\" to press.", p.op))
            .recovery("Find one with tools.search.")
    })?;
    if p.input.is_null() {
        p.input = Value::Object(Default::default());
    }
    // Looked up as for a real call, so a button cannot seem milder than what it does.
    let (_, facts) = c.facts(&p.op, &p.input).await?;
    let effect = facts.effect.map_or(op.spec.effect, |e| e.max(op.spec.effect));
    if effect == Effect::Admin || !op.spec.agent {
        return Err(Error::invalid(format!(
            "\"{}\" cannot be put behind a button from an agent.",
            op.spec.title
        ))
        .recovery("Ask the owner to do it in Settings, or call it yourself so they get a proper request."));
    }
    p.does = Some(facts.summary.unwrap_or_else(|| op.spec.title.clone()));
    p.effect = Some(effect);
    Ok(())
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct Show {
    pub spec: View,
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("view.check", "Check a view")
            .describe("Check that a view is valid and see what its buttons would do, without showing it."),
        |c: Ctx, i: Show| async move {
            let mut v = i.spec;
            v.check(&c).await?;
            Ok(v)
        },
    );
}
