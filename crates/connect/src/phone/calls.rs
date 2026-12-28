//! Live observations belong to Twilio. Accept only this account, line, direction,
//! party and call reference. An outgoing call must also have our own receipt.
use super::{PhoneLine, changed, load, lock, number, owner, receipt_recovery, review, sid, twilio};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Dispatch, Error, Facts, Ms, Result, Tx};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::future::Future;
use std::time::Duration;

#[derive(Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct PhoneParties {
    pub line_id: String,
    pub sid: String,
    pub from: String,
    pub to: String,
}

#[derive(Serialize, Deserialize, JsonSchema)]
pub(super) struct PhoneCall {
    pub parties: PhoneParties,
    pub incoming: bool,
    pub status: String,
    pub created_at: Ms,
    pub seconds: Option<u32>,
    pub price: Option<String>,
    pub currency: Option<String>,
}

impl PhoneCall {
    pub(super) fn parse(line: &PhoneLine, row: &Value) -> Option<Self> {
        let id = row["sid"].as_str()?;
        let from = row["from"].as_str()?;
        let to = row["to"].as_str()?;
        let status = row["status"].as_str()?;
        if row["account_sid"] != line.account
            || !sid(id, "CA")
            || !number(from)
            || !number(to)
            || !matches!(
                status,
                "queued"
                    | "ringing"
                    | "in-progress"
                    | "completed"
                    | "busy"
                    | "no-answer"
                    | "failed"
                    | "canceled"
            )
        {
            return None;
        }
        let created_at =
            chrono::DateTime::parse_from_rfc2822(row["date_created"].as_str()?).ok()?.timestamp_millis();
        let incoming = match row["direction"].as_str()? {
            "inbound"
                if line.incoming
                    && to == line.number
                    && row["phone_number_sid"] == line.number_sid
                    && created_at >= line.connected_at =>
            {
                true
            }
            "outbound-api" if from == line.number => false,
            _ => return None,
        };
        let unit = row["price_unit"].as_str().unwrap_or_default();
        // Twilio reports debits with a minus sign. Retain their precise decimals.
        let price = row["price"]
            .as_str()
            .map(|p| p.strip_prefix('-').unwrap_or(p))
            .filter(|p| twilio::rounded_up(p, unit).is_some())
            .map(str::to_owned);
        Some(Self {
            parties: PhoneParties {
                line_id: line.id.clone(),
                sid: id.into(),
                from: from.into(),
                to: to.into(),
            },
            incoming,
            status: status.into(),
            created_at,
            seconds: row["duration"].as_str().and_then(|s| s.parse().ok()),
            currency: price.as_ref().map(|_| unit.to_owned()),
            price,
        })
    }

    // A list or individual lookup can lag behind a confirmed hangup. The
    // same call cannot become live again, even if the panel was reopened.
    fn respect_hangup(self, c: &Ctx) -> Result<Self> {
        if !matches!(self.status.as_str(), "queued" | "ringing" | "in-progress") {
            return Ok(self);
        }
        let ws = owner(c)?;
        let ended: Option<String> = c.read(|db| {
            Ok(db
                .query_row(
                    "SELECT response FROM receipts WHERE workspace_id=? AND tool='phone.end'
                 AND key=? AND state='confirmed' AND response IS NOT NULL",
                    params![ws, format!("phone.end:{}", self.parties.sid)],
                    |r| r.get(0),
                )
                .optional()?)
        })?;
        if let Some(response) = ended
            && let Ok(call) = serde_json::from_str::<Self>(&response)
            && call.parties == self.parties
        {
            return Ok(call);
        }
        Ok(self)
    }

    fn belongs(&self, c: &Ctx) -> Result<bool> {
        let ws = owner(c)?;
        let p = &self.parties;
        let other = if self.incoming { &p.from } else { &p.to };
        if c.k.is_forgotten(ws, std::slice::from_ref(other), None)?[0] {
            return Ok(false);
        }
        if self.incoming {
            return Ok(true);
        }
        c.read(|db| {
            Ok(db.query_row(
                "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND tool='phone.speak'
              AND state='confirmed' AND json_extract(response,'$.parties.sid')=?
              AND json_extract(response,'$.parties.line_id')=? AND json_extract(response,'$.parties.to')=?
              AND json_extract(response,'$.parties.from')=?)",
                params![ws, p.sid, p.line_id, p.to, p.from],
                |r| r.get(0),
            )?)
        })
    }
}

#[derive(Serialize, JsonSchema)]
pub(super) struct PhoneHistory {
    calls: Vec<PhoneCall>,
    unresolved: bool,
    /// A confirmed outgoing call lacks a provider reference. Never infer one from a number.
    missing_reference: bool,
    recovery: Vec<receipt_recovery::RecoveryOffer>,
}

#[derive(Deserialize, JsonSchema)]
pub(super) struct RecentPhoneCalls {
    id: String,
    /// Prefer a direct observation while Twilio's call list catches up.
    watch: Option<PhoneParties>,
    /// On explicit owner action, verify only the provider reference already bound to this receipt.
    recover_receipt: Option<String>,
}

pub(super) async fn recent(c: Ctx, i: RecentPhoneCalls) -> Result<PhoneHistory> {
    if let Some(receipt) = i.recover_receipt {
        let _guard = lock(&c).await?;
        let (l, api) = load(&c, &i.id)?;
        let recovered = receipt_recovery::reconcile(&c, &l, &api, &receipt).await?;
        return history(&c, &l, vec![recovered.respect_hangup(&c)?]);
    }
    let (l, api) = load(&c, &i.id)?;
    let mut rows = api.list("From", &l.number).await?;
    if l.incoming {
        rows.extend(api.list("To", &l.number).await?);
    }
    let mut calls = Vec::new();
    // Watching is an optional hint. A disappeared, forgotten or mismatched
    // call must not suppress independently verified callers on this line.
    if let Some(p) = i.watch
        && let Ok(current) = checked(&c, &l, &api, &p).await
    {
        calls.push(current);
    }
    for call in rows.iter().filter_map(|v| PhoneCall::parse(&l, v)) {
        if !calls.iter().any(|r| r.parties.sid == call.parties.sid) && call.belongs(&c)? {
            calls.push(call.respect_hangup(&c)?);
        }
    }
    calls.sort_by_key(|r| std::cmp::Reverse(r.created_at));
    history(&c, &l, calls)
}

fn history(c: &Ctx, l: &PhoneLine, calls: Vec<PhoneCall>) -> Result<PhoneHistory> {
    if super::line(c)?.as_ref() != Some(l) {
        return Err(changed());
    }
    let ws = owner(c)?;
    let missing_reference = c.read(|db| {
        Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=? AND tool='phone.speak'
                AND state='confirmed' AND json_extract(request,'$.line_id')=?
                AND json_extract(request,'$.incoming_sid') IS NULL
                AND json_extract(response,'$.parties.sid') IS NULL)",
            params![ws, l.id],
            |r| r.get(0),
        )?)
    })?;
    for call in &calls {
        super::conversation::observed(c, call);
    }
    Ok(PhoneHistory {
        calls,
        unresolved: unresolved(c)?,
        missing_reference,
        recovery: receipt_recovery::offers(c, l)?,
    })
}

pub(super) fn uncertain() -> Error {
    Error::new(Code::Uncertain, "Check the earlier phone receipt in Activity and Twilio first.")
}

pub(super) fn unresolved(c: &Ctx) -> Result<bool> {
    let ws = owner(c)?;
    c.read(|db| {
        let pending = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM receipts WHERE workspace_id=?
                AND tool IN ('phone.speak','phone.end','phone.reply') AND state IN ('sending','uncertain')
                AND NOT (tool='phone.speak' AND state='uncertain' AND key LIKE 'verified:phone.speak:%'
                    AND json_extract(request,'$.incoming_sid') IS NULL
                    AND json_type(response,'$.abandoned_at') IS 'integer'))",
            [ws],
            |r| r.get(0),
        )?;
        Ok(pending)
    })
}

pub(super) async fn checked(
    c: &Ctx,
    l: &PhoneLine,
    api: &twilio::Api,
    p: &PhoneParties,
) -> Result<PhoneCall> {
    if p.line_id != l.id || (p.from != l.number && p.to != l.number) {
        return Err(changed());
    }
    let row = api.fetch(&p.sid).await?;
    let current = PhoneCall::parse(l, &row).filter(|v| v.parties == *p).ok_or_else(changed)?;
    if !current.belongs(c)? {
        return Err(changed());
    }
    current.respect_hangup(c)
}

/// A successful HTTP code alone says nothing about which call was changed.
/// A malformed, redirected, timed-out or server-error response stays uncertain.
pub(super) async fn submit(
    c: &Ctx,
    connect: impl Future<Output = Result<twilio::Submission>>,
    l: &PhoneLine,
    p: &PhoneParties,
    consent: Option<&review::PhoneMessage>,
    mut authorize: impl FnMut(&Tx, Option<&str>, &mut twilio::Submission) -> Result<()>,
) -> Dispatch {
    let unknown = || Dispatch::Unknown(uncertain().message);
    let mut started = false;
    let stop = c.k.stopping();
    let response = tokio::select! {
        biased;
        _ = c.cancel.cancelled() => Err(Error::new(Code::Cancelled, "Stopped.")),
        _ = stop.cancelled() => Err(Error::new(Code::Cancelled, "Stopped.")),
        response = tokio::time::timeout(Duration::from_secs(10), async {
            let mut post = connect.await?;
            while !post.complete() {
                post.writable().await?;
                let result = if let Some(message) = consent {
                    review::with_consent(c, message, |tx, id| authorize(tx, Some(id), &mut post)).await
                } else {
                    c.write(|tx| authorize(tx, None, &mut post))
                };
                // A local commit error after the write leaves a possible send.
                started = post.started();
                result?;
            }
            post.response().await
        }) => response.unwrap_or_else(|_| Err(Error::unavailable(
            "Twilio did not return the expected call details."
        ))),
    };
    let r = match response {
        Ok(reply) => reply,
        Err(_) if started => return unknown(),
        Err(e) => return Dispatch::Rejected(e),
    };
    if matches!(r.status, 400 | 401 | 403 | 404 | 422 | 429) {
        return Dispatch::Rejected(twilio::refused(r.status));
    }
    if !(200..300).contains(&r.status) {
        return unknown();
    }
    let Ok(row) = serde_json::from_slice::<Value>(&r.body) else { return unknown() };
    let Some(call) = PhoneCall::parse(l, &row) else { return unknown() };
    if call.parties.from != p.from
        || call.parties.to != p.to
        || (p.sid.is_empty() && call.incoming)
        || (!p.sid.is_empty() && call.parties.sid != p.sid)
        || (consent.is_none() && matches!(call.status.as_str(), "queued" | "ringing" | "in-progress"))
    {
        return unknown();
    }
    Dispatch::Confirmed(json!(call))
}

pub(super) fn facts(v: &Value) -> Facts {
    Facts {
        connector: Some("twilio".into()),
        object_id: v["sid"].as_str().map(Into::into),
        content: Some(crate::content_hash(v)),
        ..Default::default()
    }
}

pub(super) async fn end(c: Ctx, p: PhoneParties) -> Result<PhoneCall> {
    let _guard = lock(&c).await?;
    let (l, api) = load(&c, &p.line_id)?;
    let current = checked(&c, &l, &api, &p).await?;
    let status = match current.status.as_str() {
        "queued" | "ringing" => "canceled",
        "in-progress" => "completed",
        _ => return Err(Error::new(Code::NotAllowedNow, "This call has already ended.")),
    };
    let req = api.post(Some(&p.sid), &[("Status", status)])?;
    super::conversation::hangup(&c, &p);
    let receipt = c
        .external("phone.end", &format!("phone.end:{}", p.sid), "End this phone call", json!(p), || {
            submit(&c, twilio::Submission::connect(req), &l, &p, None, |_, _, post| {
                if c.cancel.is_cancelled()
                    || c.k.stopping().is_cancelled()
                    || super::line(&c)?.as_ref() != Some(&l)
                    || !current.belongs(&c)?
                {
                    return Err(changed());
                }
                post.try_send()
            })
        })
        .await?;
    serde_json::from_value(receipt.response.ok_or_else(changed)?).map_err(|_| changed())
}

#[cfg(test)]
#[path = "calls/dispatch_tests.rs"]
mod dispatch_tests;
