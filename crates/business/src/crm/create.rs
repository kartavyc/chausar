//! One owner approval for the exact customer or lead to be created.

use super::{agent_work, check_deny, is_customer};
use crate::objects::{self, Fields, Managed, NewObject, Object, Source};
use crate::ops_objects::crm_guard::ids;
use crate::types::{self, FieldKind};
use crate::writers;
use chausar_kernel::approval::{self, Approval, ApprovalState};
use chausar_kernel::op::parse;
use chausar_kernel::shown::{Shown, input_in_words};
use chausar_kernel::{Code, Ctx, Error, Op, RecordStage, Result, Setup, Tx};
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const CREATE: &str = "objects.customer_create";
const KIND: &str = "Record type";

pub(super) fn review_error() -> Error {
    Error::new(Code::Denied, "The owner reviews each new customer or lead.")
}

#[derive(Deserialize, Serialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct CustomerCreate {
    #[serde(rename = "type")]
    type_: String,
    fields: Fields,
    /// Start in this stage of the record's lifecycle. Otherwise use its first stage.
    #[serde(default)]
    state: Option<String>,
}

pub(super) struct Proposal {
    type_: String,
    fields: Fields,
    state: Option<String>,
    pub(super) shown: Vec<Shown>,
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::write(CREATE, "Create a customer or lead")
            .describe("Propose one known customer or lead with supported fields and starting stage. Leave unknown terms out. A job listing alone does not establish a customer or permission to contact them. The owner reviews the record before it is saved.")
            .owners_yes("The owner reviews each new customer or lead.")
            .fixed_approval()
            .owner_only()
            .shows_or(|c, v| async move {
                let i = parse(v)?;
                Ok(c.read(|db| checked(&c, db, c.workspace()?, &i))?.shown)
            }),
        |c: Ctx, i: CustomerCreate| async move {
            let ws = c.workspace()?;
            if agent_work(&c) && c.approval().is_none() {
                return Err(review_error());
            }
            c.write_with_approval_result(CREATE, |tx| {
                let approval = agreed(&c, tx, CREATE, &i)?;
                checked(&c, tx, ws, &i)?.insert(&c, tx, approval.as_ref())
            })
        },
    );
}

fn checked(c: &Ctx, db: &Connection, ws: &str, i: &CustomerCreate) -> Result<Proposal> {
    if !is_customer(&i.type_) {
        return Err(Error::invalid("Choose customer or lead as the record type."));
    }
    check_deny(c, db, ws, &[CREATE, "objects.create"], None)?;
    let t = types::get(db, ws, &i.type_)?;
    let (fields, state) =
        objects::checked_create(db, ws, &t, i.fields.clone(), i.state.clone(), Managed::No)?;
    writers::check(&c.actor, &t, &fields, true)?;

    let mut links = Vec::new();
    let mut targets = Vec::new();
    for f in t.live_fields().filter(|f| f.kind == FieldKind::Relation) {
        for id in fields.get(&f.key).into_iter().flat_map(ids) {
            check_deny(c, db, ws, &["objects.get", "objects.link"], Some(id))?;
            let target = objects::load_live(db, ws, id)?;
            if target.archived {
                return Err(Error::not_found("record", id));
            }
            links.push(Shown::new(&f.title, &target.title));
            targets.push((target.id, target.version));
        }
    }
    // Require a fresh review for requests from before the insert and its result committed together.
    // A record inserted by an older interrupted job cannot reliably be tied back to its approval.
    let digest =
        Sha256::digest(json!([CREATE, t.name, t.version, fields, state, targets]).to_string().as_bytes());
    let mut shown = vec![Shown { digest: Some(hex::encode(digest)), ..Shown::new(KIND, &t.title) }];
    shown.extend(input_in_words(&json!(fields)));
    shown.extend(links);
    shown.extend(state.as_ref().map(|stage| Shown::new("Stage", stage)));
    Ok(Proposal { type_: i.type_.clone(), fields, state, shown })
}

// Two executions may both have read the approval before either took the writer.
pub(super) fn agreed<T: serde::de::DeserializeOwned + PartialEq>(
    c: &Ctx,
    tx: &Tx,
    tool: &str,
    input: &T,
) -> Result<Option<Approval>> {
    let Some(id) = c.approval() else { return Ok(None) };
    let a = approval::get(tx, id)?;
    if a.state != ApprovalState::Approved
        || a.tool != tool
        || a.workspace_id != c.workspace()?
        || a.actor != c.actor
        || !parse::<T>(a.input.clone()).is_ok_and(|saved| &saved == input)
    {
        return Err(review_error());
    }
    Ok(Some(a))
}

pub(super) fn from_lead(c: &Ctx, db: &Connection, ws: &str, fields: Fields) -> Result<Option<Proposal>> {
    let input = CustomerCreate { type_: "customer".into(), fields, state: None };
    let proposal = checked(c, db, ws, &input)?;
    // The conversion button promises only the lead's details, never extra links from defaults.
    if proposal.state.as_deref() != Some("active") || proposal.fields != input.fields {
        return Ok(None);
    }
    Ok(Some(proposal))
}

impl Proposal {
    pub(super) fn insert(self, c: &Ctx, tx: &Tx, agreed: Option<&Approval>) -> Result<Object> {
        let ws = c.workspace()?;
        if let Some(approval) = agreed
            && !approval
                .facts
                .shown
                .iter()
                .any(|line| line.label == KIND && line.digest == self.shown[0].digest)
        {
            return Err(Error::conflict("The new record changed. Ask for approval again."));
        }
        let record = objects::create(
            tx,
            ws,
            NewObject {
                type_: self.type_,
                fields: self.fields,
                links: vec![],
                origin: Some(c.actor.to_string()),
                state: self.state,
            },
            &Source::default(),
            Managed::No,
        )?;
        if let Some(to) = &record.state
            && !c
                .k
                .check_record_stage(
                    tx,
                    ws,
                    &RecordStage {
                        actor: &c.actor,
                        type_: &record.type_,
                        fields: &record.fields,
                        event: None,
                        reason: None,
                        to,
                    },
                )?
                .is_empty()
        {
            return Err(Error::conflict("The new record changed. Ask for approval again."));
        }
        Ok(record)
    }
}
