//! Proof that the job search desk's final notice went to the departing client.

use crate::{format::Playbook, runtime};
use chausar_kernel::{Ctx, address::Address};
use serde_json::{Value, json};

pub(super) fn required(pb: &Playbook, check: &str) -> bool {
    pb.manifest.id == "job-search-service" && check == "was_told"
}

fn email(value: &Value) -> Option<Address> {
    Address::parse(value.as_str()?, Some("email")).ok()
}

pub(super) async fn confirmed(c: &Ctx, pb: &Playbook, ctx: &Value) -> bool {
    let record = &ctx["record"];
    if record["type"] != "js_client" || record["state"] != "leaving" {
        return false;
    }
    let fields = &record["fields"];
    let (Some(sequence_id), Some(step_id), Some(recipient)) = (
        fields["final_notice_sequence"].as_str(),
        fields["final_notice_step"].as_str(),
        email(&fields["email"]),
    ) else {
        return false;
    };
    let Ok(sequence) = c.call("outreach.get", json!({"id": sequence_id})).await else {
        return false;
    };
    if sequence["about"]["id"] != record["id"]
        || sequence["about"]["type"] != "js_client"
        || sequence["purpose"] != "reply"
        || email(&sequence["recipient"]["address"]).as_ref() != Some(&recipient)
    {
        return false;
    }
    let Some(step) = sequence["steps"].as_array().into_iter().flatten().find(|s| s["id"] == step_id) else {
        return false;
    };
    if step["state"] != "sent" || !step["sent_at"].is_i64() {
        return false;
    }
    // The record's pointers can be edited, and Outreach can revise a draft before it goes.
    // Require the final letter itself, even if some other reply to this person was confirmed.
    if !step["text"].as_str().is_some_and(|text| matches_letter(pb, ctx, step["subject"].as_str(), text)) {
        return false;
    }
    let Some(receipt_id) = step["receipt_id"].as_str() else {
        return false;
    };
    c.call("receipts.get", json!({"id": receipt_id})).await.is_ok_and(|r| r["state"] == "confirmed")
}

pub(super) fn matches_letter(pb: &Playbook, ctx: &Value, subject: Option<&str>, text: &str) -> bool {
    runtime::render(pb, "last-letter", ctx)
        .is_ok_and(|letter| subject == letter.subject.as_deref().map(str::trim) && text == letter.body)
}
