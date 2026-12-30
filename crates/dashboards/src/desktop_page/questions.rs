use super::{Page, checked, host};
use chausar_kernel::{Ctx, Kernel, Result};
use chausar_server::desktop_questions::{self as desktop, Grant, unavailable};
use rusqlite::{Connection, OptionalExtension};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct QuestionStatus {
    target: Page,
    launcher: String,
}

#[derive(Serialize, JsonSchema)]
pub(super) struct DesktopQuestion {
    run_id: String,
    state: String,
    text: Option<String>,
}

pub(super) fn target(grant: &Grant) -> Page {
    Page {
        id: grant.target.id.clone(),
        page: grant.target.page.clone(),
        version: grant.target.version,
        scope: Some(grant.scope.clone()),
        launcher: Some(grant.id.clone()),
        revision: grant.revision.clone(),
    }
}

pub(super) fn matches(grant: &Grant, ws: &str, page: &Page) -> bool {
    grant.workspace == ws
        && grant.target.id == page.id
        && grant.target.page == page.page
        && grant.target.version == page.version
        && page.scope.as_deref() == Some(grant.scope.as_str())
        && page.launcher.as_ref().is_none_or(|id| id == &grant.id)
        && page.revision == grant.revision
}

pub(super) fn authorized(
    k: &Kernel,
    db: &Connection,
    ws: &str,
    launcher: &str,
    page: &Page,
) -> Result<(crate::doc::Page, Option<crate::question::Source>, String)> {
    let grant = Grant::read(k, launcher)?;
    if !matches(&grant, ws, page) {
        return Err(unavailable());
    }
    let current = checked(k, db, ws, &target(&grant))?;
    Ok((current.page, current.source?, grant.question_scope()))
}

pub(super) fn check_run(k: &Kernel, db: &Connection, ws: &str, key: &str) -> Result<()> {
    let (launcher, scope) = desktop::bound_scope(key).ok_or_else(unavailable)?;
    let grant = Grant::read(k, launcher)?;
    if grant.workspace != ws || grant.question_scope() != scope {
        return Err(unavailable());
    }
    checked(k, db, ws, &target(&grant))?.source.map(drop)
}

pub(super) async fn status(c: Ctx, i: QuestionStatus) -> Result<Option<DesktopQuestion>> {
    let ws = host(&c)?;
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let (_, _, scope) = authorized(&c.k, &db, ws, &i.launcher, &i.target)?;
        let (first, last) = desktop::key_range(&i.launcher, &scope);
        Ok(db
            .query_row(
                "SELECT id,state,CASE WHEN state='done' THEN result END FROM runs
                 WHERE workspace_id=? AND kind='ask' AND key>=? AND key<?
                 ORDER BY created_at DESC, rowid DESC LIMIT 1",
                [ws, first.as_str(), last.as_str()],
                |row| Ok(DesktopQuestion { run_id: row.get(0)?, state: row.get(1)?, text: row.get(2)? }),
            )
            .optional()?)
    })
}
