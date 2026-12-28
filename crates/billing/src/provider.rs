//! Billing provider v1. A read-only bearer, scoped to one account and server, authorises
//! GET /v1/billing/snapshot. The provider returns a complete BillingSnapshot. For live
//! providers, ?after=N&wait=15 holds until a change or heartbeat, then returns a fresh
//! snapshot. Revisions increase whenever anything except as_of changes.
//!
//! Review paths are public, same-origin pages. They must sign the person in separately,
//! check account, server and revision again, and ask for confirmation before any change.
//! No browser session, checkout secret or arbitrary provider URL crosses the operation API.
use super::{BillingConnection, OwnerGrant, changed};
use chausar_kernel::{Code, Ctx, Error, MINUTE, Money, Result, Secret, money::MAX_MINOR};
use chausar_net::{Guard, Url, pinned, resolve, secret};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::HashSet, time::Duration};

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct BillingSnapshot {
    pub account: String,
    pub server: String,
    pub revision: i64,
    pub as_of: i64,
    /// Time left before this report expires, measured by the engine.
    // This value is always overwritten by verify before it reaches a client.
    #[serde(default)]
    #[schemars(required)]
    pub remaining_ms: i64,
    pub live: bool,
    pub subscription: SubscriptionStatus,
    pub current_plan: Option<String>,
    pub period_end: Option<i64>,
    pub plans: Vec<BillingPlan>,
    pub usage: Vec<BillingUsage>,
    pub personal_credits: Option<i64>,
    pub server_credits: Option<i64>,
    pub fallback: Option<CreditFallback>,
    pub referrals: Option<ReferralRewards>,
    pub transactions: Vec<BillingTransaction>,
    pub actions: Vec<BillingAction>,
    // Omit entirely for v1 providers so their existing watermark remains valid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub managed: Option<super::managed::ManagedServer>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    None,
    Trial,
    Active,
    PastDue,
    Ending,
    Cancelled,
    Paused,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct BillingPlan {
    id: String,
    name: String,
    price: Money,
    interval: BillingInterval,
    /// Included in price. Absent when the provider has not calculated tax.
    included_tax: Option<Money>,
    /// Optional paid service from the provider. This never changes the software licence.
    #[serde(skip_serializing_if = "Option::is_none")]
    commercial_service: Option<bool>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum BillingInterval {
    Month,
    Year,
    Once,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct BillingUsage {
    unit: String,
    used: i64,
    limit: Option<i64>,
    resets_at: Option<i64>,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CreditFallback {
    Off,
    Available,
    InUse,
    Exhausted,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct ReferralRewards {
    code: String,
    joined: i64,
    earned_credits: i64,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct BillingTransaction {
    id: String,
    at: i64,
    description: String,
    amount: Option<Money>,
    credits: Option<i64>,
    balance: CreditBalance,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum CreditBalance {
    Personal,
    Server,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub struct BillingAction {
    pub kind: BillingActionKind,
    pub plan: Option<String>,
    // Keep public routes on the engine until the owner chooses one.
    #[serde(skip_serializing)]
    #[schemars(skip)]
    pub path: String,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum BillingActionKind {
    Checkout,
    Manage,
    Buy,
    Grant,
    Redeem,
    Transfer,
    Referrals,
    Fallback,
}

pub fn identifier(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

fn label(s: &str) -> bool {
    !s.trim().is_empty()
        && s.len() <= 320
        && !s
            .chars()
            .any(|ch| ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
}

pub(super) fn valid_money(m: &Money) -> bool {
    (-MAX_MINOR..=MAX_MINOR).contains(&m.minor)
        && m.currency.len() == 3
        && m.currency.bytes().all(|b| b.is_ascii_uppercase())
}

pub(super) fn count(n: i64) -> bool {
    (0..=MAX_MINOR).contains(&n)
}
fn date(n: i64) -> bool {
    (1..=253_402_300_799_999).contains(&n)
}

pub(super) fn invalid() -> Error {
    Error::unavailable("The billing provider sent details Chausar could not verify.")
        .recovery("Check the account and server with your provider.")
}

impl BillingSnapshot {
    pub fn verify(&mut self, c: &BillingConnection, now: i64) -> Result<()> {
        if self.account != c.account || self.server != c.server {
            return Err(invalid());
        }
        if !(now - MINUTE + 1..=now + 5_000).contains(&self.as_of) {
            return Err(changed());
        }
        self.remaining_ms = (self.as_of + MINUTE - now).min(MINUTE);
        if let Some(managed) = &mut self.managed {
            managed.verify()?;
        }
        let mut plans = HashSet::new();
        let mut actions = HashSet::new();
        let mut transactions = HashSet::new();
        if !count(self.revision)
            || !self.period_end.is_none_or(date)
            || !self.personal_credits.is_none_or(count)
            || !self.server_credits.is_none_or(count)
            || self.plans.len() > 64
            || !self.plans.iter().all(|p| {
                identifier(&p.id)
                    && plans.insert(&p.id)
                    && label(&p.name)
                    && valid_money(&p.price)
                    && p.price.minor >= 0
                    && p.included_tax.as_ref().is_none_or(|tax| {
                        valid_money(tax)
                            && tax.currency == p.price.currency
                            && (0..=p.price.minor).contains(&tax.minor)
                    })
            })
            || self.current_plan.as_ref().is_some_and(|id| !plans.contains(id))
            || self.usage.len() > 64
            || !self.usage.iter().all(|u| {
                label(&u.unit) && count(u.used) && u.limit.is_none_or(count) && u.resets_at.is_none_or(date)
            })
            || !self
                .referrals
                .as_ref()
                .is_none_or(|r| identifier(&r.code) && count(r.joined) && count(r.earned_credits))
            || self.transactions.len() > 500
            || !self.transactions.iter().all(|t| {
                identifier(&t.id)
                    && transactions.insert(&t.id)
                    && date(t.at)
                    && t.at <= self.as_of
                    && label(&t.description)
                    && (t.amount.is_some() || t.credits.is_some())
                    && t.amount.as_ref().is_none_or(valid_money)
                    && t.credits.is_none_or(|n| (-MAX_MINOR..=MAX_MINOR).contains(&n))
            })
            || !self.actions.iter().all(|a| {
                actions.insert((&a.kind, &a.plan))
                    && a.path.len() <= 512
                    && a.path.strip_prefix('/').is_some_and(|s| s.split('/').all(identifier))
                    && match (&a.kind, &a.plan) {
                        (BillingActionKind::Checkout, Some(plan)) => plans.contains(plan),
                        (BillingActionKind::Checkout, None) | (_, Some(_)) => false,
                        _ => true,
                    }
            })
        {
            return Err(invalid());
        }
        Ok(())
    }

    /// Offer a reminder only when the owner can actually review an optional plan.
    pub(super) fn commercial_plans(&self) -> bool {
        self.current_plan.is_none()
            && matches!(self.subscription, SubscriptionStatus::None | SubscriptionStatus::Cancelled)
            && self.plans.iter().any(|p| {
                p.commercial_service == Some(true)
                    && self
                        .actions
                        .iter()
                        .any(|a| a.kind == BillingActionKind::Checkout && a.plan.as_ref() == Some(&p.id))
            })
    }

    /// A provider cannot change the terms under an unchanged revision.
    pub fn fingerprint(&self) -> Result<[u8; 32]> {
        let mut v = serde_json::to_value(self).map_err(|_| invalid())?;
        v["as_of"] = 0.into();
        v["remaining_ms"] = 0.into();
        for (i, a) in self.actions.iter().enumerate() {
            v["actions"][i]["path"] = a.path.clone().into();
        }
        Ok(Sha256::digest(serde_json::to_vec(&v).map_err(|_| invalid())?).into())
    }
}

pub fn origin(s: &str) -> Result<Url> {
    let bad = || Error::invalid("Enter the provider’s HTTPS origin without a path, password or query.");
    let url = Url::parse(s).map_err(|_| bad())?;
    if !matches!(url.scheme(), "https" | "http")
        || s.trim_end_matches('/') != url.origin().ascii_serialization()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(bad());
    }
    secret::may_carry(&url)?;
    Ok(url)
}

fn offline() -> Error {
    Error::unavailable("The billing provider could not be reached.")
        .recovery("Check the connection and refresh billing.")
}

pub async fn fetch(
    ctx: &Ctx,
    grant: &OwnerGrant,
    c: &BillingConnection,
    token: &Secret,
    after: Option<i64>,
) -> Result<BillingSnapshot> {
    #[cfg(not(test))]
    let mut url = origin(&c.origin)?;
    #[cfg(test)]
    let mut url = super::tests::endpoint(ctx, c);
    url.set_path("/v1/billing/snapshot");
    if let Some(n) = after {
        url.query_pairs_mut().append_pair("after", &n.to_string()).append_pair("wait", "15");
    }
    let client = client(&url, Duration::from_secs(if after.is_some() { 22 } else { 10 })).await?;
    // Resolution can itself take seconds. Check before sending the bearer.
    ctx.read(|db| grant.check(ctx, db))?;
    let reply = client
        .get(url)
        .bearer_auth(token.expose())
        .header("Cache-Control", "no-store")
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|_| offline())?;
    match reply.status().as_u16() {
        200 => (),
        401 | 403 => {
            return Err(Error::new(Code::AuthRequired, "The provider refused billing access.")
                .recovery("Disconnect billing and connect with a current read-only token."));
        }
        _ => return Err(offline()),
    }
    let body = body(reply).await?;
    let snapshot: BillingSnapshot = serde_json::from_slice(&body).map_err(|_| invalid())?;
    if snapshot.actions.iter().any(|a| a.path.contains(token.expose()))
        || serde_json::to_string(&snapshot).map_err(|_| invalid())?.contains(token.expose())
    {
        return Err(invalid());
    }
    Ok(snapshot)
}

pub(super) async fn client(url: &Url, timeout: Duration) -> Result<reqwest::Client> {
    let mut guard = Guard::default();
    if secret::this_computer(url) {
        guard.allowed_hosts.push(url.host_str().unwrap_or_default().trim_matches(['[', ']']).to_owned());
    }
    let addrs = tokio::time::timeout(timeout, resolve(url, &guard))
        .await
        .map_err(|_| offline())?
        .map_err(|_| offline())?;
    if secret::this_computer(url) && !addrs.iter().all(|a| a.ip().is_loopback()) {
        return Err(invalid());
    }
    let client = pinned(url, &addrs, timeout).map_err(|_| offline())?;
    secret::may_carry(url)?;
    Ok(client)
}

pub(super) async fn body(mut reply: reqwest::Response) -> Result<Vec<u8>> {
    let mut body = Vec::new();
    while let Some(chunk) = reply.chunk().await.map_err(|_| offline())? {
        if body.len() + chunk.len() > 256 * 1024 {
            return Err(invalid());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
