//! Review customer and lead edits through the ordinary approval queue.

mod convert;
mod create;

use crate::objects::{self, Fields, Managed, Object, Source};
use crate::{types, writers};
use chausar_kernel::op::parse;
use chausar_kernel::policy::{self, Question, Rule};
use chausar_kernel::shown::{Shown, compared, input_in_words};
use chausar_kernel::{Actor, Autonomy, Code, Ctx, Effect, Error, Facts, Op, Result, Setup};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const EDIT: &str = "objects.customer_edit";

#[derive(Deserialize, Serialize, JsonSchema)]
struct CustomerEdit {
    id: String,
    /// The version returned by objects.get or objects.query.
    version: u32,
    /// Fields to change. For a lead, set source to a choice from objects.type_get or null to clear it.
    /// For a customer, tags replace the previous list; [] clears it.
    #[serde(default)]
    fields: Fields,
    /// A lifecycle event listed by objects.type_get.
    #[serde(default)]
    event: Option<String>,
    #[serde(default)]
    reason: Option<String>,
}

pub fn register(s: &mut Setup) {
    create::register(s);
    convert::register(s);
    s.ops.add(
        Op::write(EDIT, "Edit a customer or lead")
            .describe("Propose changes to a lead's source, a customer's tags, other fields or lifecycle. Read the record and its version with objects.get, and choices and events with objects.type_get. Built-in customers use churn to become former customers and win_back to become active again.")
            .owners_yes("The owner reviews each change to a customer or lead.")
            .fixed_approval()
            .owner_only()
            .facts(|v| Facts {
                object_id: v["id"].as_str().map(str::to_owned),
                ..Default::default()
            })
            .shows_or(shown),
        |c: Ctx, i: CustomerEdit| async move {
            let ws = c.workspace()?;
            c.write(|tx| {
                let (o, _, fields) = checked(&c, tx, ws, &i)?;
                if !fields.is_empty() {
                    objects::patch(
                        tx, ws, &i.id, fields, Some(o.version), &Source::default(), Managed::No,
                    )?;
                }
                if let Some(event) = i.event {
                    objects::move_state(&c, tx, ws, &i.id, &event, i.reason.as_deref(), None)?;
                }
                Ok(chausar_kernel::DONE)
            })
        },
    );
}

fn is_customer(type_: &str) -> bool {
    matches!(type_, "customer" | "lead")
}

pub fn agent_work(c: &Ctx) -> bool {
    // The runtime adds a reach when an agent shaped or started the workflow.
    matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { reach: Some(_), .. })
}

pub(crate) fn check_create(c: &Ctx, type_: &str) -> Result<()> {
    if is_customer(type_) && agent_work(c) {
        return Err(create::review_error()
            .recovery("Use objects.customer_create to ask the owner to review the new record."));
    }
    Ok(())
}

/// Existing callers still use the general record operations. Agent-authored CRM edits use the
/// review operation, including when a record action or workflow calls the general one by name.
pub fn check_general(c: &Ctx, db: &Connection, ws: &str, o: &Object) -> Result<()> {
    objects::check_not_forgotten(db, ws, &o.id)?;
    check_general_kind(c, &o.type_)
}

pub fn check_general_kind(c: &Ctx, type_: &str) -> Result<()> {
    if is_customer(type_) && agent_work(c) {
        return Err(Error::new(Code::Denied, "The owner reviews each change to a customer or lead.")
            .recovery("Read the record and use objects.customer_edit."));
    }
    Ok(())
}

/// Keep denials on the general operations in force for the same work through the CRM. At commit,
/// also catch a denial added while a request was open. A one-time approval answers any Ask.
pub fn check_deny(c: &Ctx, db: &Connection, ws: &str, tools: &[&str], id: Option<&str>) -> Result<()> {
    if !matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) {
        return Ok(());
    }
    let facts = Facts { object_id: id.map(str::to_owned), ..Default::default() };
    let authors = c.hands(db)?;
    for tool in tools {
        let effect = c.k.ops().get(tool).map_or(Effect::Write, |op| op.spec.effect);
        let decision = policy::recheck(
            db,
            c.k.now(),
            &Question {
                workspace_id: ws,
                agent_id: c.actor.agent_id(),
                workflow_id: c.actor.workflow_id(),
                authors: &authors,
                tool,
                usual: effect,
                effect,
                facts: &facts,
                autonomy: Autonomy::Suggest,
                timezone: "UTC",
            },
        )?;
        if decision.rule == Rule::Deny {
            return Err(Error::new(Code::Denied, decision.because));
        }
    }
    Ok(())
}

pub fn check_version(o: &Object, version: u32) -> Result<()> {
    if o.version == version {
        return Ok(());
    }
    Err(Error::conflict("This record changed since you opened it.")
        .recovery("Open it again to see the latest values, then make your change.")
        .data(json!({"version": o.version})))
}

fn checked(c: &Ctx, db: &Connection, ws: &str, i: &CustomerEdit) -> Result<(Object, Option<String>, Fields)> {
    let o = objects::load_visible(db, ws, &i.id)?;
    if !is_customer(&o.type_) || o.archived || o.merged_into.is_some() {
        return Err(Error::not_found("record", &i.id));
    }
    let mut tools = vec![EDIT];
    if !i.fields.is_empty() {
        tools.push("objects.update");
    }
    if i.event.is_some() {
        tools.push("objects.move");
    }
    check_deny(c, db, ws, &tools, Some(&i.id))?;
    check_version(&o, i.version)?;
    if i.fields.is_empty() && i.event.is_none() {
        return Err(Error::invalid("Choose fields or a lifecycle step to change."));
    }
    if i.event.is_none() && i.reason.is_some() {
        return Err(Error::invalid("A reason belongs to a lifecycle step."));
    }
    let t = types::get(db, ws, &o.type_)?;
    objects::refuse_managed(&t, Managed::No)?;
    writers::check(&c.actor, &t, &i.fields, false)?;
    let fields = objects::checked_patch(db, ws, &t, &i.fields, Managed::No)?;
    let stage = i
        .event
        .as_ref()
        .map(|event| {
            let from = o.state.as_deref().unwrap_or_default();
            t.states.as_ref().and_then(|m| m.next(from, event)).map(str::to_owned).ok_or_else(|| {
                Error::new(Code::NotAllowedNow, format!("That is not possible while it is {from}."))
            })
        })
        .transpose()?;
    Ok((o, stage, fields))
}

async fn shown(c: Ctx, v: Value) -> Result<Vec<Shown>> {
    let i: CustomerEdit = parse(v)?;
    let ws = c.workspace()?;
    c.read(|db| {
        let (o, stage, fields) = checked(&c, db, ws, &i)?;
        let mut shown = vec![Shown::new("Record", &o.title)];
        let before: Fields =
            fields.keys().filter_map(|k| Some((k.clone(), o.fields.get(k)?.clone()))).collect();
        shown.extend(compared(&input_in_words(&json!(before)), input_in_words(&json!(fields))));
        if let Some(to) = stage {
            shown.push(Shown::change("Stage", o.state.unwrap_or_default(), to));
            shown.extend(i.reason.map(|r| Shown::new("Reason", r)));
        }
        Ok(shown)
    })
}
