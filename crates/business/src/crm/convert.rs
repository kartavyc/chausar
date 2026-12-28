//! A lead keeps its source and history. Only its contact details and notes go to the new customer.

use super::{EDIT, check_deny, check_version, create};
use crate::objects::{self, Fields, Managed, Object, Source};
use crate::types;
use chausar_kernel::op::parse;
use chausar_kernel::shown::Shown;
use chausar_kernel::{Actor, Code, Ctx, Error, Facts, Op, Result, Setup};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const CONVERT: &str = "objects.convert_lead";
const LINK: &str = "converted_to";

#[derive(Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct ConvertLead {
    id: String,
    /// The lead version returned by objects.get.
    version: u32,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write(CONVERT, "Convert a lead to a customer")
            .describe("Create an active customer from a qualified lead, link the two and mark the lead converted. The owner reviews the new customer and the change together.")
            .owners_yes("The owner reviews each change to a customer or lead.")
            .fixed_approval()
            .owner_only()
            .facts_in(|c, v| async move {
                let object_id = v["id"].as_str().map(str::to_owned);
                let content = object_id.as_deref().and_then(|id| {
                    c.read(|db| Ok(content(&objects::load_live(db, c.workspace()?, id)?))).ok()
                });
                Facts { object_id, content, ..Default::default() }
            })
            .shows_or(|c, v| async move {
                let i = parse(v)?;
                let (lead, customer) = c.read(|db| checked(&c, db, &i))?;
                let mut shown = vec![
                    Shown::new("Lead to link", lead.title),
                    Shown::change("Lead stage", "qualified", "converted"),
                ];
                shown.extend(customer.shown);
                Ok(shown)
            }),
        |c: Ctx, i: ConvertLead| async move {
            let ws = c.workspace()?;
            c.write_with_approval_result(CONVERT, |tx| {
                let approval = create::agreed(&c, tx, CONVERT, &i)?;
                if matches!(c.actor, Actor::Agent { .. } | Actor::Workflow { .. }) && approval.is_none() {
                    return Err(create::review_error());
                }
                let (lead, customer) = checked(&c, tx, &i)?;
                if let Some(a) = &approval && a.facts.content.as_ref() != Some(&content(&lead)) {
                    return Err(Error::conflict("The new record changed. Ask for approval again."));
                }
                let customer = customer.insert(&c, tx, approval.as_ref())?;
                objects::move_state(&c, tx, ws, &i.id, "convert", None, Some(i.version))?;
                objects::link(tx, ws, &i.id, LINK, &customer.id, &Source::default())?;
                Ok(customer)
            })
        },
    );
}

fn copied(lead: &Object) -> Fields {
    ["name", "email", "phone", "notes"]
        .into_iter()
        .filter_map(|key| Some((key.to_string(), lead.fields.get(key)?.clone())))
        .collect()
}

fn content(lead: &Object) -> String {
    let change = json!([lead.id, lead.state, "converted", LINK, "active", copied(lead)]);
    hex::encode(Sha256::digest(change.to_string().as_bytes()))
}

fn custom_schema() -> Error {
    Error::new(Code::NotAllowedNow, "These record settings do not support automatic conversion.")
        .recovery("Review the lead and customer fields and stages.")
}

fn checked(c: &Ctx, db: &Connection, i: &ConvertLead) -> Result<(Object, create::Proposal)> {
    let ws = c.workspace()?;
    check_deny(
        c,
        db,
        ws,
        &[CONVERT, EDIT, "objects.get", "objects.related", "objects.move", "objects.link"],
        Some(&i.id),
    )?;
    let lead = objects::load_live(db, ws, &i.id)?;
    if lead.type_ != "lead" || lead.archived {
        return Err(Error::not_found("record", &i.id));
    }
    check_version(&lead, i.version)?;
    let t = types::get(db, ws, "lead")?;
    objects::refuse_managed(&t, Managed::No)?;
    if lead.state.as_deref() != Some("qualified") {
        return Err(Error::new(Code::NotAllowedNow, "Only a qualified lead can become a customer."));
    }
    // A field with this name would turn the link into a patch, possibly replacing another relation.
    if t.field(LINK).is_some()
        || !t.states.as_ref().is_some_and(|machine| {
            machine.next("qualified", "convert") == Some("converted")
                && machine.states.iter().any(|state| state.name == "converted" && state.terminal)
        })
    {
        return Err(custom_schema());
    }
    // Free links do not increment the lead version. Check both directions under the writer too.
    if objects::related(db, ws, &i.id, None)?.iter().any(|l| l.type_ == "customer" || l.rel == LINK) {
        return Err(Error::conflict("This lead already has a customer link.")
            .recovery("Open the linked record to review it."));
    }
    let customer = create::from_lead(c, db, ws, copied(&lead))?.ok_or_else(custom_schema)?;
    Ok((lead, customer))
}
