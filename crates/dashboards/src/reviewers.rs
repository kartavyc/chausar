//! A workspace pairing normally sees the entire dashboard. Once the owner selects
//! individual reviewers, only the named pages are delivered to each device.
//! Keep the restriction even with no grants, including on workspace transfer.
mod edits;
mod fields;

use crate::{
    discussion, doc, hash,
    store::{self, Dashboard},
};
use chausar_kernel::{
    Actor, Code, Ctx, Effect, Error, NewEvent, Op, Result, Role, Tx, base, new_id, op::Registry,
    people::nothing_here,
};
use chausar_server::{
    devices::{page_reader, team_access},
    teammates,
};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageReviewersIn {
    id: String,
    page: String,
    version: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetPageReviewer {
    id: String,
    page: String,
    version: u32,
    revision: String,
    device_id: String,
    /// Explicit null removes this grant. An omitted choice is not a revocation.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    first_version: Option<u32>,
    /// Only for an existing member reviewer. Omission keeps page access read-only.
    edit_widget: Option<String>,
    /// Restrict this list edit to a single choice or checkbox value.
    #[serde(default, deserialize_with = "present_value")]
    edit_value: Option<serde_json::Value>,
    /// Required to widen an existing single-value grant.
    all_values: Option<bool>,
}

// Explicit null is not a choice. Treat it as an invalid value instead of silently
// dropping the restriction on a new grant. Legacy clients omit the field.
fn present_value<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(d).map(Some)
}

#[derive(Serialize, JsonSchema)]
struct PageReviewer {
    device_id: String,
    name: String,
    role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    first_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit_widget: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit_value: Option<serde_json::Value>,
    #[serde(skip)]
    device_revision: i64,
}

#[derive(Serialize, JsonSchema)]
struct PageReviewers {
    restricted: bool,
    revision: String,
    devices: Vec<PageReviewer>,
    versions: Vec<u32>,
    lists: Vec<edits::PageListChoice>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageReviewIn {
    id: String,
    page: String,
    version: Option<u32>,
}

#[derive(Serialize, JsonSchema)]
struct PageReview {
    page: doc::Page,
    version: u32,
    first_version: u32,
    current: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit: Option<edits::PageListGrant>,
}

fn changed() -> Error {
    Error::conflict("Page access changed. Open the sharing settings again.")
}

fn active(db: &Connection, ws: &str) -> Result<bool> {
    Ok(base::workspace(db, ws)?.state == base::WorkspaceState::Active
        && !chausar_kernel::hold::is_held(db, ws)?)
}

// A missing version or a removed and later recreated page breaks continuity.
fn versions(db: &Connection, d: &Dashboard, page: &str) -> Result<Vec<u32>> {
    let mut q = db.prepare(
        "SELECT version, EXISTS(SELECT 1 FROM json_each(v.doc,'$.pages') WHERE value->>'$.id'=?)
         FROM dashboard_versions v WHERE dashboard_id=? AND version<=? ORDER BY version DESC",
    )?;
    let mut rows = q.query(params![page, d.id, d.version])?;
    let mut versions = Vec::new();
    for v in (1..=d.version).rev() {
        let Some(row) = rows.next()? else { break };
        if row.get::<_, u32>(0)? != v || !row.get::<_, bool>(1)? {
            break;
        }
        versions.push(v);
    }
    Ok(versions)
}

fn settings(c: &Ctx, db: &Connection, target: &PageReviewersIn) -> Result<PageReviewers> {
    if !c.is_host_owner() || c.is_local_script() || c.model_request().is_some() || c.approval().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can change page access."));
    }
    let ws = c.workspace()?;
    let now = c.k.now();
    let d = store::get(db, now, ws, &target.id)?;
    if d.version != target.version {
        return Err(discussion::outdated(d.version));
    }
    if !active(db, ws)? || !d.pages.iter().any(|p| p.id == target.page) {
        return Err(nothing_here());
    }
    let versions = versions(db, &d, &target.page)?;
    let lists = edits::choices(db, ws, &d, &target.page);
    let audience = team_access(db, ws, &c.actor, now)?;
    let mut devices = Vec::new();
    let mut generations = Vec::new();
    let mut q = db.prepare(
        "SELECT d.handoff_revision, g.first_version, g.edit_binding FROM devices d
         LEFT JOIN dashboard_page_reviewers g ON g.device_id=d.id AND g.device_revision=d.handoff_revision
             AND g.dashboard_id=? AND g.page_id=?
         WHERE d.id=? AND d.platform IS NOT 'Chrome panel'
           AND (d.scim_user IS NULL OR EXISTS (
             SELECT 1 FROM scim_users u JOIN scim_directories s ON s.id=u.directory
             WHERE u.id=d.scim_user AND u.state='active' AND d.workspaces=json_array(s.room)))",
    )?;
    for person in audience.readers {
        let mut rows = q.query(params![d.id, target.page, person.device_id])?;
        let Some(row) = rows.next()? else { continue };
        let device_revision = row.get(0)?;
        let first_version: Option<u32> = row.get(1)?;
        // A device limited to chosen agents cannot use dashboards. Keep
        // an existing assignment visible so the owner can still revoke it.
        if first_version.is_none() && c.k.scope_in(db, &person.device_id, ws)?.is_some() {
            continue;
        }
        let binding: Option<String> = row.get(2)?;
        let (edit_widget, edit_value) = binding
            .as_deref()
            .and_then(|b| edits::resolve(&lists, b))
            .map(|(list, value)| (Some(list.widget.clone()), value))
            .unwrap_or_default();
        generations.push(device_revision);
        devices.push(PageReviewer {
            device_id: person.device_id,
            name: person.name,
            role: person.role,
            first_version,
            edit_widget,
            edit_value,
            device_revision,
        });
    }
    // A fresh generation also distinguishes revoke/regrant with identical fields.
    let links: (i64, i64) = db.query_row(
        "SELECT count(*),count(revoked_at) FROM dashboard_shares WHERE dashboard_id=?",
        [&d.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let alerts: String = db.query_row(
        "SELECT json_group_array(id) FROM (
           SELECT id FROM dashboard_alerts WHERE dashboard_id=? AND enabled=1 ORDER BY id)",
        [&d.id],
        |r| r.get(0),
    )?;
    // A confirmation must not outlive the host login or a workspace lock.
    // Updating a link in place or editing an alert can also leave its id unchanged.
    let last_change: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events INDEXED BY events_entity
         WHERE workspace_id=?1 AND entity_id IN (?1,?2)
         AND ((topic='holds' AND entity_id=?1)
           OR (topic='dashboards' AND entity_id=?2 AND kind IN ('published','alert_saved')))",
        params![ws, d.id],
        |r| r.get(0),
    )?;
    let owner = chausar_server::desktop_account_scope(db, now)?;
    let revision = hash(
        &json!([
            ws,
            d.id,
            d.version,
            target.page,
            d.reviewer_revision,
            d.held_by,
            owner,
            last_change,
            links,
            alerts,
            audience.revision,
            devices,
            generations,
            lists.iter().map(|l| &l.binding).collect::<Vec<_>>(),
            versions
        ])
        .to_string(),
    );
    Ok(PageReviewers { restricted: d.restricted, revision, devices, versions, lists })
}

fn change(c: &Ctx, tx: &Tx, i: SetPageReviewer) -> Result<PageReviewers> {
    let target = PageReviewersIn { id: i.id, page: i.page, version: i.version };
    let before = settings(c, tx, &target)?;
    let reviewer = before.devices.iter().find(|p| p.device_id == i.device_id).ok_or_else(changed)?;
    if i.revision != before.revision
        || i.first_version.is_some_and(|v| !before.versions.contains(&v))
        || (i.first_version.is_some() && tx.agent_scope(&i.device_id, c.workspace()?)?.is_some())
        || (i.first_version.is_none() && reviewer.first_version.is_none())
        || (i.all_values == Some(false) && i.edit_value.is_none())
        || (i.all_values == Some(true) && (i.edit_value.is_some() || i.edit_widget.is_none()))
        || (reviewer.edit_value.is_some()
            && i.edit_widget.is_some()
            && i.edit_value.is_none()
            && i.all_values != Some(true))
    {
        return Err(changed());
    }
    let binding = match i.edit_widget {
        None if i.edit_value.is_none() => None,
        Some(widget)
            if reviewer.role == Role::Member
                && i.first_version.is_some()
                && i.first_version == reviewer.first_version =>
        {
            Some(
                before
                    .lists
                    .iter()
                    .find(|l| l.widget == widget)
                    .ok_or_else(changed)?
                    .bind(i.edit_value.as_ref())?,
            )
        }
        _ => return Err(changed()),
    };
    tx.execute(
        "DELETE FROM dashboard_page_reviewers WHERE dashboard_id=? AND page_id=? AND device_id=?",
        params![target.id, target.page, i.device_id],
    )?;
    if let Some(first) = i.first_version {
        tx.execute(
            "INSERT INTO dashboard_page_reviewers(dashboard_id,page_id,device_id,device_revision,first_version,edit_binding)
             VALUES(?,?,?,?,?,?)",
            params![target.id, target.page, i.device_id, reviewer.device_revision, first, binding],
        )?;
    }
    restrict(c, tx, &target.id, before.restricted, "access_changed")?;
    settings(c, tx, &target)
}

fn restrict(c: &Ctx, tx: &Tx, id: &str, restricted: bool, event: &str) -> Result<()> {
    tx.execute("UPDATE dashboards SET reviewer_revision=? WHERE id=?", params![new_id("access"), id])?;
    tx.execute(
        "UPDATE dashboard_shares SET revoked_at=? WHERE dashboard_id=? AND revoked_at IS NULL",
        params![tx.now, id],
    )?;
    if !restricted {
        // An insight would disclose the watched card and figures to the whole workspace.
        tx.execute("UPDATE dashboard_alerts SET enabled=0 WHERE dashboard_id=?", [id])?;
    }
    // A generic refresh only. The workspace feed must never contain a roster.
    tx.emit(NewEvent::new(c.workspace()?, "dashboards", event, id, json!({})))?;
    Ok(())
}

// The protected transport must still own this pairing, in its original role
// and continuous workspace grant. A claimed device, name or email proves nothing.
fn grants(c: &Ctx, db: &Connection, d: &Dashboard) -> Result<HashMap<String, u32>> {
    let ws = c.workspace()?;
    let Actor::Person { device_id, .. } = &c.actor else { return Ok(HashMap::new()) };
    if !active(db, ws)?
        || c.authenticated_device() != Some(device_id.as_str())
        || c.k.scope_in(db, device_id, ws)?.is_some()
        || !teammates::theirs(db, device_id)?.is_some_and(|rooms| rooms.contains(ws))
        || page_reader::identity(c, db, ws, c.k.now()).is_err()
    {
        return Ok(HashMap::new());
    }
    let mut q = db.prepare_cached(
        "SELECT g.page_id,g.first_version FROM dashboard_page_reviewers g
         JOIN devices d ON d.id=g.device_id AND d.handoff_revision=g.device_revision
         WHERE g.dashboard_id=? AND g.device_id=? AND g.first_version<=?",
    )?;
    Ok(q.query_map(params![d.id, device_id, d.version], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn visible(c: &Ctx, db: &Connection, mut d: Dashboard) -> Result<Option<Dashboard>> {
    if d.restricted && !matches!(c.actor, Actor::Owner) {
        let allowed = grants(c, db, &d)?;
        d.pages.retain(|p| allowed.contains_key(&p.id));
        if d.pages.is_empty() {
            return Ok(None);
        }
    }
    Ok(Some(d))
}

pub(super) fn list(c: &Ctx) -> Result<Vec<Dashboard>> {
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let mut out = Vec::new();
        for d in store::list(&db, c.k.now(), c.workspace()?)? {
            if let Some(d) = visible(c, &db, d)? {
                out.push(d);
            }
        }
        Ok(out)
    })
}

pub(super) fn get(c: &Ctx, id: &str) -> Result<Dashboard> {
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let d = store::get(&db, c.k.now(), c.workspace()?, id)?;
        visible(c, &db, d)?.ok_or_else(nothing_here)
    })
}

fn review(c: &Ctx, db: &Connection, i: PageReviewIn) -> Result<PageReview> {
    let ws = c.workspace()?;
    let d = store::get(db, c.k.now(), ws, &i.id)?;
    let current_page = d.pages.iter().find(|p| p.id == i.page).ok_or_else(nothing_here)?;
    // The local owner can inspect a single saved report without restoring
    // the board or running its other pages. Do not extend any device grant.
    if !d.restricted
        && (!crate::reports::is_report(current_page)
            || !c.is_host_owner()
            || c.is_local_script()
            || c.model_request().is_some()
            || c.approval().is_some())
    {
        return Err(nothing_here());
    }
    let first_version = if matches!(c.actor, Actor::Owner) {
        versions(db, &d, &i.page)?.last().copied().ok_or_else(nothing_here)?
    } else {
        *grants(c, db, &d)?.get(&i.page).ok_or_else(nothing_here)?
    };
    let version = i.version.unwrap_or(d.version);
    if !(first_version..=d.version).contains(&version) {
        return Err(nothing_here());
    }
    let mut pages = store::version_doc(db, ws, &i.id, version)?.pages;
    doc::page_ids(&mut pages);
    let page = pages.into_iter().find(|p| p.id == i.page).ok_or_else(nothing_here)?;
    if !d.restricted && !crate::reports::is_report(&page) {
        return Err(nothing_here());
    }
    let edit = if d.restricted && version == d.version && d.pages.contains(&page) {
        edits::current(c, db, &d, &page.id)?
    } else {
        None
    };
    Ok(PageReview { page, version, first_version, current: d.version, edit })
}

/// Whole-dashboard operations cannot accept a filtered copy. This also
/// protects agent, workflow and member writes that return the saved document.
pub(super) fn full(d: Dashboard, owner: bool) -> Result<Dashboard> {
    if d.restricted && !owner {
        return Err(nothing_here());
    }
    Ok(d)
}

pub(super) fn read(c: &Ctx, db: &Connection, id: &str) -> Result<Dashboard> {
    full(store::get(db, c.k.now(), c.workspace()?, id)?, matches!(c.actor, Actor::Owner))
}

pub(super) fn edit(tx: &Tx, ws: &str, id: &str) -> Result<Dashboard> {
    full(store::get(tx, tx.now, ws, id)?, tx.actor() == "owner")
}

pub(super) fn publishable(d: &Dashboard) -> Result<()> {
    if d.restricted {
        return Err(Error::new(Code::Denied, "Pages shared with named reviewers cannot have public links."));
    }
    Ok(())
}

pub(super) fn register(o: &mut Registry) {
    edits::register(o);
    fields::register(o);
    o.add(
        Op::read("dashboards.page_reviewers", "Review page access").ui_only().owner_only(),
        |c: Ctx, i: PageReviewersIn| async move {
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                settings(&c, &db, &i)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "dashboards.set_page_reviewer", "Change page access").ui_only().owner_only(),
        |c: Ctx, i: SetPageReviewer| async move { c.write(|tx| change(&c, tx, i)) },
    );
    o.add(
        Op::read("dashboards.page_review", "Read a shared page version").ui_only(),
        |c: Ctx, i: PageReviewIn| async move {
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                review(&c, &db, i)
            })
        },
    );
}
