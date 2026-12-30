//! Only the owner on this computer can compare a saved copy with the selected version.
//! No widget query, question, notification or grant write is part of this review.
use super::{CheckedPage, Page, PageAccess, desktop, hash, question, questions, unavailable};
use chausar_kernel::{Ctx, Result, new_id};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::json;

#[derive(Serialize, JsonSchema)]
pub(super) struct DesktopAudience {
    agent: String,
    chat: String,
    group: bool,
}

impl From<question::Source> for DesktopAudience {
    fn from(source: question::Source) -> Self {
        Self { agent: source.agent, chat: source.chat, group: source.group }
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct DesktopUpgrade {
    from: u32,
    keep_ask: bool,
    keep_notify: bool,
    seen: String,
    /// Fresh even when the same choices are saved twice on one version.
    revision: String,
}

pub(super) fn review(c: &Ctx, ws: &str, id: &str, next: &Page) -> Result<(CheckedPage, DesktopUpgrade)> {
    let grant = desktop::Grant::installed(&c.k, id)?;
    let old = questions::target(&grant);
    if grant.workspace != ws || old.id != next.id || old.page != next.page || old.version > next.version {
        return Err(unavailable());
    }
    c.read(|db| {
        let db = db.unchecked_transaction()?;
        let access = PageAccess::read(&db, c.k.now())?;
        let shown = access.check(&db, ws, next)?;
        // Reconstruct the old fingerprint using today's login, workspace and chat roster.
        // An unprovable legacy copy can never be claimed just by matching its page ID.
        let prior = access.resolve(&db, ws, &old, true);
        let owner = grant.scope.split_once(':').map(|(id, _)| id).or(grant.owner.as_deref());
        if !owner.map_or_else(|| access.check(&db, ws, &old).is_ok(), |id| id == access.account) {
            return Err(unavailable());
        }
        let continuous =
            prior.is_ok_and(|previous| matches!((&previous.source, &shown.source), (Ok(a), Ok(b)) if a == b));
        let keep_ask = continuous && grant.can_ask();
        let keep_notify = continuous && grant.can_notify();
        let seen = hash(
            &json!([
                ws,
                id,
                old.id,
                old.page,
                old.version,
                grant.scope,
                grant.owner,
                grant.revision,
                grant.ask_epoch,
                grant.can_ask(),
                grant.can_notify(),
                next.version,
                shown.scope,
                keep_ask,
                keep_notify
            ])
            .to_string(),
        );
        Ok((
            shown,
            DesktopUpgrade { from: old.version, keep_ask, keep_notify, seen, revision: new_id("consent") },
        ))
    })
}
