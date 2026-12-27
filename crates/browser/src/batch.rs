//! Short sequences from a live snapshot. A snapshot is never a grant. Each step re-enters
//! the kernel with the caller's identity and its own effect, policy and receipt.
//!
//! Consume the snapshot before touching the page. Navigation, takeover, process loss or a
//! new snapshot can only invalidate an old request, never make its completed prefix runnable.
use crate::hub::{Hub, LiveTab, Refs};
use crate::model::TabState;
use crate::ops::{Done, SnapshotOut, check_turn};
use chausar_kernel::shown::Shown;
use chausar_kernel::{Code, Ctx, Effect, Error, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

pub(crate) struct Stamp {
    id: String,
    actor: String,
    run: String,
    address: String,
    visible: HashSet<String>,
}

pub(crate) fn issue(
    c: &Ctx,
    t: &LiveTab,
    document: &Arc<()>,
    url: &str,
    visible: HashSet<String>,
) -> Option<String> {
    let run = c.actor.run_id()?;
    if t.address() != url || t.with_owner() {
        return None;
    }
    let mut refs = lock(&t.refs);
    if !Arc::ptr_eq(document, &refs.document) {
        return None;
    }
    let id = new_id("view");
    refs.batch = Some(Stamp {
        id: id.clone(),
        actor: c.actor.to_string(),
        run: run.to_string(),
        address: url.to_string(),
        visible,
    });
    Some(id)
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BrowserSequence {
    tab: String,
    /// The single-use snapshot_id from browser.snapshot on this tab in this run.
    snapshot_id: String,
    /// One to sixteen steps. Only use refs from this snapshot. Never include secrets.
    steps: Vec<BrowserStep>,
    /// Return a fresh page outline when all steps finish.
    #[serde(default)]
    snapshot: bool,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
enum BrowserStep {
    Click {
        r#ref: String,
    },
    Hover {
        r#ref: String,
    },
    Type {
        r#ref: String,
        text: String,
    },
    Select {
        r#ref: String,
        values: Vec<String>,
    },
    Press {
        r#ref: String,
        key: String,
    },
    Scroll {
        dy: i32,
    },
    Wait {
        text: String,
        #[serde(default)]
        timeout_ms: Option<u32>,
    },
}

impl BrowserStep {
    fn action(&self, tab: &str) -> Result<(&'static str, Value)> {
        let op = match self {
            Self::Click { .. } => "browser.click",
            Self::Hover { .. } => "browser.hover",
            Self::Type { .. } => "browser.type",
            Self::Select { values, .. } if !values.is_empty() && values.len() <= 32 => "browser.select",
            Self::Press { key, .. } if !key.trim().is_empty() && key.len() <= 80 => "browser.press",
            Self::Scroll { dy } if (1..=10000).contains(&dy.unsigned_abs()) => "browser.scroll",
            Self::Wait { text, timeout_ms } if !text.trim().is_empty() => {
                let ms = timeout_ms.unwrap_or(3000).clamp(1, 5000);
                return Ok(("browser.wait", json!({"tab":tab,"text":text,"timeout_ms":ms})));
            }
            _ => return Err(Error::invalid("Check the options, key, scroll distance or text to wait for.")),
        };
        let mut args = json!(self);
        args.as_object_mut().unwrap().remove("do");
        args["tab"] = json!(tab);
        Ok((op, args))
    }
}

fn stale() -> Error {
    Error::conflict("This view of the tab is out of date or has already been used.")
        .recovery("Check the page again and continue only with unfinished steps.")
}

fn current(c: &Ctx, tab: &Arc<LiveTab>, doc: &Arc<()>, address: &str) -> Result<()> {
    if check_turn(c, &tab.id)?.state != TabState::Agent
        || tab.with_owner()
        || lock(&tab.dialog).is_some()
        || !Hub::of(&c.k)?.live(&tab.id).is_some_and(|t| Arc::ptr_eq(tab, &t))
        || !Arc::ptr_eq(doc, &lock(&tab.refs).document)
        || tab.address() != address
    {
        return Err(stale());
    }
    Ok(())
}

#[derive(Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BrowserStop {
    Finished,
    TabChanged,
    InspectTab,
}

#[derive(Serialize, JsonSchema)]
pub(crate) struct BrowserReceipt {
    step: usize,
    id: String,
}

#[derive(Serialize, JsonSchema)]
struct BrowserReport {
    tab: String,
    completed: usize,
    total: usize,
    status: BrowserStop,
    receipts: Vec<BrowserReceipt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<Code>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<Done>,
    #[serde(skip_serializing_if = "Option::is_none")]
    page: Option<SnapshotOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    snapshot_error: Option<Code>,
}

// Errors keep the nested approval_id and its original owner decision. The approved action
// alone can continue. The caller must look at the result before planning any remaining steps.
pub(crate) fn stopped(mut error: Error, completed: usize, receipts: &[BrowserReceipt]) -> Error {
    let mut data = error.data.take().filter(Value::is_object).unwrap_or_else(|| json!({}));
    data["completed"] = json!(completed);
    data["stopped_step"] = json!(completed + 1);
    data["receipts"] = json!(receipts);
    data["retry_sequence"] = json!(false);
    error.data(data)
}

fn actions(c: &Ctx, input: &BrowserSequence, refs: &Refs) -> Result<Vec<(&'static str, Value)>> {
    let run = c.actor.run_id().ok_or_else(|| {
        Error::new(Code::Denied, "Only an agent or a workflow can run a set of browser steps.")
    })?;
    if !(1..=16).contains(&input.steps.len()) || json!(input.steps).to_string().len() > 16384 {
        return Err(Error::invalid("Use one to sixteen short browser steps at a time."));
    }
    let stamp = refs.batch.as_ref().ok_or_else(stale)?;
    let steps = input.steps.iter().map(|s| s.action(&input.tab)).collect::<Result<Vec<_>>>()?;
    if stamp.id != input.snapshot_id
        || stamp.actor != c.actor.to_string()
        || stamp.run != run
        || steps
            .iter()
            .filter_map(|(_, a)| a["ref"].as_str())
            .any(|r| !stamp.visible.contains(r) || !refs.by_ref.contains_key(r))
    {
        return Err(stale());
    }
    Ok(steps)
}

async fn preview(c: Ctx, value: Value) -> Result<Vec<Shown>> {
    let input: BrowserSequence = serde_json::from_value(value).map_err(|_| stale())?;
    check_turn(&c, &input.tab)?;
    let tab = Hub::of(&c.k)?.live(&input.tab).ok_or_else(stale)?;
    let address = tab.address();
    let refs = lock(&tab.refs);
    let actions = actions(&c, &input, &refs)?;
    if refs.batch.as_ref().is_none_or(|s| s.address != address) {
        return Err(stale());
    }
    let mut out = vec![Shown::new("Site", crate::ops::site(&address))];
    for (i, (operation, args)) in actions.iter().enumerate() {
        let title = c.k.ops().get(operation).ok_or_else(stale)?.spec.title.clone();
        let control = args["ref"].as_str().and_then(|r| refs.by_ref.get(r));
        let what = match control {
            Some(n) => format!("{title} · {} {}", n.role, n.name),
            None => title,
        };
        out.push(Shown::new(format!("Step {}", i + 1), what));
        // Never treat a value supplied by the caller as a label or a page fact.
        for (key, label) in
            [("key", "Key"), ("text", "Text"), ("values", "Options"), ("dy", "Scroll distance")]
        {
            if let Some(v) = args.get(key) {
                let mut line =
                    Shown::new(label, v.as_str().map(str::to_owned).unwrap_or_else(|| v.to_string()));
                line.written = true;
                out.push(line);
            }
        }
    }
    if input.snapshot {
        out.push(Shown::new("Afterwards", "Read the page again."));
    }
    Ok(out)
}

async fn run(c: Ctx, input: BrowserSequence) -> Result<BrowserReport> {
    check_turn(&c, &input.tab)?;
    let tab = Hub::of(&c.k)?.live(&input.tab).ok_or_else(stale)?;
    let _exclusive = tab.sequence.try_lock().map_err(|_| stale())?;
    let (doc, address, actions) = {
        let mut refs = lock(&tab.refs);
        let actions = actions(&c, &input, &refs)?;
        (refs.document.clone(), refs.batch.take().ok_or_else(stale)?.address, actions)
    };
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    let mut report = BrowserReport {
        tab: input.tab.clone(),
        completed: 0,
        total: actions.len(),
        status: BrowserStop::Finished,
        receipts: vec![],
        reason: None,
        last: None,
        page: None,
        snapshot_error: None,
    };
    for (index, (op, args)) in actions.into_iter().enumerate() {
        let fail = |e| stopped(e, index, &report.receipts);
        current(&c, &tab, &doc, &address).map_err(fail)?;
        let result = tokio::time::timeout_at(deadline, c.call(op, args))
            .await
            .map_err(|_| {
                fail(Error::new(
                    Code::Timeout,
                    "The browser took too long. Check the page before continuing.",
                ))
            })?
            .map_err(fail)?;
        if result["ok"] == false {
            return Err(fail(Error::new(Code::NotAllowedNow, "The page did not show the expected text.")));
        }
        if let Some(id) = result["receipt_id"].as_str() {
            report.receipts.push(BrowserReceipt { step: index + 1, id: id.to_string() });
        }
        report.completed = index + 1;
        if let Err(e) = current(&c, &tab, &doc, &address) {
            report.status = BrowserStop::TabChanged;
            report.reason = Some(e.code);
            return Ok(report);
        }
        if !result["dialog"].is_null()
            || !result["ask_with"].is_null()
            || !result["held"].is_null()
            || !result["opened"].is_null()
        {
            report.status = BrowserStop::InspectTab;
            report.last = serde_json::from_value(result).ok();
            return Ok(report);
        }
    }
    if input.snapshot {
        match tokio::time::timeout_at(deadline, c.call("browser.snapshot", json!({"tab":input.tab}))).await {
            Ok(Ok(page)) => match serde_json::from_value(page) {
                Ok(page) => report.page = Some(page),
                Err(_) => report.snapshot_error = Some(Code::Internal),
            },
            Ok(Err(e)) => report.snapshot_error = Some(e.code),
            Err(_) => report.snapshot_error = Some(Code::Timeout),
        }
    }
    Ok(report)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Act, "browser.run_steps", "Run steps on one page")
            .shows_or(preview)
            .timeout(70)
            .describe("Run 1-16 ordered actions on the current page with its latest snapshot_id. Each step is checked separately. Stop on a new page, hand-off, dialog, error or approval. Earlier steps stay done. Never repeat the sequence. Inspect the tab before continuing."),
        run,
    );
}
