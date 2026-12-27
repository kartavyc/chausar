//! Optional managed-server extension to a billing snapshot. Each offer is one exact
//! configuration. A client cannot assemble an unpriced combination of options.
use super::{
    BillingConnection, changed, current, owner,
    provider::{count, identifier, invalid, valid_money},
    snapshot,
};
use chausar_kernel::{
    Code, Ctx, Effect, Error, Money, Op, Result, Setup,
    external::ReceiptState,
    new_id,
    rusqlite::{Connection, OptionalExtension},
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

mod order;

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ManagedServer {
    generation: String,
    state: ManagedState,
    current: Option<ManagedSpec>,
    used_bytes: Option<i64>,
    offers: Vec<ManagedOffer>,
    // Only the engine supplies this, after checking the provider fingerprint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) local: Option<ManagedStatus>,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ManagedState {
    Vacant,
    Provisioning,
    Running,
    Sleeping,
    Waking,
    Suspending,
    Updating,
    Failed,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct ManagedSpec {
    plan: String,
    location: String,
    vcpus: u32,
    memory_mib: u32,
    storage_gib: u32,
    /// Zero keeps the server awake.
    idle_minutes: u32,
    wake_on_use: bool,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct ManagedOffer {
    id: String,
    kind: ManagedChange,
    target: ManagedSpec,
    due_now: Money,
    /// Full monthly amount after the change, including tax.
    monthly: Money,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum ManagedChange {
    Provision,
    Storage,
    Policy,
    Sleep,
    Wake,
}

impl ManagedSpec {
    fn valid(&self) -> bool {
        identifier(&self.plan)
            && identifier(&self.location)
            && self.vcpus > 0
            && self.memory_mib > 0
            && self.storage_gib > 0
            && self.idle_minutes <= 10080
    }
}

impl ManagedServer {
    pub(super) fn verify(&mut self) -> Result<()> {
        self.local = None;
        let mut ids = HashSet::new();
        if !identifier(&self.generation)
            || !self.used_bytes.is_none_or(count)
            || self.current.as_ref().is_some_and(|s| !s.valid())
            || (self.state == ManagedState::Vacant && (self.current.is_some() || self.used_bytes.is_some()))
            || (matches!(self.state, ManagedState::Running | ManagedState::Sleeping)
                && self.current.is_none())
            || self.offers.len() > 256
            || !self.offers.iter().all(|o| {
                identifier(&o.id)
                    && ids.insert(&o.id)
                    && o.target.valid()
                    && valid_money(&o.due_now)
                    && valid_money(&o.monthly)
                    && o.due_now.currency == o.monthly.currency
                    && o.due_now.minor >= 0
                    && o.monthly.minor >= 0
                    && self.allows(o)
            })
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn allows(&self, offer: &ManagedOffer) -> bool {
        let Some(current) = &self.current else {
            return self.state == ManagedState::Vacant && offer.kind == ManagedChange::Provision;
        };
        if !matches!(self.state, ManagedState::Running | ManagedState::Sleeping) {
            return false;
        }
        let target = &offer.target;
        let mut expected = current.clone();
        match offer.kind {
            ManagedChange::Provision => return false,
            ManagedChange::Storage if target.storage_gib <= current.storage_gib => return false,
            ManagedChange::Storage => expected.storage_gib = target.storage_gib,
            ManagedChange::Policy if current == target => return false,
            ManagedChange::Policy => {
                expected.idle_minutes = target.idle_minutes;
                expected.wake_on_use = target.wake_on_use;
            }
            ManagedChange::Sleep if self.state != ManagedState::Running => return false,
            ManagedChange::Wake if self.state != ManagedState::Sleeping => return false,
            ManagedChange::Sleep | ManagedChange::Wake => (),
        }
        &expected == target
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct ManagedStatus {
    host_owner: bool,
    receipt: Option<ManagedReceipt>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct ManagedReceipt {
    id: String,
    state: ReceiptState,
    generation: String,
    offer: ManagedOffer,
    reference: Option<String>,
}

// One engine-wide receipt namespace, unchanged by reconnecting or switching workspaces.
fn prefix(b: &BillingConnection) -> String {
    let scope = format!("{}:{}:{}", b.origin, b.account, b.server);
    format!("managed:{:x}:", Sha256::digest(scope))
}

pub(super) fn status(c: &Ctx, db: &Connection, b: &BillingConnection) -> Result<ManagedStatus> {
    let receipt = db
        .query_row(
            "SELECT id,state,request,response FROM receipts
         WHERE workspace_id IS NULL AND tool='billing.server_order' AND key GLOB ?
         ORDER BY state IN ('sending','uncertain') DESC, updated_at DESC, rowid DESC LIMIT 1",
            [format!("{}*", prefix(b))],
            |r| {
                let request: ManagedRequest = chausar_kernel::json_col(r, "request")?;
                let response: Option<String> = r.get("response")?;
                Ok(ManagedReceipt {
                    id: r.get("id")?,
                    state: chausar_kernel::enum_col(r, "state")?,
                    generation: request.generation,
                    offer: request.offer,
                    reference: response.and_then(|s| serde_json::from_str(&s).ok()),
                })
            },
        )
        .optional()?;
    Ok(ManagedStatus { host_owner: c.is_host_owner(), receipt })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ManagedPick {
    connection: String,
    revision: i64,
    offer: String,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct ManagedRequest {
    account: String,
    server: String,
    revision: i64,
    generation: String,
    offer: ManagedOffer,
    expires_at: i64,
}

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct ManagedReview {
    connection: String,
    ticket: String,
    remaining_ms: i64,
    request: ManagedRequest,
}

// An owner can review another choice at any time. Only the last review may be
// submitted. It is consumed once and does not survive restarting the engine.
type Pending = Arc<Mutex<Option<ManagedReview>>>;

fn direct(c: &Ctx) -> Result<()> {
    owner(c)?;
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Review managed server orders on the host itself."));
    }
    Ok(())
}

async fn check(c: &Ctx, i: &ManagedPick) -> Result<(BillingConnection, ManagedRequest)> {
    direct(c)?;
    let (b, view) = snapshot(c, &i.connection, None).await?;
    let managed = view.managed.ok_or_else(changed)?;
    if view.revision != i.revision {
        return Err(changed());
    }
    if let Some(r) = managed.local.and_then(|l| l.receipt) {
        if matches!(r.state, ReceiptState::Sending | ReceiptState::Uncertain) {
            return Err(Error::new(
                Code::Uncertain,
                "Check the previous server order with the provider first.",
            )
            .data(serde_json::json!({"receipt_id": r.id})));
        }
        if r.state == ReceiptState::Confirmed && r.generation == managed.generation {
            return Err(changed());
        }
    }
    let offer = managed.offers.into_iter().find(|o| o.id == i.offer).ok_or_else(changed)?;
    let request = ManagedRequest {
        account: view.account,
        server: view.server,
        revision: view.revision,
        generation: managed.generation,
        offer,
        expires_at: view.as_of.min(c.k.now()) + chausar_kernel::MINUTE,
    };
    Ok((b, request))
}

pub(super) fn register(s: &mut Setup) {
    let pending = Pending::default();
    let reviews = pending.clone();
    s.ops.add(
        Op::new(Effect::Fetch, "billing.server_review", "Review a managed server order").ui_only(),
        move |c: Ctx, i: ManagedPick| {
            let reviews = reviews.clone();
            async move {
                let (_, request) = check(&c, &i).await?;
                let review = ManagedReview {
                    connection: i.connection,
                    ticket: new_id("review"),
                    remaining_ms: request.expires_at - c.k.now(),
                    request,
                };
                *reviews.lock().unwrap_or_else(|e| e.into_inner()) = Some(review.clone());
                Ok(review)
            }
        },
    );
    s.ops.add(
        Op::new(Effect::Spend, "billing.server_order", "Place a reviewed server order")
            .ui_only()
            .facts(order::facts),
        move |c, i| order::submit(c, i, pending.clone()),
    );
}
