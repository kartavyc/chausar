//! Onboarding without a public address. The questions go in the onboarding message; the client
//! answers by email; an agent reads the answer into the form's fields (`answer` in a workflow's
//! agent step); `playbooks.form_check` validates them in code; the owner confirms; and
//! `playbooks.form_apply` stores them on the record, checked again.

use crate::live::{self, Which};
use crate::runtime;
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct FormInput {
    #[serde(flatten)]
    pub which: Which,
    /// The record the answers belong to.
    #[serde(default)]
    pub record: Option<String>,
    /// The answers by field, as read from the client's message.
    pub answers: Map<String, Value>,
}

/// Validate answers: required, each field's rule, and connections that exist. Returns the
/// accepted fields and, for the rest, what to say to the client.
async fn check(c: &Ctx, i: &FormInput) -> Result<Value> {
    let (pb, _) = live::open(c, &i.which).await?;
    let f = &pb.sales.onboarding;
    // Only the form's own fields are taken; anything else the reader returned is dropped.
    let answers: Map<String, Value> = i
        .answers
        .iter()
        .filter(|(k, v)| f.form.iter().any(|x| &x.field == *k) && !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut r = runtime::form(&pb, &answers);
    let ty = pb.objects.types.iter().find(|t| t.name == f.object_type);
    let have = if c.k.ops().get("connections.list").is_some() {
        let v = c.call("connections.list", json!({})).await.unwrap_or_default();
        v.get("connections").or(Some(&v)).and_then(Value::as_array).cloned().unwrap_or_default()
    } else {
        vec![]
    };
    for (k, v) in &answers {
        let kind = ty.and_then(|t| t.fields.iter().find(|x| &x.name == k)).map(|x| x.kind.as_str());
        if kind == Some("connection") && !have.iter().any(|h| h["id"] == *v) && !r.invalid.contains(k) {
            r.invalid.push(k.clone());
            r.replies
                .push(f.form.iter().find(|x| &x.field == k).map(|x| x.missing.clone()).unwrap_or_default());
        }
    }
    let accepted: Map<String, Value> = answers.into_iter().filter(|(k, _)| !r.invalid.contains(k)).collect();
    Ok(json!({
        "fields": accepted,
        "missing": r.missing,
        "invalid": r.invalid,
        "reply": r.replies,
        "complete": r.missing.is_empty() && r.invalid.is_empty(),
    }))
}

/// What a check of onboarding answers gives back.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, JsonSchema)]
pub struct FormChecked {
    /// The answers that passed, by field.
    pub fields: Map<String, Value>,
    pub missing: Vec<String>,
    pub invalid: Vec<String>,
    /// What to ask the client, one sentence for each answer missing or wrong.
    pub reply: Vec<String>,
    pub complete: bool,
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("playbooks.form_check", "Check onboarding answers")
            .describe("Validate onboarding answers read from a client's message against the playbook's form, in code: required answers, each field's rule, and connections that exist. Returns the fields accepted, what is missing or wrong, and what to ask the client.")
            ,
        |c: Ctx, i: FormInput| async move { Ok(serde_json::from_value::<FormChecked>(check(&c, &i).await?)?) },
    );
    s.ops.add(
        Op::write("playbooks.form_apply", "Store confirmed onboarding answers")
            .describe("After the owner has confirmed them: check the answers again and store the accepted ones on the record. Answers that fail are not stored and are listed.")
            ,
        |c: Ctx, i: FormInput| async move {
            // The answers came from someone else's email. Only the owner, or a workflow step
            // that the check proves comes after the owner's choice, may store them.
            if !matches!(c.actor, chausar_kernel::Actor::Owner | chausar_kernel::Actor::Person { .. } | chausar_kernel::Actor::Workflow { .. }) {
                return Err(Error::new(chausar_kernel::Code::Denied, "Onboarding answers are stored only after the owner has confirmed them.")
                    .recovery("Show the answers to the owner (a person's step in the workflow) and store them from there."));
            }
            let rec = i.record.clone().ok_or_else(|| Error::invalid("Say which record the answers belong to."))?;
            let v = check(&c, &i).await?;
            let fields = v["fields"].clone();
            if fields.as_object().is_some_and(|m| !m.is_empty()) {
                c.call("objects.update", json!({"id": rec, "fields": fields})).await?;
            }
            Ok(serde_json::from_value::<FormChecked>(v)?)
        },
    );
}
