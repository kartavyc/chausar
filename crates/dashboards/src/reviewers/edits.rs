//! A reviewer can edit one configured column on one live table. This is
//! a narrower path to the member's own objects.update, never owner authority.
use super::{PageReviewIn, review};
use crate::{doc::Widget, hash, records, store::Dashboard};
use chausar_business::{query, types};
use chausar_kernel::{Actor, Ctx, DONE, Done, Error, Op, Result, Role, op::Registry, people::nothing_here};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Serialize, JsonSchema)]
pub(super) struct PageListChoice {
    pub widget: String,
    pub(super) table: String,
    pub(super) record_type: String,
    pub(super) field: String,
    pub(super) label: String,
    schema: u32,
    /// Each value can be granted on its own. The schema fixes both type and order.
    pub(super) values: Vec<Value>,
    #[serde(skip)]
    pub binding: String,
}

impl PageListChoice {
    // A bare binding is an existing whole-field grant. A suffix can only narrow it.
    pub(super) fn bind(&self, value: Option<&Value>) -> Result<String> {
        let Some(value) = value else { return Ok(self.binding.clone()) };
        let index = self.values.iter().position(|v| v == value).ok_or_else(super::changed)?;
        Ok(format!("{}:{index}", self.binding))
    }
}

pub(super) fn resolve<'a>(
    lists: &'a [PageListChoice],
    binding: &str,
) -> Option<(&'a PageListChoice, Option<Value>)> {
    let (key, index) = match binding.split_once(':') {
        Some((key, suffix)) => (key, Some(suffix.parse::<usize>().ok()?)),
        None => (binding, None),
    };
    let list = lists.iter().find(|l| l.binding == key)?;
    let value = match index {
        Some(i) => Some(list.values.get(i)?.clone()),
        None => None,
    };
    Some((list, value))
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct PageListGrant {
    id: String,
    page: String,
    version: u32,
    widget: String,
    field: String,
    schema: u32,
    revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    edit_value: Option<Value>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PageRecordChange {
    grant: PageListGrant,
    record_id: String,
    record_version: u32,
    value: Value,
}

// A stale table should never prevent the owner from revoking a reader.
pub(super) fn choices(db: &Connection, ws: &str, d: &Dashboard, page: &str) -> Vec<PageListChoice> {
    d.pages
        .iter()
        .filter(|p| p.id == page)
        .flat_map(|p| &p.widgets)
        .filter(|w| w.kind == "records")
        .filter_map(|w| {
            let key = w.options.get("change")?.as_str()?;
            let (name, _) = records::source(w).ok()?;
            let kind = types::get(db, ws, name).ok()?;
            let field = kind.field(key)?;
            if field.written_by.is_some() || kind.name != name {
                return None;
            }
            records::columns(w, &json!(kind)).ok()?;
            Some(PageListChoice {
                widget: w.id.clone(),
                table: w.title.clone(),
                record_type: name.to_owned(),
                field: key.to_owned(),
                label: field.title.clone(),
                schema: kind.version,
                values: match field.kind {
                    types::FieldKind::Boolean => vec![json!(true), json!(false)],
                    types::FieldKind::Select => field
                        .options
                        .iter()
                        .filter(|v| !v.is_empty() && v.trim() == *v)
                        .map(|v| json!(v))
                        .collect(),
                    _ => return None,
                },
                binding: hash(&json!([ws, d.id, d.version, page, w, kind]).to_string()),
            })
        })
        .collect()
}

// Called only after review checked this device's continuous page and workspace access.
pub(super) fn current(c: &Ctx, db: &Connection, d: &Dashboard, page: &str) -> Result<Option<PageListGrant>> {
    let Actor::Person { device_id, role: Role::Member } = &c.actor else { return Ok(None) };
    let ws = c.workspace()?;
    let binding: Option<String> = db.query_row(
        "SELECT edit_binding FROM dashboard_page_reviewers WHERE dashboard_id=? AND page_id=? AND device_id=?",
        params![d.id, page, device_id], |r| r.get(0),
    )?;
    let Some(binding) = binding else { return Ok(None) };
    let lists = choices(db, ws, d, page);
    let Some((choice, edit_value)) = resolve(&lists, &binding) else {
        return Ok(None);
    };
    // Regranting identical access or resuming a locked workspace needs a fresh cell review.
    let last_change: Option<i64> = db.query_row(
        "SELECT max(seq) FROM events INDEXED BY events_entity
         WHERE entity_id IN (?1,?2) AND (
           (workspace_id=?1 AND entity_id=?1 AND topic='holds') OR
           (workspace_id IS NULL AND entity_id=?2 AND topic='devices' AND kind='updated' AND data->>'$.agents'=1))",
        params![ws, device_id],
        |r| r.get(0),
    )?;
    Ok(Some(PageListGrant {
        id: d.id.clone(),
        page: page.into(),
        version: d.version,
        widget: choice.widget.clone(),
        field: choice.field.clone(),
        edit_value,
        schema: choice.schema,
        revision: hash(&json!([binding, device_id, d.reviewer_revision, last_change]).to_string()),
    }))
}

fn stale() -> Error {
    Error::conflict("This record or table changed. Close this review and choose again.")
}

fn checked(c: &Ctx, db: &Connection, i: &PageRecordChange) -> Result<Widget> {
    let g = &i.grant;
    let page = review(c, db, PageReviewIn { id: g.id.clone(), page: g.page.clone(), version: None })?;
    if page.edit.as_ref() != Some(g) || g.edit_value.as_ref().is_some_and(|v| v != &i.value) {
        return Err(stale());
    }
    let w = page.page.widgets.into_iter().find(|w| w.id == g.widget).ok_or_else(stale)?;
    let (name, _) = records::source(&w)?;
    let kind = types::get(db, c.workspace()?, name)?;
    let field = kind.field(&g.field).ok_or_else(stale)?;
    let allowed = match field.kind {
        types::FieldKind::Boolean => i.value.is_boolean(),
        types::FieldKind::Select => i.value.as_str().is_some_and(|v| {
            !v.is_empty() && v.trim() == v && field.options.iter().any(|option| option == v)
        }),
        _ => false,
    };
    if !allowed {
        return Err(stale());
    }
    Ok(w)
}

async fn update(c: Ctx, i: PageRecordChange) -> Result<Done> {
    if !matches!(c.actor, Actor::Person { role: Role::Member, .. }) {
        return Err(nothing_here());
    }
    let w = c.read(|db| {
        let db = db.unchecked_transaction()?;
        checked(&c, &db, &i)
    })?;
    // Require the projected row to be visible through this member's own read operations.
    let rows = records::read(&c, &w).await?;
    if !rows["rows"].as_array().is_some_and(|rows| {
        rows.iter().any(|r| {
            r["id"] == i.record_id
                && r["version"] == i.record_version
                && r["fields"][&i.grant.field] != i.value
        })
    }) {
        return Err(stale());
    }
    let input =
        json!({"id":i.record_id,"version":i.record_version,"fields":{(i.grant.field.clone()):i.value}});
    let caller = c.clone();
    let guarded = c.with_write_check(move |db| {
        let w = checked(&caller, db, &i)?;
        // Another row can push this one outside the sorted limit without changing its version.
        let (_, source) = records::source(&w)?;
        let q = serde_json::from_value(Value::Object(source.clone()))?;
        let result = query::run(db, caller.workspace()?, &q, caller.k.now())?;
        if !result
            .rows
            .is_some_and(|rows| rows.iter().any(|r| r.id == i.record_id && r.version == i.record_version))
        {
            return Err(stale());
        }
        Ok(())
    });
    Box::pin(guarded.call("objects.update", input)).await?;
    // Never return other fields, links, or lineage through the page.
    Ok(DONE)
}

pub(super) fn register(o: &mut Registry) {
    o.add(
        Op::write("dashboards.page_update_record", "Change a record on a shared page").ui_only().for_team(),
        update,
    );
}
