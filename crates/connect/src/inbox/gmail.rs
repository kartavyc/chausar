//! Gmail's Sent label plus an exact Message-ID from metadata only.
use super::sent::{Target, changed, inconclusive};
use crate::{adapters::google::gmail_get, connector::Conn};
use chausar_kernel::{Code, Error, Result};
use serde_json::{Value, json};

fn provider_id(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        !s.is_empty()
            && s.len() <= 256
            && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    })
}
fn failure(e: Error) -> Error {
    match e.code {
        Code::AuthRequired => changed(),
        Code::NotFound => inconclusive(),
        Code::RateLimited => Error::new(Code::RateLimited, "Gmail needs a pause. Check Sent again later."),
        _ => Error::unavailable("Could not check Gmail. Nothing was resent."),
    }
}

pub(super) async fn evidence(c: &Conn, t: &Target, verify: impl Fn() -> Result<()>) -> Result<Value> {
    let profile = gmail_get(c, "profile", &[("fields", "emailAddress".into())]).await.map_err(failure)?;
    if !profile["emailAddress"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(&t.email)) {
        return Err(changed());
    }
    verify()?;
    let result = gmail_get(
        c,
        "messages",
        &[
            ("q", format!("in:sent rfc822msgid:{}", t.rfc.trim_matches(['<', '>']))),
            ("labelIds", "SENT".into()),
            ("maxResults", "2".into()),
            ("fields", "messages(id,threadId),nextPageToken".into()),
        ],
    )
    .await
    .map_err(failure)?;
    let [one] = result["messages"].as_array().map(Vec::as_slice).unwrap_or_default() else {
        return Err(inconclusive());
    };
    if !result["nextPageToken"].is_null() {
        return Err(inconclusive());
    }
    let id = provider_id(&one["id"]).ok_or_else(inconclusive)?;
    let th = provider_id(&one["threadId"]).ok_or_else(inconclusive)?;
    verify()?;
    // No recipient, subject, content or attachment is requested or inspected.
    let item = gmail_get(
        c,
        &format!("messages/{id}"),
        &[
            ("format", "metadata".into()),
            ("metadataHeaders", "Message-ID".into()),
            ("fields", "id,threadId,labelIds,payload(headers)".into()),
        ],
    )
    .await
    .map_err(failure)?;
    let labels = item["labelIds"].as_array().ok_or_else(inconclusive)?;
    if item["id"] != id
        || item["threadId"] != th
        || !labels.iter().any(|l| l == "SENT")
        || labels.iter().any(|l| l == "DRAFT")
        || !crate::adapters::email::one_header(&item["payload"]["headers"], &t.rfc)
    {
        return Err(inconclusive());
    }
    Ok(json!({"id":id,"thread":th}))
}
