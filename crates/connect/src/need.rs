//! `connectors.list {need}`: given what a task needs, say which connector fits, why, what it
//! costs and what else would do. Deterministic word matching over the manifests, so an agent can
//! offer the right one and carry on once it is connected.

use crate::connection::{self, ConnectionState};
use crate::hub::Hub;
use crate::manifest::{Manifest, ScopeNote, SignInKind, Verification};
use chausar_kernel::kernel::{RequestSavedAccount, SavedAccount, SavedAccounts};
use chausar_kernel::{ById, Ctx, Effect, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Deserialize, JsonSchema)]
pub struct ConnectorsList {
    /// What the task needs, in a few words: "send email", "post in Slack", "find jobs".
    #[serde(default)]
    pub need: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct VerbCard {
    pub tool: String,
    pub title: String,
    pub effect: Effect,
}
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConnectionBrief {
    pub id: String,
    pub label: String,
    pub state: ConnectionState,
    pub account: Option<String>,
    /// Whose it is, when it belongs to a record (usually a client).
    pub belongs_to: Option<crate::belongs::Belongs>,
    /// The record it belonged to is gone: it sends nothing until a person says whose it is.
    pub orphaned: bool,
}
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConnectorCard {
    pub id: String,
    pub name: String,
    pub enables: String,
    pub category: String,
    pub sign_in: Vec<SignInKind>,
    pub needs_account: bool,
    pub cost: String,
    pub setup: Vec<String>,
    pub scopes: Vec<ScopeNote>,
    pub capabilities: Vec<String>,
    pub triggers: Vec<String>,
    pub alternatives: Vec<String>,
    pub verification: Verification,
    pub verification_note: Option<String>,
    pub docs_url: String,
    /// Charges per call: connections get a monthly allowance.
    pub priced: bool,
    /// What agents may do with it once connected.
    pub verbs: Vec<VerbCard>,
    pub connected: bool,
    pub connections: Vec<ConnectionBrief>,
}
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Recommendation {
    pub connector: String,
    pub name: String,
    pub reason: String,
    pub cost: String,
    pub needs_account: bool,
    pub connected: bool,
    /// Another connector that would also do, with why.
    pub alternative: Option<String>,
    /// What to say to the owner, and the call that starts connecting it.
    pub offer: String,
}
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConnectorsListed {
    pub connectors: Vec<ConnectorCard>,
    /// Best matches for `need`, best first. Empty when nothing fits.
    pub recommendations: Vec<Recommendation>,
}

fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2 && !STOP.contains(w))
        .map(|w| w.trim_end_matches('s').to_string())
        .collect()
}
const STOP: &[&str] = &[
    "the", "and", "for", "with", "from", "into", "that", "this", "can", "our", "your", "use", "using",
    "need", "want",
];

/// Score and the phrase that matched best.
fn score(m: &Manifest, need: &[String]) -> (u32, Option<String>) {
    let mut total = 0;
    let mut best: Option<(u32, String)> = None;
    for k in &m.keywords {
        let kw = words(k);
        let hit = kw.iter().filter(|w| need.contains(w)).count() as u32;
        if hit > 0 && hit as usize == kw.len() {
            total += 4 * hit;
            // A keyword names the service, not what it does: the reason is then what it enables.
            if best.as_ref().is_none_or(|b| b.0 < 4 * hit) {
                best = Some((4 * hit, String::new()));
            }
        }
    }
    for c in &m.capabilities {
        let hit = words(c).iter().filter(|w| need.contains(w)).count() as u32;
        total += 2 * hit;
        if hit > 0 && best.as_ref().is_none_or(|b| b.0 < 2 * hit) {
            best = Some((2 * hit, c.clone()));
        }
    }
    let name = words(&m.name);
    total += 5 * name.iter().filter(|w| need.contains(w)).count() as u32;
    total += words(&m.enables).iter().filter(|w| need.contains(w)).count() as u32;
    (total, best.map(|b| b.1).filter(|w| !w.is_empty()))
}

pub fn list(ctx: &Ctx, hub: &Arc<Hub>, i: ConnectorsList) -> Result<ConnectorsListed> {
    let ws = ctx.workspace()?;
    let rows = ctx.read(|db| connection::list(db, ws, None))?;
    let card = |m: &Manifest| {
        let connections: Vec<ConnectionBrief> = rows
            .iter()
            .filter(|c| c.connector == m.id)
            .map(|c| ConnectionBrief {
                id: c.id.clone(),
                label: c.label.clone(),
                state: c.state,
                account: c.account.as_ref().map(|a| a.email.clone().unwrap_or_else(|| a.name.clone())),
                belongs_to: c.belongs_to.clone(),
                orphaned: c.orphaned,
            })
            .collect();
        ConnectorCard {
            id: m.id.clone(),
            name: m.name.clone(),
            enables: m.enables.clone(),
            category: m.category.clone(),
            sign_in: m.sign_in.iter().map(|s| s.kind).collect(),
            needs_account: m.needs_account(),
            cost: m.cost.clone(),
            setup: m.setup.clone(),
            scopes: m.scopes.clone(),
            capabilities: m.capabilities.clone(),
            triggers: m.triggers.clone(),
            alternatives: m.alternatives.clone(),
            verification: m.verification,
            verification_note: m.verification_note.clone(),
            docs_url: m.docs_url.clone(),
            priced: crate::allowance::priced(m),
            verbs: m
                .verbs
                .iter()
                .map(|v| VerbCard {
                    tool: format!("{}.{}", m.id, v.name),
                    title: v.title.clone(),
                    effect: v.effect,
                })
                .collect(),
            connected: !m.needs_account()
                || connections.iter().any(|c| {
                    !c.orphaned
                        && c.belongs_to.is_none()
                        && c.state == ConnectionState::Ready
                        && c.account.is_some()
                }),
            connections,
        }
    };
    let mut cards: Vec<ConnectorCard> = hub
        .manifests()
        .filter(|m| i.category.as_deref().is_none_or(|c| m.category == c))
        .map(|m| card(m))
        .collect();
    let mut recommendations = Vec::new();
    if let Some(need) = i.need.as_deref().filter(|n| !n.trim().is_empty()) {
        let want = words(need);
        let mut scored: Vec<(u32, &Arc<Manifest>, Option<String>)> = hub
            .manifests()
            .map(|m| {
                let (s, why) = score(m, &want);
                (s, m, why)
            })
            .filter(|(s, _, _)| *s >= 3)
            .collect();
        let connected = |id: &str| cards.iter().any(|c| c.id == id && c.connected);
        // Best match first; among equals prefer what already works, then what needs no account.
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then(connected(&b.1.id).cmp(&connected(&a.1.id)))
                .then(a.1.needs_account().cmp(&b.1.needs_account()))
        });
        let top: Vec<_> = scored.iter().take(3).collect();
        for (n, (_, m, why)) in top.iter().enumerate() {
            let other = top
                .iter()
                .enumerate()
                .find(|(k, _)| *k != n)
                .map(|(_, (_, o, _))| Arc::clone(o))
                .or_else(|| m.alternatives.iter().find_map(|a| hub.connector(a).ok().map(|x| x.1)));
            let is_connected = connected(&m.id);
            recommendations.push(Recommendation {
                connector: m.id.clone(),
                name: m.name.clone(),
                reason: match why {
                    Some(w) => format!("{} can {}.", m.name, w.to_lowercase()),
                    None => m.enables.clone(),
                },
                cost: m.cost.clone(),
                needs_account: m.needs_account(),
                connected: is_connected,
                alternative: other.map(|o| {
                    format!(
                        "{}: {} ({})",
                        o.name,
                        o.enables,
                        if o.needs_account() { o.cost.clone() } else { "no account needed".into() }
                    )
                }),
                offer: if is_connected {
                    format!("{} is ready to use.", m.name)
                } else {
                    format!(
                        "Connect {} to continue: {} Cost: {} Call connections.request with connector \"{}\".",
                        m.name, m.enables, m.cost, m.id
                    )
                },
            });
        }
        // Show recommended connectors first in the catalogue too.
        cards.sort_by_key(|c| recommendations.iter().position(|r| r.connector == c.id).unwrap_or(usize::MAX));
    }
    Ok(ConnectorsListed { connectors: cards, recommendations })
}

fn hub(ctx: &Ctx) -> Result<Arc<Hub>> {
    ctx.k.ext::<Hub>().ok_or_else(|| Error::internal("connect hub missing"))
}

/// Deliberately has no place for a password, credential, sign-in URL or user-supplied
/// description. The person sees the capabilities and cost from the installed connector.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequestConnection {
    pub connector: String,
    /// Ask the host owner to choose an existing saved account in a direct chat.
    /// Do not include connection_id. End the turn and wait for their choice or refusal.
    #[serde(default)]
    pub choose_saved: bool,
    /// Keep repair of a specific account tied to that account, even if others work.
    #[serde(default)]
    pub connection_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ConnectionAvailability {
    pub connector: String,
    pub needs_account: bool,
    /// An empty list for tools that do not require a sign-in. Never guess between accounts.
    pub ready_accounts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_for_owner: Option<bool>,
}

fn request(ctx: &Ctx, i: RequestConnection) -> Result<ConnectionAvailability> {
    let ws = ctx.workspace()?;
    let (_, m) = hub(ctx)?.connector(&i.connector)?;
    if i.choose_saved {
        let unavailable = || Error::invalid("Ask for a saved account in a direct chat with the owner.");
        if i.connection_id.is_some() || !m.needs_account() {
            return Err(unavailable());
        }
        let ask = ctx.k.ext::<RequestSavedAccount>().ok_or_else(unavailable)?;
        (ask.0)(ctx, &m.id, &m.name)?;
        return Ok(ConnectionAvailability {
            connector: m.id.clone(),
            needs_account: true,
            ready_accounts: vec![],
            waiting_for_owner: Some(true),
        });
    }
    let accounts = ctx.read(|c| connection::list(c, ws, Some(&m.id)))?;
    let mut matching = accounts
        .iter()
        .filter(|a| {
            !a.orphaned
                && match &i.connection_id {
                    Some(id) => a.id == *id,
                    None => connection::free(a),
                }
        })
        .peekable();
    if let Some(id) = &i.connection_id
        && matching.peek().is_none()
    {
        return Err(Error::not_found("connection", id));
    }
    let ready_accounts: Vec<_> = matching
        .filter(|a| a.state == ConnectionState::Ready && a.account.is_some())
        .map(|a| a.id.clone())
        .collect();
    if ready_accounts.is_empty() && (m.needs_account() || i.connection_id.is_some()) {
        let mut error = crate::tools::not_connected(&m);
        if let Some(id) = i.connection_id {
            error.data = Some(serde_json::json!({"connector":m.id,"connection_id":id}));
        }
        return Err(error);
    }
    Ok(ConnectionAvailability {
        connector: m.id.clone(),
        needs_account: m.needs_account(),
        ready_accounts,
        waiting_for_owner: None,
    })
}

// The caller supplies the transaction so a changed sign-in cannot win a race
// between checking the reviewed reference and settling the owner's question.
fn saved_accounts(
    ctx: &Ctx,
    db: &chausar_kernel::rusqlite::Connection,
    connector: &str,
    now: chausar_kernel::Ms,
) -> Result<Vec<SavedAccount>> {
    let ws = ctx.workspace()?;
    let hub = hub(ctx)?;
    let Ok((_, manifest)) = hub.connector(connector) else { return Ok(vec![]) };
    if crate::mcp::restrictions::require_personal(db, ws).is_err() {
        return Ok(vec![]);
    }
    let Some(review) = crate::removal::Review::scoped(ctx, db, None)? else { return Ok(vec![]) };
    let mut accounts = vec![];
    for row in connection::list(db, ws, Some(connector))? {
        if row.state != ConnectionState::Ready
            || !connection::free(&row)
            || row.account.is_none()
            || row.expires_at.is_some_and(|at| at <= now)
            || !manifest.sign_in.iter().any(|s| {
                s.kind == row.method
                    && (matches!(s.kind, SignInKind::Oauth | SignInKind::DeviceCode)
                        || s.fields.iter().any(|f| f.secret && f.required))
            })
            || connection::missing_sign_in(db, &hub, &row)?
        {
            continue;
        }
        accounts.push(SavedAccount {
            revision: review.connection(&row)?,
            label: crate::who::account_name(&row),
            added_at: row.created_at,
            id: row.id,
        });
    }
    Ok(accounts)
}

pub fn register(s: &mut Setup) {
    s.provide(Arc::new(SavedAccounts(saved_accounts)));
    s.ops.add(Op::read("connections.request","Ask the owner to connect an app")
        .describe("When a task needs a specific direct account, check it before using any tool. If missing, the owner sees its private setup card and your work waits. This never opens a sign-in, sends anything, or returns keys. Use the connector ID from connectors.list. For a particular account include connection_id. To ask which saved account to use in the owner's direct chat, pass choose_saved:true instead of connection_id. End your turn. Only the chosen reference comes back and it grants no permission."),
        |c:Ctx,i:RequestConnection|async move {request(&c,i)});
    s.ops.add(
        Op::read("connectors.list", "Find a connector")
            .describe("The services Chausar can connect to. Give `need` (what the task requires, in a few words) to get recommendations with the reason, the cost and an alternative. If the right one is not connected, offer it to the owner and continue once it is ready."),
        |c: Ctx, i: ConnectorsList| async move { list(&c, &hub(&c)?, i) },
    );
    s.ops.add(Op::read("connectors.get", "Describe one connector"), |c: Ctx, i: ById| async move {
        let (_, m) = hub(&c)?.connector(&i.id)?;
        Ok::<Manifest, Error>((*m).clone())
    });
}
