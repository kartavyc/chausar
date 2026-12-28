//! The dashboard document and its strict checks. Every new or changed widget must run.

use chausar_kernel::{Code, Ctx, Effect, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

pub const KINDS: &[&str] = &[
    "stat", "table", "records", "bar", "line", "area", "pie", "funnel", "list", "text", "goal", "queue",
    "chart",
];
/// Read operations a widget may call besides `objects.query`.
pub const READ_OPS: &[&str] = &[
    "objects.query",
    crate::chat::OP,
    "money.summary",
    "money.receivables",
    "money.recurring_revenue",
    "money.forecast",
    "money.goal",
    "money.unit_economics",
    "money.profit_by_customer",
    "money.bank_lines",
    "insights.list",
    // A playbook's metric that a plain query cannot give, such as a share or age bands.
    "playbooks.metric",
    // Worked out in code from the operations that own them (see measures.rs).
    "dashboards.agent_work",
    "dashboards.ai_usage",
    "dashboards.workflow_health",
    "dashboards.margins",
    "dashboards.conversion",
];
pub const COLUMNS: u32 = 12;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Layout {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Widget {
    #[serde(default)]
    pub id: String,
    pub kind: String,
    pub title: String,
    /// An `objects.query` input (it has `type`), or `{op, input}` for a whitelisted read operation.
    /// Text and manually entered charts have none.
    #[serde(default)]
    pub query: Option<Value>,
    #[serde(default)]
    pub options: Map<String, Value>,
    #[serde(default)]
    pub layout: Layout,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Page {
    #[serde(default)]
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub widgets: Vec<Widget>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Doc {
    pub title: String,
    pub pages: Vec<Page>,
}

/// The operation and input a widget runs.
pub fn call_of(w: &Widget) -> Result<Option<(String, Value)>> {
    let Some(q) = &w.query else {
        return if w.kind == "text" {
            Ok(None)
        } else {
            Err(Error::invalid(format!("\"{}\" has nothing to show.", w.title)))
        };
    };
    if q.get("type").is_some() {
        return Ok(Some(("objects.query".into(), q.clone())));
    }
    let op = q
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::invalid(format!("\"{}\" needs a query with a type, or an op.", w.title)))?;
    if !READ_OPS.contains(&op) {
        return Err(Error::invalid(format!("\"{}\" cannot use {op}.", w.title))
            .recovery(format!("Widgets can read with: {}.", READ_OPS.join(", "))));
    }
    Ok(Some((op.into(), q.get("input").cloned().unwrap_or(json!({})))))
}

fn slug(s: &str, n: usize) -> String {
    let base: String =
        s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let base = base.trim_matches('_').chars().take(24).collect::<String>();
    format!("{}_{n}", if base.is_empty() { "w".into() } else { base })
}

/// Older documents may have repeated page ids, so clicking the second tab
/// simply reopened the first page. Keep the first occurrence and every other
/// existing link intact, even when a generated slug would also collide.
pub(super) fn page_ids(pages: &mut [Page]) {
    let reserved: std::collections::HashSet<_> = pages.iter().map(|p| p.id.clone()).collect();
    let mut assigned = std::collections::HashSet::new();
    for (i, p) in pages.iter_mut().enumerate() {
        if !p.id.is_empty() && assigned.insert(p.id.clone()) {
            continue;
        }
        let mut n = i + 1;
        loop {
            let candidate = slug(&p.title, n);
            if !reserved.contains(&candidate) && assigned.insert(candidate.clone()) {
                p.id = candidate;
                break;
            }
            n += 1;
        }
    }
}

/// Shape checks: kinds, ids, sizes, a 12-column grid without overlaps. Fills missing ids and places.
pub fn normalise(d: &mut Doc) -> Result<()> {
    if d.title.trim().is_empty() || d.title.len() > 200 {
        return Err(Error::invalid("Give the dashboard a title."));
    }
    if d.pages.is_empty() || d.pages.len() > 20 {
        return Err(Error::invalid("A dashboard has between 1 and 20 pages."));
    }
    page_ids(&mut d.pages);
    let mut ids = std::collections::HashSet::new();
    for p in &mut d.pages {
        if crate::reports::is_report(p) && (p.widgets.len() != 1 || p.widgets[0].query.is_some()) {
            return Err(Error::invalid("Keep each report on its own page."));
        }
        if p.widgets.len() > 40 {
            return Err(Error::invalid("At most 40 widgets on a page."));
        }
        let mut next_y = 0;
        let mut pins = std::collections::HashSet::new();
        let mut taken: Vec<Layout> = Vec::new();
        for (wi, w) in p.widgets.iter_mut().enumerate() {
            if w.kind != "report" && !KINDS.contains(&w.kind.as_str()) {
                return Err(Error::invalid(format!("\"{}\" is not a kind of widget.", w.kind))
                    .recovery(format!("Use one of: {}.", KINDS.join(", "))));
            }
            if w.title.trim().is_empty() {
                return Err(Error::invalid("Every widget needs a title."));
            }
            crate::chat::check(w, &mut pins)?;
            if w.id.is_empty() {
                w.id = slug(&w.title, wi + 1);
            }
            if !ids.insert(w.id.clone()) {
                return Err(Error::invalid(format!("Two widgets share the id \"{}\".", w.id)));
            }
            if w.layout.w == 0 || w.layout.h == 0 {
                let (wd, ht) = match w.kind.as_str() {
                    _ if crate::chat::pinned(w) => (if w.kind == "table" { 12 } else { 6 }, 5),
                    "stat" | "goal" => (3, 2),
                    "records" => (12, 5),
                    "table" | "list" | "queue" => (12, 4),
                    _ => (6, 4),
                };
                // First free place, in reading order, from the row of the widget before it.
                let from = taken.last().map_or(0, |t| t.y);
                // Forty cards of at most 24 rows each always fit starting at
                // row zero. Do not follow an imported card off the end of u32.
                w.layout = fit(&taken, from.min(next_y).min(40 * 24), wd, ht);
            }
            let l = w.layout;
            if l.w > COLUMNS || l.x > COLUMNS - l.w || l.h > 24 || l.y.checked_add(l.h).is_none() {
                return Err(Error::invalid(format!("\"{}\" does not fit the 12-column grid.", w.title)));
            }
            if taken.iter().any(|t| l.x < t.x + t.w && t.x < l.x + l.w && l.y < t.y + t.h && t.y < l.y + l.h)
            {
                return Err(Error::invalid(format!("\"{}\" overlaps another widget.", w.title)));
            }
            next_y = next_y.max(l.y + l.h);
            taken.push(l);
        }
    }
    Ok(())
}

fn fit(taken: &[Layout], from: u32, w: u32, h: u32) -> Layout {
    let free = |l: &Layout| {
        !taken.iter().any(|t| l.x < t.x + t.w && t.x < l.x + l.w && l.y < t.y + t.h && t.y < l.y + l.h)
    };
    for y in from.. {
        for x in 0..=COLUMNS - w {
            let l = Layout { x, y, w, h };
            if free(&l) {
                return l;
            }
        }
    }
    unreachable!("a grid with finitely many widgets always has room further down")
}

/// Run one widget as the caller.
pub async fn run(c: &Ctx, w: &Widget) -> Result<Value> {
    if w.kind == "report" {
        let (format, body) = crate::reports::parts(w)?;
        return Ok(json!({"html":crate::report_html::document(format,body)?}));
    }
    if w.kind == "records" {
        return crate::records::read(c, w).await;
    }
    if w.kind == "chart" {
        let invalid = || Error::invalid("Check the chart data and chart type.");
        let text = |key: &str| w.options.get(key).and_then(Value::as_str);
        let flag = |key: &str| w.options.get(key).map_or(Some(false), Value::as_bool);
        if w.query.is_some() {
            return Err(invalid());
        }
        let spec = crate::chat::fence::csv(
            text("chart").ok_or_else(invalid)?,
            text("unit").unwrap_or_default().trim(),
            flag("stacked").ok_or_else(invalid)?,
            flag("horizontal").ok_or_else(invalid)?,
            text("csv").ok_or_else(invalid)?,
        )
        .ok_or_else(invalid)?;
        return Ok(json!({"spec": spec}));
    }
    let Some((op, input)) = call_of(w)? else {
        return Ok(json!({"text": w.options.get("text").cloned().unwrap_or(Value::Null)}));
    };
    let o =
        c.k.ops()
            .get(&op)
            .ok_or_else(|| Error::new(Code::Missing, format!("{op} is not available here.")))?;
    if o.spec.effect != Effect::Read {
        return Err(Error::invalid(format!("{op} changes things, so a widget cannot use it.")));
    }
    let data = Box::pin(c.clone().without_optional_fetches().call(&op, input)).await?;
    crate::chat::check_kind(w, &data)?;
    Ok(data)
}

/// Every problem in a document, one line each, for a person or a model to fix.
pub async fn problems(c: &Ctx, d: &mut Doc) -> Vec<String> {
    changes(c, d, &[]).await
}

pub(crate) async fn changes(c: &Ctx, d: &mut Doc, prior: &[Page]) -> Vec<String> {
    if let Err(e) = normalise(d) {
        return vec![e.message];
    }
    let mut out = Vec::new();
    for (index, p) in d.pages.iter().enumerate() {
        let previous = prior.get(index).filter(|old| old.id == p.id);
        for w in &p.widgets {
            // Deleting multiple source messages must not strand the dashboard.
            // Only keep identical, previously validated pins on the same page.
            // Every read still resolves the source with the reader's permissions.
            if (crate::chat::pinned(w) || w.kind == "records")
                && previous.is_some_and(|old| old.widgets.contains(w))
            {
                continue;
            }
            if let Err(e) = run(c, w).await {
                out.push(format!(
                    "Widget \"{}\" ({}): {}{}",
                    w.title,
                    w.id,
                    e.message,
                    e.recovery.map(|r| format!(" {r}")).unwrap_or_default()
                ));
            }
        }
    }
    out
}
