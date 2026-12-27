//! Examples kept with a workflow, tried as a dry run, with what should come out.

use super::runs::{self, WorkflowStart};
use crate::compare;
use crate::def::{Compare, Rule};
use crate::engine::data;
use crate::engine::store::{self, Run};
use crate::library;
use crate::machines::RunState;
use chausar_kernel::event::NewEvent;
use chausar_kernel::job::{JobCtx, JobHandler, Outcome};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, Row, params};
use chausar_kernel::{ById, Code, Ctx, DONE, Error, Ms, Op, Result, Setup, Tx, db, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "WorkflowTestBody")]
pub struct Body {
    /// What the start brings.
    pub input: Map<String, Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger_node: Option<String>,
    /// Results to use instead of running these steps.
    pub pins: Map<String, Value>,
    /// What must be true at the end, for example `{{ nodes.total.output }}` gt 100.
    pub expect: Vec<Rule>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowTest")]
pub struct TestCase {
    pub id: String,
    pub workflow_id: String,
    pub title: String,
    #[serde(flatten)]
    pub body: Body,
    pub last: Option<Outcomes>,
    pub updated_at: Ms,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowTestResult")]
pub struct Outcomes {
    pub run_id: String,
    pub passed: bool,
    pub version: Option<u32>,
    pub at: Ms,
    /// One per expectation, or why it could not finish.
    pub checks: Vec<Checked>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "WorkflowTestCheck")]
pub struct Checked {
    pub ok: bool,
    pub text: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowTestSave {
    #[serde(default)]
    pub id: Option<String>,
    pub workflow_id: String,
    pub title: String,
    #[serde(flatten)]
    pub body: Body,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WorkflowTestRun {
    /// The workflow whose tests to run.
    pub workflow_id: String,
    /// Only this one.
    #[serde(default)]
    pub id: Option<String>,
    /// The newest version unless set.
    #[serde(default)]
    pub version: Option<u32>,
}

fn load(r: &Row) -> rusqlite::Result<TestCase> {
    let last: Option<String> = r.get("last")?;
    Ok(TestCase {
        id: r.get("id")?,
        workflow_id: r.get("workflow_id")?,
        title: r.get("title")?,
        body: db::json_col(r, "body")?,
        last: last.and_then(|l| serde_json::from_str(&l).ok()),
        updated_at: r.get("updated_at")?,
    })
}
fn get(c: &Connection, ws: &str, id: &str) -> Result<TestCase> {
    c.query_row("SELECT * FROM workflow_tests WHERE id=? AND workspace_id=?", [id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("test", id))
}
fn list(c: &Connection, ws: &str, wf: &str) -> Result<Vec<TestCase>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM workflow_tests WHERE workflow_id=? AND workspace_id=? ORDER BY title COLLATE NOCASE",
    )?;
    Ok(q.query_map([wf, ws], load)?.collect::<rusqlite::Result<_>>()?)
}
fn save(tx: &Tx, ws: &str, i: WorkflowTestSave) -> Result<TestCase> {
    if i.title.trim().is_empty() {
        return Err(Error::invalid("Give the test a name."));
    }
    library::get(tx, ws, &i.workflow_id)?;
    let body = serde_json::to_string(&i.body)?;
    let id = match i.id {
        Some(id) => {
            let old = get(tx, ws, &id)?;
            // A different test has no result yet.
            tx.execute("UPDATE workflow_tests SET title=?, body=?, last=CASE WHEN ? THEN last END, updated_at=? WHERE id=?", params![i.title.trim(), body, old.body == i.body, tx.now, id])?;
            id
        }
        None => {
            let id = new_id("wft");
            tx.execute(
                "INSERT INTO workflow_tests(id,workspace_id,workflow_id,title,body,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?6)",
                params![id, ws, i.workflow_id, i.title.trim(), body, tx.now],
            )?;
            id
        }
    };
    get(tx, ws, &id)
}
async fn run(ctx: Ctx, i: WorkflowTestRun) -> Result<Vec<Run>> {
    let ws = ctx.workspace()?.to_string();
    let cases = ctx.read(|c| {
        runs::may_start(&ctx, c)?;
        library::get(c, &ws, &i.workflow_id)?;
        Ok(match &i.id {
            Some(id) => vec![get(c, &ws, id)?],
            None => list(c, &ws, &i.workflow_id)?,
        })
    })?;
    if cases.is_empty() {
        return Err(Error::invalid("This workflow has no tests yet.")
            .recovery("Save one first, for example from a run that went well."));
    }
    let mut out = vec![];
    for t in cases {
        let start = WorkflowStart {
            id: Some(i.workflow_id.clone()),
            version: i.version,
            input: t.body.input,
            trigger_node: t.body.trigger_node,
            pins: t.body.pins,
            dry_run: true,
            ..Default::default()
        };
        out.push(runs::run(&ctx, start, Some(t.id)).await?);
    }
    Ok(out)
}

/// Compare what came out with what was expected.
fn judge(c: &Connection, run: &Run, expect: &[Rule], now: Ms) -> Result<Vec<Checked>> {
    if run.state != RunState::Done {
        let why = run.error.as_ref().map_or_else(|| "It was stopped.".into(), |e| e.error.message.clone());
        return Ok(vec![Checked { ok: false, text: format!("It did not finish. {why}") }]);
    }
    if expect.is_empty() {
        return Ok(vec![Checked { ok: true, text: "It finished.".into() }]);
    }
    let plan = store::plan(c, &run.hash)?;
    let mut v = data::values(c, run, &plan, "", &data::wanted(&json!(expect)), now)?;
    v["output"] = run.output.clone().unwrap_or(Value::Null);
    let ctx = crate::expr::context(&v);
    expect
        .iter()
        .map(|r| {
            let got = crate::expr::fill_or_null(&r.value, &ctx)?;
            let want = crate::expr::fill_or_null(&r.to, &ctx)?;
            let name = r
                .value
                .as_str()
                .and_then(crate::expr::plain_path)
                .map_or_else(|| "The value".into(), |p| crate::expr::friendly(&p));
            let alone =
                matches!(r.op, Compare::Empty | Compare::NotEmpty | Compare::IsTrue | Compare::IsFalse);
            let op = chausar_kernel::enum_str(&r.op)?.replace('_', " ");
            let op = match r.op {
                Compare::Eq => "is".into(),
                Compare::Ne => "is not".into(),
                Compare::Gt => "is more than".into(),
                Compare::Gte => "is at least".into(),
                Compare::Lt => "is less than".into(),
                Compare::Lte => "is at most".into(),
                _ => op,
            };
            let text = |v: &Value| crate::engine::perform::brief(&crate::expr::text(v));
            let wish = if alone { format!("{name} {op}") } else { format!("{name} {op} {}", text(&want)) };
            Ok(match compare::holds(&got, r.op, &want, now) {
                Ok(true) => Checked { ok: true, text: format!("{wish}.") },
                Ok(false) => Checked {
                    ok: false,
                    text: format!(
                        "Expected: {wish}. It was {}.",
                        if got.is_null() { "empty".into() } else { text(&got) }
                    ),
                },
                Err(e) => Checked { ok: false, text: e.message },
            })
        })
        .collect()
}
struct Judge;
#[async_trait::async_trait]
impl JobHandler for Judge {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.payload::<ById>()?.id;
        job.k.db().write_as("system:workflows", |tx| {
            let run = store::run(tx, &id)?;
            let Some(t) = run.options.test_id.as_deref() else { return Ok(()) };
            let case = match get(tx, &run.workspace_id, t) {
                Ok(c) => c,
                Err(e) if e.code == Code::NotFound => return Ok(()),
                Err(e) => return Err(e),
            };
            let checks = judge(tx, &run, &case.body.expect, tx.now)?;
            let last = Outcomes {
                run_id: run.id.clone(),
                passed: checks.iter().all(|c| c.ok),
                version: run.version,
                at: tx.now,
                checks,
            };
            tx.execute(
                "UPDATE workflow_tests SET last=? WHERE id=?",
                params![serde_json::to_string(&last)?, case.id],
            )?;
            tx.emit(NewEvent::new(
                &run.workspace_id,
                "workflow_tests",
                "judged",
                &case.id,
                json!({"workflow_id": case.workflow_id, "passed": last.passed, "run_id": run.id}),
            ))?;
            Ok(())
        })?;
        Outcome::done()
    }
}

pub fn register(s: &mut Setup) {
    s.job("workflows.judge", Judge);
    let o = &mut s.ops;
    o.add(Op::read("workflows.tests", "List the tests of a workflow"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| list(db, &ws, &i.id))
    });
    o.add(Op::write("workflows.test_save", "Save a test").describe("An example to try the workflow with, results to use instead of running some steps, and what should come out."), |c: Ctx, i: WorkflowTestSave| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| save(tx, &ws, i))
    });
    o.add(Op::write("workflows.test_remove", "Remove a test"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            get(tx, &ws, &i.id)?;
            tx.execute("DELETE FROM workflow_tests WHERE id=?", [&i.id])?;
            Ok(DONE)
        })
    });
    o.add(
        Op::write("workflows.test_run", "Run the tests of a workflow").describe(
            "Runs each test as a dry run, so nothing is sent or changed. The results appear on the tests.",
        ).ready(|ctx, _| async move { ctx.read(|db| runs::may_start(&ctx, db)) }),
        run,
    );
}
