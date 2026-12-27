use super::{
    ManagedPick, ManagedReceipt, ManagedRequest, ManagedReview, Pending, changed, check, current, direct,
    prefix,
};
use crate::{provider, token_name, valid_token};
use chausar_kernel::{Ctx, Dispatch, Error, Facts, Result, Secret};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ManagedSubmit {
    review: ManagedReview,
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Accepted {
    request: ManagedRequest,
    reference: String,
}

pub(super) fn facts(v: &Value) -> Facts {
    let request = &v["review"]["request"];
    Facts {
        account: request["account"].as_str().map(str::to_owned),
        object_id: request["server"].as_str().map(str::to_owned),
        content: Some(format!("{:x}", Sha256::digest(request.to_string()))),
        amount: serde_json::from_value(request["offer"]["due_now"].clone()).ok(),
        ..Facts::default()
    }
}

// Last local checks inside the receipt boundary. The provider must also atomically
// compare the revision, generation, expiry and entire offer when accepting the POST.
fn ready(c: &Ctx, review: &ManagedReview, key: &str, scope: &str, token: &Secret) -> Result<Secret> {
    c.read(|db| {
        let latest = current(c, db, &review.connection)?;
        if latest.revision != review.request.revision || c.k.now() >= review.request.expires_at {
            return Err(changed());
        }
        let outstanding: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id IS NULL
             AND tool='billing.server_order' AND key GLOB ? AND key<>? AND state IN ('sending','uncertain'))",
            [format!("{scope}*"), key.to_owned()],
            |r| r.get(0),
        )?;
        if outstanding {
            return Err(changed());
        }
        let (read, _) = c.k.vault().versioned_in(db, &token_name(&review.connection))?.ok_or_else(changed)?;
        if read.expose() == token.expose() {
            return Err(bad_token());
        }
        Ok(read)
    })
}

fn bad_token() -> Error {
    Error::invalid("Use a separate order token from the provider.")
}

async fn accepted(
    post: reqwest::RequestBuilder,
    request: &ManagedRequest,
    read: &Secret,
    token: &Secret,
) -> Option<String> {
    let response = post.send().await.ok()?;
    if response.status() != reqwest::StatusCode::ACCEPTED {
        return None;
    }
    let reply: Accepted = serde_json::from_slice(&provider::body(response).await.ok()?).ok()?;
    (reply.request == *request
        && provider::identifier(&reply.reference)
        && !reply.reference.contains(token.expose())
        && !reply.reference.contains(read.expose()))
    .then_some(reply.reference)
}

pub(super) async fn submit(c: Ctx, i: ManagedSubmit, pending: Pending) -> Result<ManagedReceipt> {
    direct(&c)?;
    let review = i.review;
    let request = &review.request;
    let token = Secret::new(i.token);
    {
        let mut latest = pending.lock().unwrap_or_else(|e| e.into_inner());
        if latest.as_ref() != Some(&review) || c.k.now() >= request.expires_at {
            return Err(changed());
        }
        *latest = None;
    }
    if !valid_token(token.expose()) || serde_json::to_string(&review)?.contains(token.expose()) {
        return Err(bad_token());
    }
    let pick = ManagedPick {
        connection: review.connection.clone(),
        revision: request.revision,
        offer: request.offer.id.clone(),
    };
    let (b, mut checked) = check(&c, &pick).await?;
    if checked.expires_at < request.expires_at || b.origin.contains(token.expose()) {
        return Err(changed());
    }
    checked.expires_at = request.expires_at;
    if &checked != request {
        return Err(changed());
    }
    let mut url = provider::origin(&b.origin)?;
    url.set_path("/v1/billing/server-orders");
    let client = provider::client(&url, Duration::from_secs(15)).await?;
    let scope = prefix(&b);
    let key = format!("{scope}{}", request.generation);
    let post = client
        .post(url)
        .bearer_auth(token.expose())
        .header("Idempotency-Key", key.as_str())
        .header("Cache-Control", "no-store")
        .json(request);
    // The connection belongs to this engine. Keep its receipt outside any single
    // workspace, including when the screen was opened inside one.
    let engine = c.k.ctx(c.actor.clone(), None);
    let data = serde_json::to_value(request)?;
    let receipt = engine
        .external("billing.server_order", &key, "Managed server order", data.clone(), || async {
            let read = match ready(&c, &review, &key, &scope, &token) {
                Ok(read) => read,
                Err(e) => return Dispatch::Rejected(e),
            };
            match accepted(post, request, &read, &token).await {
                Some(reference) => Dispatch::Confirmed(Value::String(reference)),
                None => Dispatch::Unknown("The provider did not confirm the server order.".into()),
            }
        })
        .await?;
    if receipt.request != data {
        return Err(changed());
    }
    Ok(ManagedReceipt {
        id: receipt.id,
        state: receipt.state,
        generation: request.generation.clone(),
        offer: request.offer.clone(),
        reference: receipt.response.and_then(|r| r.as_str().map(str::to_owned)),
    })
}
