//! Recovery only reads local evidence. A check made before a restore cannot tell
//! us whether a refund or dispute was recorded after that copy was saved.
use super::*;
use chausar_connect::connection;
use chausar_kernel::{Event, Kernel, Subscriber, mark};

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum PaymentConcern {
    EarlierCheck,
    Interrupted,
    Restored,
    AccountChanged,
    Duplicate,
}

pub(super) fn history(db: &Connection) -> Result<String> {
    // Two copies may have the same timestamp. The kernel starts a new line on each restore.
    Ok(crate::text::sha(
        &json!([mark::lineage(db)?, mark::last_put_back(db)?.map(|p| p.noticed_at)]).to_string(),
    ))
}

#[derive(PartialEq)]
pub(super) struct Account {
    pub id: String,
    pub scope: String,
}

fn account(db: &Connection, ws: &str, m: &Made) -> Result<Option<Account>> {
    let mut matches = connection::list(db, ws, Some(&m.provider))?.into_iter().filter(|a| {
        connection::works(a) && connection::free(a) && a.account.as_ref().is_some_and(|w| w.id == m.account)
    });
    // The link receipt identifies a provider account, not which of two
    // connections with different destinations or grants to use.
    let Some(a) = matches.next().filter(|_| matches.next().is_none()) else { return Ok(None) };
    let scope = crate::text::sha(&json!([ws, a.id, a.connector, m.account, a.config, a.scopes]).to_string());
    Ok(Some(Account { id: a.id, scope }))
}

/// Keep the opaque credential revision in memory for this request only.
pub(super) fn lookup(c: &Ctx, db: &Connection, m: &Made) -> Result<Option<(Account, String)>> {
    let Some(a) = account(db, c.workspace()?, m)? else { return Ok(None) };
    let field = if m.provider == "stripe" { "key" } else { "key_secret" };
    let name = connection::secret_name(&a.id, field);
    Ok(c.k.vault().revision_in(db, &name)?.map(|v| (a, v)))
}

/// One provider payment (or Stripe charge) cannot prove two different links.
/// Check under the same write lock as the new proof, even across candidates.
pub(super) fn reused(db: &Connection, ws: &str, m: &Made, result: &Answer) -> Result<bool> {
    let prefix = format!("payment:{}:{}:", m.provider, m.account);
    Ok(opt(
        db,
        "SELECT 1 FROM careers_settings WHERE workspace_id=?1 AND substr(key,1,length(?2))=?2
         AND key<>?3 AND (value ->> '$.provider_payment_id'=?4 OR value ->> '$.charge_id'=?5) LIMIT 1",
        params![ws, prefix, m.key(), result.payment, result.charge],
        |_| Ok(()),
    )?
    .is_some())
}

/// Reads and restart recovery apply the same rule, including while a connection
/// event is still waiting to be processed.
pub(super) fn current(
    db: &Connection,
    ws: &str,
    check: &Check,
    line: &str,
) -> Result<(PaymentFinding, Option<PaymentConcern>)> {
    use PaymentConcern::*;
    use PaymentFinding::*;
    if check.history.is_none() {
        return Ok((Unknown, Some(EarlierCheck)));
    }
    if check.history.as_deref() != Some(line) {
        return Ok((Unknown, Some(Restored)));
    }
    let Some(m) = behind(db, ws, &check.candidate_id, &check.payment_id)? else {
        return Ok((Mismatch, None));
    };
    let Some(proof) = setting::<Proof>(db, ws, &m.key())? else {
        return Ok((Mismatch, None));
    };
    if check.receipt_id != m.receipt || !proof.matches(&check.candidate_id, &check.payment_id, &m) {
        return Ok((Mismatch, None));
    }
    if account(db, ws, &m)?.is_none_or(|a| check.scope.as_ref() != Some(&a.scope)) {
        return Ok((Disconnected, Some(AccountChanged)));
    }
    Ok((Confirmed, None))
}

fn reconcile(tx: &Tx, ws: &str, startup: bool) -> Result<()> {
    let rows = all(
        tx,
        "SELECT s.value FROM careers_settings s JOIN careers_candidates c
           ON c.workspace_id=s.workspace_id AND c.id=s.value ->> '$.candidate_id'
         WHERE s.workspace_id=? AND s.key GLOB 'payment_check:*' AND c.name!='Erased'
           AND (s.value ->> '$.status'='confirmed' OR (? AND s.value ->> '$.attempt' IS NOT NULL))",
        params![ws, startup],
        |r| r.get::<_, String>(0),
    )?;
    if rows.is_empty() {
        return Ok(());
    }
    let line = history(tx)?;
    for raw in rows {
        let mut check: Check = serde_json::from_str(&raw)?;
        (check.status, check.concern) = if check.attempt.take().is_some() {
            (PaymentFinding::Unknown, Some(PaymentConcern::Interrupted))
        } else {
            current(tx, ws, &check, &line)?
        };
        if check.status == PaymentFinding::Confirmed {
            continue;
        }
        flag(tx, ws, &check.candidate_id, Some(&check.payment_id))?;
        save(tx, ws, &check)?;
    }
    Ok(())
}

pub(crate) fn recover(k: &Kernel) -> Result<()> {
    k.db().write_as("system:careers", |tx| {
        for ws in crate::db::strings(
            tx,
            "SELECT DISTINCT workspace_id FROM careers_settings WHERE key GLOB 'payment_check:*'",
            [],
        )? {
            reconcile(tx, &ws, true)?;
        }
        Ok(())
    })
}

/// Invalidate the projected relation as well as the owner view when access changes.
pub(super) struct Watch;
#[async_trait::async_trait]
impl Subscriber for Watch {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        let Some(ws) = &e.workspace_id else { return Ok(()) };
        // An orphan event names the client record. All other events name the connection.
        let sql =
            "SELECT 1 FROM connections WHERE workspace_id=? AND id=? AND connector IN ('razorpay','stripe')";
        if e.kind != "orphaned" && k.db().read(|db| opt(db, sql, [ws, &e.entity_id], |_| Ok(())))?.is_none() {
            return Ok(());
        }
        k.db().write_as("system:careers", |tx| reconcile(tx, ws, false))
    }
}
