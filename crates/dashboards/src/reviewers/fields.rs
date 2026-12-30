//! A member outside this workspace gets one cell of one page, once. The
//! destination never receives a source id, a query, or a full widget/record.
mod eligibility;
use super::{PageReviewersIn, active, changed, restrict, settings};
use crate::{
    doc, hash,
    store::{self, Dashboard},
};
use chausar_business::ops_objects;
use chausar_kernel::{
    Actor, Ctx, DONE, Done, Effect, Empty, Op, Result, Role, Tx, new_id, op::Registry, people::nothing_here,
};
use chausar_server::{devices::page_reader, teammates};
use eligibility::{choices, reviewers};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const DAY: i64 = 86_400_000;

#[derive(Serialize, JsonSchema)]
struct FieldReviewer {
    device_id: String,
    name: String,
    destination: String,
    workspace: String,
    #[serde(skip)]
    scope: String,
}

#[derive(Serialize, JsonSchema)]
struct PageFieldChoice {
    widget: String,
    table: String,
    record_type: String,
    record_id: String,
    record_version: u32,
    record: String,
    field: String,
    label: String,
    current: Value,
    values: Vec<Value>,
    #[serde(skip)]
    binding: String,
}

#[derive(Serialize, JsonSchema)]
struct PageFieldAccess {
    revision: String,
    restricted: bool,
    page_title: String,
    reviewers: Vec<FieldReviewer>,
    choices: Vec<PageFieldChoice>,
    grants: Vec<GrantedField>,
}

#[derive(Serialize, JsonSchema)]
struct GrantedField {
    device_id: String,
    destination: String,
    record_id: String,
    widget: String,
    shared: SharedPageField,
}

#[derive(Serialize, JsonSchema)]
struct SharedPageField {
    revision: String,
    page: String,
    version: u32,
    record: String,
    label: String,
    current: Value,
    values: Vec<Value>,
    expires_at: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetPageField {
    target: PageReviewersIn,
    revision: String,
    device_id: String,
    destination: String,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    grant: Option<PageFieldGrant>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageFieldGrant {
    widget: String,
    record_id: String,
    record_version: u32,
    field: String,
    values: Vec<Value>,
    expires_at: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SubmitPageField {
    revision: String,
    value: Value,
}

fn page_at(db: &Connection, ws: &str, d: &Dashboard, page: &str) -> Result<doc::Page> {
    let mut pages = store::version_doc(db, ws, &d.id, d.version)?.pages;
    doc::page_ids(&mut pages);
    pages.into_iter().find(|p| p.id == page && d.pages.contains(p)).ok_or_else(changed)
}

fn binding(reviewer: &FieldReviewer, choice: &PageFieldChoice, indices: &[usize], expires: i64) -> String {
    hash(&json!([reviewer.scope, choice.binding, indices, expires]).to_string())
}

struct Saved {
    source: String,
    board: String,
    page: String,
    device: String,
    destination: String,
    record: String,
    widget: String,
    indices: Vec<usize>,
    expires: i64,
    binding: String,
    revision: String,
}

impl Saved {
    fn resolve(
        &self,
        d: &Dashboard,
        page: &doc::Page,
        people: &[FieldReviewer],
        rows: &[PageFieldChoice],
    ) -> Option<GrantedField> {
        let reviewer =
            people.iter().find(|p| p.device_id == self.device && p.destination == self.destination)?;
        let row = rows.iter().find(|r| r.widget == self.widget && r.record_id == self.record)?;
        if !d.restricted || self.binding != binding(reviewer, row, &self.indices, self.expires) {
            return None;
        }
        let values = self.indices.iter().map(|&i| row.values.get(i).cloned()).collect::<Option<Vec<_>>>()?;
        Some(GrantedField {
            device_id: self.device.clone(),
            destination: self.destination.clone(),
            record_id: self.record.clone(),
            widget: self.widget.clone(),
            shared: SharedPageField {
                // An access change requires the device to reload even when
                // the grant itself remains active.
                revision: format!(
                    "{}.{}",
                    self.revision,
                    hash(&json!([self.revision, d.reviewer_revision]).to_string())
                ),
                page: page.title.clone(),
                version: d.version,
                record: row.record.clone(),
                label: row.label.clone(),
                current: row.current.clone(),
                values,
                expires_at: self.expires,
            },
        })
    }
}

fn saved(
    db: &Connection,
    now: i64,
    board: Option<(&str, &str)>,
    reader: Option<(&str, &str)>,
    revision: Option<&str>,
) -> Result<Vec<Saved>> {
    let mut q = db.prepare(
        "SELECT d.workspace_id,g.* FROM dashboard_page_fields g JOIN dashboards d ON d.id=g.dashboard_id
         WHERE g.expires_at>?1 AND d.archived_at IS NULL AND
          ((g.dashboard_id=?2 AND g.page_id=?3) OR (g.device_id=?4 AND g.destination=?5))
          AND (?6 IS NULL OR g.revision=?6) ORDER BY g.revision",
    )?;
    let (id, page) = board.unzip();
    let (device, room) = reader.unzip();
    Ok(q.query_map(params![now, id, page, device, room, revision], |r| {
        Ok(Saved {
            source: r.get("workspace_id")?,
            board: r.get("dashboard_id")?,
            page: r.get("page_id")?,
            device: r.get("device_id")?,
            destination: r.get("destination")?,
            record: r.get("record_id")?,
            widget: r.get("widget")?,
            indices: chausar_kernel::json_col(r, "choices")?,
            expires: r.get("expires_at")?,
            binding: r.get("binding")?,
            revision: r.get("revision")?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

fn preview(c: &Ctx, db: &Connection, target: &PageReviewersIn) -> Result<PageFieldAccess> {
    let before = settings(c, db, target)?;
    let ws = c.workspace()?;
    let d = store::get(db, c.k.now(), ws, &target.id)?;
    let page = page_at(db, ws, &d, &target.page)?;
    let reviewers = reviewers(c, db, ws, None)?;
    let choices = choices(db, ws, &d, &page, c.k.now(), None);
    let grants: Vec<_> = saved(db, c.k.now(), Some((&d.id, &page.id)), None, None)?
        .into_iter()
        .filter_map(|g| g.resolve(&d, &page, &reviewers, &choices))
        .collect();
    let revision = hash(
        &json!([
            before.revision,
            page.title,
            reviewers,
            grants,
            reviewers.iter().map(|r| &r.scope).collect::<Vec<_>>(),
            choices.iter().map(|r| &r.binding).collect::<Vec<_>>()
        ])
        .to_string(),
    );
    Ok(PageFieldAccess {
        revision,
        restricted: before.restricted,
        page_title: page.title,
        reviewers,
        choices,
        grants,
    })
}

fn set(c: &Ctx, tx: &Tx, i: SetPageField) -> Result<Done> {
    let before = preview(c, tx, &i.target)?;
    if before.revision != i.revision {
        return Err(changed());
    }
    let person = before
        .reviewers
        .iter()
        .find(|p| p.device_id == i.device_id && p.destination == i.destination)
        .ok_or_else(changed)?;
    let (id, page) = (&i.target.id, &i.target.page);
    tx.execute(
        "DELETE FROM dashboard_page_fields WHERE dashboard_id=? AND page_id=? AND device_id=?",
        params![id, page, i.device_id],
    )?;
    if let Some(g) = i.grant {
        let row = before
            .choices
            .iter()
            .find(|r| {
                r.widget == g.widget
                    && r.record_id == g.record_id
                    && r.record_version == g.record_version
                    && r.field == g.field
            })
            .ok_or_else(changed)?;
        if g.values.is_empty()
            || g.values.len() > row.values.len()
            || !(tx.now + 1..=tx.now + 7 * DAY).contains(&g.expires_at)
        {
            return Err(changed());
        }
        let mut indices = vec![];
        for v in g.values {
            let index = row.values.iter().position(|x| *x == v).ok_or_else(changed)?;
            if indices.contains(&index) {
                return Err(changed());
            }
            indices.push(index);
        }
        tx.execute(
            "INSERT INTO dashboard_page_fields(dashboard_id,page_id,device_id,destination,widget,
             record_id,choices,expires_at,binding,revision) VALUES(?,?,?,?,?,?,?,?,?,?)",
            params![
                id,
                page,
                i.device_id,
                i.destination,
                row.widget,
                row.record_id,
                json!(indices).to_string(),
                g.expires_at,
                binding(person, row, &indices, g.expires_at),
                hash(&new_id("field"))
            ],
        )?;
    } else if !before.grants.iter().any(|g| g.device_id == i.device_id && g.destination == i.destination) {
        return Err(changed());
    }
    restrict(c, tx, id, before.restricted, "field_access")?;
    Ok(DONE)
}

// No caller-supplied object or workspace identifiers. A reference is only
// useful to the original authenticated reader in the chosen destination.
fn resolve(
    c: &Ctx,
    db: &Connection,
    revision: Option<&str>,
) -> Result<Vec<(Saved, SharedPageField, PageFieldChoice)>> {
    let Actor::Person { device_id, role: Role::Member } = &c.actor else { return Err(nothing_here()) };
    let room = c.workspace()?;
    if c.authenticated_device() != Some(device_id)
        || c.protected_device() != Some(device_id)
        || c.model_request().is_some()
        || c.approval().is_some()
        || !active(db, room)?
        || !teammates::theirs(db, device_id)?.is_some_and(|t| t.contains(room))
        || c.k.scope_in(db, device_id, room)?.is_some()
        || page_reader::identity(c, db, room, c.k.now()).is_err()
    {
        return Err(nothing_here());
    }
    let mut out = vec![];
    let reference = revision.map(|r| r.split_once('.').map(|v| v.0).ok_or_else(nothing_here)).transpose()?;
    for g in saved(db, c.k.now(), None, Some((device_id, room)), reference)? {
        if !active(db, &g.source)? {
            continue;
        }
        let people = reviewers(c, db, &g.source, Some(device_id))?;
        if people.is_empty() {
            continue;
        }
        let d = store::get(db, c.k.now(), &g.source, &g.board)?;
        let Ok(page) = page_at(db, &g.source, &d, &g.page) else { continue };
        let rows = choices(db, &g.source, &d, &page, c.k.now(), Some(&g));
        if let Some(grant) = g.resolve(&d, &page, &people, &rows)
            && let Some(row) = rows.into_iter().next()
        {
            out.push((g, grant.shared, row));
        }
    }
    Ok(out)
}

fn submit(c: &Ctx, tx: &Tx, i: SubmitPageField) -> Result<Done> {
    let (g, shown, row) = resolve(c, tx, Some(&i.revision))?.pop().ok_or_else(nothing_here)?;
    if shown.revision != i.revision || !shown.values.contains(&i.value) || g.expires <= c.k.now() {
        return Err(nothing_here());
    }
    ops_objects::update_page_field(
        c,
        tx,
        &g.source,
        (&row.record_id, row.record_version),
        row.field,
        i.value,
        format!("page:{}:{}:{}", g.board, g.page, shown.version),
    )?;
    tx.execute("DELETE FROM dashboard_page_fields WHERE revision=?", [g.revision])?;
    Ok(DONE)
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::read("dashboards.page_fields", "Review one-time field access").ui_only().owner_only(),
        |c: Ctx, i: PageReviewersIn| async move {
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                preview(&c, &db, &i)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "dashboards.set_page_field", "Change one-time field access")
            .ui_only()
            .owner_only(),
        |c: Ctx, i: SetPageField| async move { c.write(|tx| set(&c, tx, i)) },
    );
    o.add(
        Op::read("dashboards.shared_fields", "Read fields shared with this device").ui_only(),
        |c: Ctx, _: Empty| async move {
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                resolve(&c, &db, None).map(|items| items.into_iter().map(|(_, s, _)| s).collect::<Vec<_>>())
            })
            .map_err(|_| nothing_here())
        },
    );
    o.add(
        Op::write("dashboards.submit_page_field", "Save a shared field once").ui_only().for_team(),
        |c: Ctx, i: SubmitPageField| async move {
            // A validation or query error must not name any hidden column or record.
            c.write(|tx| submit(&c, tx, i)).map_err(|_| nothing_here())
        },
    );
}
