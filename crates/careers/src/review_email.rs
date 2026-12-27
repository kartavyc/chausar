//! Prepare the draft first and publish its reply binding in one change to the service record.
//! Outreach still owns the draft, owner approval and delivery.

use crate::db::{need, opt};
use crate::{access, applications, evidence};
use chausar_kernel::address::Address;
use chausar_kernel::rusqlite::Connection;
use chausar_kernel::{Code, Ctx, Error, Op, Releasing, Result, Setup, Withheld};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

const STALE: &str = "This review email is out of date. Prepare it again.";
const UNBOUND: &str = "The review email is still being prepared.";
const DIFFERENT: &str = "A different email is already open for this review.";

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Profile,
    Papers,
}

impl Kind {
    fn name(&self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Papers => "papers",
        }
    }

    fn purpose(&self) -> &'static str {
        match self {
            Self::Profile => "reply",
            Self::Papers => "service",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Review {
    kind: Kind,
    id: String,
    version: String,
}

impl Review {
    fn conditions(&self, client: &str) -> Value {
        json!([
            {"id": client, "field": "asked", "is": self.kind.name(), "after_draft": true},
            {"id": client, "field": "asked_about", "is": self.id, "after_draft": true},
            {"id": client, "field": "asked_version", "is": self.version, "after_draft": true},
        ])
    }

    fn from_fields(fields: &Value) -> Option<Self> {
        Some(Self {
            kind: serde_json::from_value(fields["asked"].clone()).ok()?,
            id: fields["asked_about"].as_str()?.to_owned(),
            version: fields["asked_version"].as_str()?.to_owned(),
        })
    }

    fn from_conditions(conditions: &Value, client: &str) -> Option<Self> {
        let conditions = conditions.as_array()?;
        let mut fields = serde_json::Map::new();
        for item in conditions {
            if item["id"] == client
                && let Some(field @ ("asked" | "asked_about" | "asked_version")) = item["field"].as_str()
                && fields.insert(field.into(), item["is"].clone()).is_some()
            {
                return None;
            }
        }
        Self::from_fields(&Value::Object(fields))
    }

    fn files(&self, db: &Connection, ws: &str, candidate: &str) -> Result<Option<Vec<(String, String)>>> {
        match self.kind {
            Kind::Profile => Ok((self.version == self.id
                && evidence::card_for_review(db, ws, candidate, &self.id)?)
            .then(Vec::new)),
            Kind::Papers => applications::pack_for_review(db, ws, candidate, &self.id, &self.version),
        }
    }
}

pub(crate) fn matches_files(files: &Value, expected: &[(String, String)]) -> bool {
    files.as_array().is_some_and(|files| {
        files
            .iter()
            .map(|f| (f["id"].as_str(), f["sha256"].as_str()))
            .eq(expected.iter().map(|(id, sha)| (Some(id.as_str()), Some(sha.as_str()))))
    })
}

pub(crate) fn withheld(db: &Connection, ws: &str, m: &Releasing<'_>) -> Result<Option<Withheld>> {
    let (Some(("js_client", client)), Some(draft)) = (m.about, &m.prepared) else { return Ok(None) };
    let Some((conditions, files)) = opt(
        db,
        "SELECT only_while, files FROM outreach_steps WHERE workspace_id=? AND sequence_id=? AND id=?",
        [ws, draft.sequence, draft.step],
        |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
    )?
    else {
        return Ok(Some(Withheld::Never(STALE.into())));
    };
    let conditions: Value = serde_json::from_str(conditions.as_deref().unwrap_or("[]"))?;
    let looks_like_review = conditions.as_array().into_iter().flatten().any(|condition| {
        condition["field"] == "asked" && matches!(condition["is"].as_str(), Some("profile" | "papers"))
    });
    let fields: Option<String> = opt(
        db,
        "SELECT fields FROM objects WHERE workspace_id=? AND id=? AND type='js_client'
         AND archived_at IS NULL AND merged_into IS NULL",
        [ws, client],
        |r| r.get(0),
    )?;
    let fields: Value = serde_json::from_str(fields.as_deref().unwrap_or("{}"))?;
    let bound = fields["asked_sequence"] == draft.sequence;
    if !(looks_like_review || bound && Review::from_fields(&fields).is_some()) {
        return Ok(None);
    }

    let stale = || Ok(Some(Withheld::Never(STALE.into())));
    let (Some(review), Some(candidate), Some(email)) = (
        Review::from_conditions(&conditions, client),
        fields["candidate"].as_str(),
        fields["email"].as_str(),
    ) else {
        return stale();
    };
    if review.kind.purpose() != m.purpose || !Address::parse(email, Some("email")).is_ok_and(|a| &a == m.to) {
        return stale();
    }
    let Some(expected) = review.files(db, ws, candidate)? else { return stale() };
    let files: Value = serde_json::from_str(files.as_deref().unwrap_or("[]"))?;
    if !matches_files(&files, &expected) {
        return stale();
    }
    if !bound
        || fields["asked_message_version"] != draft.version
        || Review::from_fields(&fields).as_ref() != Some(&review)
    {
        return Ok(Some(Withheld::NotYet(UNBOUND.into())));
    }
    Ok(None)
}

#[derive(Debug, Deserialize, JsonSchema)]
struct Prepare {
    client_id: String,
    /// The client record version used to render this email.
    client_version: u32,
    kind: Kind,
    review_id: String,
    review_version: String,
    connection_id: String,
    /// For a profile, the message to which the email replies.
    message_id: Option<String>,
    subject: String,
    text: String,
    asked_on: String,
}

// Outreach can offer the open sequence for this person and purpose. Before reusing it, check
// the mailbox and the whole single step, including its version and attachment hashes.
fn question_step<'a>(sequence: &'a Value, i: &Prepare, email: &str) -> Option<&'a Value> {
    let [step] = sequence["steps"].as_array()?.as_slice() else { return None };
    (sequence["about"]["type"] == "js_client"
        && sequence["about"]["id"] == i.client_id
        && sequence["from"]["connection_id"] == i.connection_id
        && sequence["purpose"] == i.kind.purpose()
        && sequence["approval"] == "each"
        && Address::parse(email, Some("email")).ok()?
            == Address::parse(sequence["recipient"]["address"].as_str()?, Some("email")).ok()?
        && step["template"].is_null()
        && ["at", "after_hours", "after_days", "working_days"].iter().all(|field| step[*field].is_null()))
    .then_some(step)
}

fn same_draft(
    sequence: &Value,
    i: &Prepare,
    email: &str,
    review: &Review,
    files: &[(String, String)],
) -> bool {
    question_step(sequence, i, email).is_some_and(|step| {
        matches!(step["state"].as_str(), Some("draft" | "approved" | "sending" | "sent"))
            && step["subject"] == i.subject.trim()
            && step["text"] == i.text
            && step["only_while"].as_array().is_some_and(|conditions| conditions.len() == 3)
            && Review::from_conditions(&step["only_while"], &i.client_id).as_ref() == Some(review)
            && matches_files(&step["files"], files)
    })
}

async fn prepare(c: &Ctx, i: Prepare) -> Result<Value> {
    let ws = c.workspace()?;
    let client = need(c, "objects.get", "Business", json!({"id": i.client_id})).await?;
    if client["type"] != "js_client" || client["archived"] == true || !client["merged_into"].is_null() {
        return Err(Error::not_found("client", &i.client_id));
    }
    let fields = &client["fields"];
    let candidate = fields["candidate"].as_str().ok_or_else(|| Error::conflict(STALE))?;
    let email = fields["email"].as_str().ok_or_else(|| Error::conflict(STALE))?;
    access::check(c, candidate, "careers.review_email_prepare")?;
    let review = Review { kind: i.kind, id: i.review_id.clone(), version: i.review_version.clone() };
    let files = c.read(|db| review.files(db, ws, candidate))?.ok_or_else(|| Error::conflict(STALE))?;
    if Review::from_fields(fields).as_ref() == Some(&review)
        && let Some(id) = fields["asked_sequence"].as_str().filter(|id| !id.is_empty())
    {
        let saved = match need(c, "outreach.get", "Outreach", json!({"id": id})).await {
            Ok(saved) => saved,
            Err(e) if e.code == Code::NotFound => Value::Null,
            Err(e) => return Err(e),
        };
        if same_draft(&saved, &i, email, &review, &files)
            && saved["steps"][0]["fingerprint"] == fields["asked_message_version"]
        {
            return Ok(saved);
        }
    }
    if client["version"] != i.client_version {
        return Err(Error::conflict(STALE));
    }
    let about = json!({"type": "js_client", "id": i.client_id});
    let basis = match i.kind {
        Kind::Profile => json!({"type": "message", "id": i.message_id}),
        Kind::Papers => about.clone(),
    };
    let step = json!({
        "subject": i.subject, "text": i.text, "only_while": review.conditions(&i.client_id),
        "files": files.iter().map(|(id, _)| id).collect::<Vec<_>>(),
    });
    // These writes are separate. If the page records the answer in between, the saved
    // draft is retired by the approval event and a later write cannot recreate or bind it.
    let ready = {
        let (ws, candidate, review, files) =
            (ws.to_owned(), candidate.to_owned(), review.clone(), files.clone());
        c.clone().with_write_check(move |db| {
            if review.files(db, &ws, &candidate)?.as_ref() != Some(&files) {
                return Err(Error::conflict(STALE));
            }
            Ok(())
        })
    };
    let mut draft = need(
        &ready,
        "outreach.start",
        "Outreach",
        json!({
            "recipient": {"address": email, "name": fields["name"], "channel": "email"},
            "from": {"connection_id": i.connection_id}, "about": about,
            "purpose": i.kind.purpose(), "basis": basis, "approval": "each",
            "if_open": "give_back", "steps": [&step],
        }),
    )
    .await?;
    if !same_draft(&draft, &i, email, &review, &files) {
        // Replace the earlier review in place. Revising takes back the prior approval.
        let old = question_step(&draft, &i, email)
            .filter(|old| {
                matches!(old["state"].as_str(), Some("draft" | "approved"))
                    && Review::from_conditions(&old["only_while"], &i.client_id).is_some_and(|previous| {
                        previous.kind == review.kind
                            && (review.kind == Kind::Profile
                                || previous.id == review.id
                                    && old["only_while"] == previous.conditions(&i.client_id))
                            && previous != review
                    })
            })
            .ok_or_else(|| Error::conflict(DIFFERENT))?;
        let mut revise = step;
        revise["id"] = draft["id"].clone();
        revise["step"] = old["id"].clone();
        draft = need(&ready, "outreach.revise", "Outreach", revise).await?;
        if !same_draft(&draft, &i, email, &review, &files) {
            return Err(Error::conflict(DIFFERENT));
        }
    }
    need(
        &ready,
        "objects.update",
        "Business",
        json!({
            "id": i.client_id, "version": i.client_version,
            "fields": {
                "asked": review.kind.name(), "asked_on": i.asked_on,
                "asked_about": review.id, "asked_version": review.version,
                "asked_sequence": draft["id"], "asked_message_version": draft["steps"][0]["fingerprint"],
            }
        }),
    )
    .await?;
    Ok(draft)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.review_email_prepare", "Prepare a candidate's review email"),
        |c: Ctx, i: Prepare| async move { prepare(&c, i).await },
    );
}
