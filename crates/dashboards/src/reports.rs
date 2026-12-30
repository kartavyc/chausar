//! Static report pages are part of the versioned document. A generic save may
//! move one intact, never create one with a claimed author or replace its body.
use crate::{
    doc::{Doc, Layout, Page, Widget},
    report_calendar::{self, ReportCalendarCheck},
    report_html,
    report_research::{self, ReportEvidence},
    report_run::{self, ReportRunCheck},
    store::{self, Dashboard},
};
use chausar_kernel::{Actor, Code, Ctx, Effect, Error, Op, Result, Tx, new_id, op::Registry, shown::Shown};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportPreviewIn {
    format: String,
    body: String,
    #[serde(default)]
    calendar: Option<ReportCalendarCheck>,
    #[serde(default)]
    research: Option<Vec<ReportEvidence>>,
    #[serde(default)]
    brief: Option<ReportRunCheck>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportSave {
    id: String,
    version: u32,
    #[serde(default)]
    page: Option<String>,
    title: String,
    format: String,
    body: String,
    #[serde(default)]
    calendar: Option<ReportCalendarCheck>,
    #[serde(default)]
    research: Option<Vec<ReportEvidence>>,
    #[serde(default)]
    brief: Option<ReportRunCheck>,
}
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportRemove {
    id: String,
    version: u32,
    page: String,
}

pub(crate) fn is_report(page: &Page) -> bool {
    page.widgets.iter().any(|w| w.kind == "report")
}

pub(crate) fn strip_sources(board: &mut Dashboard) {
    for w in board.pages.iter_mut().flat_map(|p| &mut p.widgets).filter(|w| w.kind == "report") {
        w.options.remove("body");
    }
}

fn protected() -> Error {
    Error::conflict("Keep report pages unchanged. Open the report to edit or remove it.")
}

/// A list response deliberately omits the source. Allow a save made with that
/// response if (and only if) the original version and every other field match.
pub(crate) fn preserve(pages: &mut [Page], old: &[Page], current: bool) -> Result<()> {
    let reports = |p: &&Page| is_report(p);
    let count = pages.iter().filter(reports).count();
    if old.iter().filter(reports).count() != count || (count > 0 && !current) {
        return Err(protected());
    }
    for new in pages.iter_mut().filter(|p| is_report(p)) {
        let Some(prior) = old.iter().find(|p| p.id == new.id && is_report(p)) else {
            return Err(protected());
        };
        if let [w] = new.widgets.as_mut_slice()
            && !w.options.contains_key("body")
            && let Some(body) = prior.widgets.first().and_then(|w| w.options.get("body"))
        {
            w.options.insert("body".into(), body.clone());
        }
        if new != prior {
            return Err(protected());
        }
    }
    Ok(())
}

pub(crate) fn parts(w: &Widget) -> Result<(&str, &str)> {
    let get = |key: &str| w.options.get(key).and_then(Value::as_str).ok_or_else(protected);
    Ok((get("format")?, get("body")?))
}

fn title(s: &str) -> Result<&str> {
    let s = s.trim();
    if s.is_empty() || s.chars().count() > 120 || s.chars().any(char::is_control) {
        return Err(Error::invalid("Give the report a title of up to 120 characters."));
    }
    Ok(s)
}

fn denied() -> Error {
    Error::new(Code::Denied, "Only the owner or the agent that wrote this report can change it.")
}

fn source(d: &Dashboard, version: u32, page: Option<&str>, actor: &str) -> Result<Option<usize>> {
    if d.version != version {
        return Err(Error::conflict("Someone changed this dashboard since you opened it.")
            .data(json!({"version":d.version})));
    }
    let Some(page) = page else { return Ok(None) };
    let idx = d.pages.iter().position(|p| p.id == page && is_report(p)).ok_or_else(protected)?;
    if actor != "owner"
        && d.pages[idx].widgets[0].options.get("author").and_then(Value::as_str) != Some(actor)
    {
        return Err(denied());
    }
    Ok(Some(idx))
}

fn writer(c: &Ctx) -> Result<()> {
    if !matches!(c.actor, Actor::Owner | Actor::Agent { .. }) {
        return Err(denied());
    }
    Ok(())
}

fn put(tx: &Tx, ws: &str, i: &ReportSave) -> Result<Dashboard> {
    let board = crate::reviewers::edit(tx, ws, &i.id)?;
    let idx = source(&board, i.version, i.page.as_deref(), tx.actor())?;
    let old = idx.map(|n| &board.pages[n]);
    let title = title(&i.title)?.to_owned();
    let author =
        old.and_then(|p| p.widgets[0].options.get("author").and_then(Value::as_str)).unwrap_or(tx.actor());
    let page = Page {
        id: old.map_or_else(|| new_id("pg"), |p| p.id.clone()),
        title: title.clone(),
        widgets: vec![Widget {
            id: old.map_or_else(|| new_id("wdg"), |p| p.widgets[0].id.clone()),
            kind: "report".into(),
            title,
            query: None,
            options: [
                ("format".to_owned(), Value::String(i.format.clone())),
                ("body".to_owned(), Value::String(i.body.clone())),
                ("author".to_owned(), Value::String(author.to_owned())),
            ]
            .into_iter()
            .collect(),
            layout: Layout { x: 0, y: 0, w: 12, h: 6 },
        }],
    };
    if old == Some(&page) {
        return Ok(board);
    }
    let mut doc = Doc { title: board.title, pages: board.pages };
    if let Some(n) = idx {
        doc.pages[n] = page
    } else {
        doc.pages.push(page)
    }
    crate::doc::normalise(&mut doc)?;
    store::save_report(tx, ws, &i.id, &doc, i.version, "Saved a report page")
}

fn remove(tx: &Tx, ws: &str, i: ReportRemove) -> Result<Dashboard> {
    let board = crate::reviewers::edit(tx, ws, &i.id)?;
    let idx = source(&board, i.version, Some(&i.page), tx.actor())?.ok_or_else(protected)?;
    if board.pages.len() == 1 {
        return Err(Error::invalid("Add another page before removing the last report."));
    }
    let mut doc = Doc { title: board.title, pages: board.pages };
    doc.pages.remove(idx);
    store::save_report(tx, ws, &i.id, &doc, i.version, "Removed a report page")
}

/// Show the exact existing title and the source being changed, never a supplied
/// label for a different page. Version is checked again inside the write.
async fn shown(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    writer(&c)?;
    let id = v["id"].as_str().ok_or_else(protected)?;
    let board = c.read(|db| crate::reviewers::read(&c, db, id))?;
    let version = v["version"].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(protected)?;
    let idx = source(&board, version, v["page"].as_str(), &c.actor.to_string())?;
    let mut lines =
        vec![Shown::new("Dashboard", board.title), Shown::new("Visible to", "Everyone in this workspace")];
    if let Some(n) = idx {
        lines.push(Shown::new("Current report", &board.pages[n].title));
        lines.push(Shown::new("Current text", parts(&board.pages[n].widgets[0])?.1));
    }
    if let Some(text) = v["body"].as_str() {
        lines.push(Shown::new("Report title", v["title"].as_str().unwrap_or_default()));
        lines.push(Shown::new("Format", v["format"].as_str().unwrap_or_default()));
        lines.push(Shown::new("New text", text));
    }
    Ok(lines)
}

async fn verify_sources(
    c: &Ctx,
    format: &str,
    body: &str,
    calendar: Option<&ReportCalendarCheck>,
    research: Option<&[ReportEvidence]>,
    brief: Option<&ReportRunCheck>,
) -> Result<()> {
    if let Some(check) = brief {
        check.verify(c, format, body).await?;
    }
    if let Some(check) = calendar {
        check.verify(c, format, body).await?;
    }
    if let Some(records) = research {
        report_research::verify(c, records, format, body).await?;
    }
    Ok(())
}

// Re-read through the caller's own local operations. If a commit races that
// read, retry the read under a fresh observation, never the dashboard write.
async fn save<T>(c: &Ctx, input: &ReportSave, mut action: impl FnOnce(&Tx) -> Result<T>) -> Result<T> {
    if input.calendar.is_none() && input.research.is_none() && input.brief.is_none() {
        return c.write(action);
    }
    let observer = c.k.db().observe_commits()?;
    for _ in 0..3 {
        let version = observer.version()?;
        verify_sources(
            c,
            &input.format,
            &input.body,
            input.calendar.as_ref(),
            input.research.as_deref(),
            input.brief.as_ref(),
        )
        .await?;
        match c.write(|tx| {
            if observer.version()? != version {
                return Ok(Err(action));
            }
            Ok(Ok(action(tx)?))
        })? {
            Ok(saved) => return Ok(saved),
            Err(retry) => action = retry,
        }
    }
    Err(if input.brief.is_some() {
        report_run::changed()
    } else if input.research.is_some() {
        report_research::changed()
    } else {
        report_calendar::changed()
    })
}

pub fn register(o: &mut Registry) {
    report_calendar::register(o);
    report_run::register(o);
    o.add(Op::read("dashboards.report_preview","Preview a report page")
        .describe("Check up to 64 KiB of static html or markdown. Use headings, paragraphs, lists and tables. No scripts, links, images, forms or remote content. Nothing is saved."),
        |c:Ctx,i:ReportPreviewIn| async move {
            c.workspace()?;
            let preview = report_html::preview(&i.format,&i.body)?;
            verify_sources(&c, &i.format, &i.body, i.calendar.as_ref(), i.research.as_deref(), i.brief.as_ref()).await?;
            Ok(preview)
        });
    o.add(Op::write("dashboards.report_save","Save a report page")
        .describe("Add a workspace-visible report to an existing dashboard, or update your own report by page ID. Use dashboards.get for the latest version and dashboards.report_preview to check the exact body. Format is html or markdown. Shared snapshots include reports.")
        .shows_or(shown),
        |c:Ctx,i:ReportSave| async move {
            writer(&c)?;
            let ws=c.workspace()?;
            title(&i.title)?;
            report_html::fragment(&i.format,&i.body)?;
            save(&c,&i, |tx| {
                crate::page_routine::made(&c,tx,ws,put(tx,ws,&i)?)
            }).await
        });
    o.add(Op::new(Effect::Delete,"dashboards.report_remove","Remove a report page").shows_or(shown)
        .describe("Remove a report by page ID from the current dashboard. Old versions and previously shared copies do not change."),
        |c:Ctx,i:ReportRemove| async move {
            writer(&c)?;
            let ws=c.workspace()?;
            c.write(|tx|remove(tx,ws,i))
        });
}
