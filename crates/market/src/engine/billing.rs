//! `playbooks.bill`: the owner's own invoices to their clients, drafted from `billing.yaml` in
//! code. Prices come from the owner's answers; a share or per-unit quantity comes from a metric
//! worked out for the client and the month. Drafts only: the owner issues them.
//!
//! What it promises:
//! - Each rule, record and month is billed once. The claim records the exact terms in advance,
//!   and the draft and its link to the claim are saved in one transaction.
//! - Only months that have ended, in the workspace's time zone.
//! - A record is billed for a month if its rule held at any time in that month, as the record
//!   was then: a client who left on 28 November still gets November's bill, one who joined in
//!   December does not.
//! - Money in another currency, or in several, a price with no readable answer, or a negative
//!   share is never billed as if it were right: it is reported to the owner with the next step,
//!   and every other record is still billed.
//! - Months already billed are compared again (`playbooks.bill_review`, run by the daily clock):
//!   a payment recorded or refunded afterwards is shown to the owner with the adjustment ready.

use super::{all_rows, installed, raise, time};
use crate::expr::Num;
use crate::format::{Every, InvoiceRule, Playbook, PriceKind};
use crate::live::{self, Which};
use crate::metrics::{self, Scope};
use crate::runtime;
use chausar_kernel::{Ctx, Error, Op, Result, Setup};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

mod binding;
mod delivery;
use delivery::letters::{self, Progress};
pub(crate) use delivery::withhold_invoice_letter;

#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
pub struct BillInput {
    /// One installation; all of them when left out.
    #[serde(default)]
    pub installation: Option<String>,
    /// The month billed, such as `2026-11`. The month before today when left out. A month that
    /// has not ended is refused.
    #[serde(default)]
    pub period: Option<String>,
    /// Only this record.
    #[serde(default)]
    pub record: Option<String>,
    /// Only this billing rule.
    #[serde(default)]
    pub rule: Option<String>,
    /// Say what would be billed without drafting anything.
    #[serde(default)]
    pub dry_run: bool,
    /// For a month already billed (give period, record and rule): bring the bill up to date
    /// with payments recorded or refunded since. A draft is corrected; an issued invoice gets a
    /// second draft for what is still owed.
    #[serde(default)]
    pub adjust: bool,
}

/// An amount the owner typed, such as `4000` or `4000.50`, in minor units.
pub(crate) fn minor(n: Num, currency: &str) -> i64 {
    let e = chausar_kernel::money::exponent(currency);
    (n.round(e).0 * 10i128.pow(e) / crate::expr::SCALE) as i64
}

fn price_answer(params: &Map<String, Value>, param: &str) -> std::result::Result<Num, String> {
    match params.get(param).unwrap_or(&Value::Null) {
        Value::Null => Err(format!("the answer to {param} is missing")),
        v => runtime::number(v).ok_or_else(|| format!("the answer to {param} ({v}) is not an amount")),
    }
}

pub(crate) fn tax_terms(pb: &Playbook, params: &Map<String, Value>) -> Result<Option<(String, i64)>> {
    let b = &pb.billing;
    let Some(t) = b.tax_treatment.as_ref().and_then(|p| params.get(p)).and_then(Value::as_str) else {
        return Ok(None);
    };
    if t == "none" || t.is_empty() {
        return Ok(None);
    }
    if !["single", "igst", "cgst_sgst", "zero_rated_lut"].contains(&t) {
        return Err(Error::invalid(format!(
            "\"{t}\" is not a way of adding tax. Answer none, single, igst, cgst_sgst or zero_rated_lut."
        )));
    }
    let rate = match b.tax_rate.as_ref() {
        Some(p) => {
            price_answer(params, p).map_err(|why| Error::invalid(format!("Tax cannot be added: {why}.")))?
        }
        None if t == "zero_rated_lut" => Num::int(0),
        None => return Err(Error::invalid("Tax is to be added, but no answer gives its rate.")),
    };
    Ok(Some((t.to_string(), (rate.0 * 100 / crate::expr::SCALE) as i64)))
}

/// What one record owes under one rule for one period.
#[derive(Debug, Clone)]
struct Planned {
    key: String,
    rule: String,
    record: String,
    when: String,
    notes: String,
    /// Before tax, in minor units.
    amount: i64,
    /// For a separate adjustment, how much the original bill already accounts for.
    adjust_from: Option<i64>,
    input: Value,
}

/// Everything needed to bill one installation.
struct Run<'a> {
    c: &'a Ctx,
    inst: &'a crate::store::Installation,
    pb: &'a Playbook,
    params: Map<String, Value>,
    currency: String,
    tz: chrono_tz::Tz,
    today: String,
    /// The workspace's business details: `address`, `gstin`.
    settings: Value,
}

impl<'a> Run<'a> {
    async fn new(c: &'a Ctx, inst: &'a crate::store::Installation, pb: &'a Playbook) -> Result<Run<'a>> {
        let which = Which { installation: Some(inst.id.clone()), files: None, answers: None };
        let (_, params) = live::open(c, &which).await?;
        let currency = pb.manifest.currency.clone().unwrap_or_else(|| "INR".into());
        let tz = time::zone(c);
        let today = live::today(c);
        let ws = c.workspace()?.to_string();
        let settings = c.read(|db| Ok(chausar_kernel::base::workspace(db, &ws)?.settings))?;
        Ok(Run { c, inst, pb, params, currency, tz, today, settings })
    }

    fn key(&self, rule: &InvoiceRule, rid: &str, when: &str) -> String {
        format!("{}:{}:{rid}:{when}", self.inst.id, rule.id)
    }

    /// The month's first and last day, refusing one that has not ended.
    fn month(&self, period: &str) -> Result<(String, String)> {
        let days = metrics::month(period)
            .ok_or_else(|| Error::invalid(format!("{period} is not a month such as 2026-11.")))?;
        if days.1 >= self.today {
            return Err(Error::invalid(format!(
                "{} has not ended yet. Bill it from {}, when every payment of the month can be counted.",
                crate::show::month_name(period),
                crate::show::iso(crate::show::day(&days.1).unwrap_or(0) + 1)
            )));
        }
        Ok(days)
    }

    /// Whether a recurring price is charged by the days of a part month, from the owner's answer.
    fn by_days(&self, comp: &crate::format::PriceComponent) -> Result<bool> {
        let Some(p) = &comp.part_month else { return Ok(false) };
        match self.params.get(p).and_then(Value::as_str) {
            Some("by_days") => Ok(true),
            Some("full") => Ok(false),
            _ => Err(Error::invalid(format!(
                "{} cannot be billed: the answer to {p} (full month or by days) is missing.",
                comp.label
            ))),
        }
    }

    fn setting(&self, key: &str) -> Option<String> {
        self.settings
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    }

    fn answer(&self, param: &Option<String>) -> Option<Value> {
        param
            .as_ref()
            .and_then(|p| self.params.get(p))
            .filter(|v| !v.is_null() && v.as_str() != Some(""))
            .cloned()
    }

    /// The owner's own details an invoice must carry, asked for once before the first bill. Nothing is
    /// guessed: what is not known is named. With no tax added (a business that is not registered)
    /// there is no GSTIN, code or reverse-charge answer to ask for (CGST rule 46, to be confirmed).
    fn business_lacks(&self) -> Vec<String> {
        let mut out = vec![];
        if self.currency == "INR" {
            if self.setting("address").is_none() {
                out.push("your business address".to_string());
            }
            if self.tax().ok().flatten().is_some() {
                if self.setting("gstin").is_none() {
                    out.push("your GSTIN. If you are not registered for GST, answer \"none\" to how GST is added and no GSTIN is needed".to_string());
                }
                if self.answer(&self.pb.billing.service_code).is_none() {
                    out.push("the HSN or SAC code of what you sell".to_string());
                }
                if self.answer(&self.pb.billing.reverse_charge).is_none() {
                    out.push("whether your clients pay the tax under reverse charge".to_string());
                }
            }
        }
        out
    }

    /// What a client's invoice needs from the client's own record, and the details to print.
    /// `Err` names everything that is not known.
    async fn client_details(
        &self,
        customer: &str,
        amount: i64,
        tax: &Option<(String, i64)>,
    ) -> Result<Map<String, Value>> {
        let rec = self.c.call("objects.get", json!({"id": customer})).await?;
        let f = &rec["fields"];
        let name = rec["title"].as_str().unwrap_or(customer).to_string();
        let text = |k: &str| f[k].as_str().map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
        let mut out = Map::new();
        if self.currency != "INR" {
            return Ok(out);
        }
        let mut lacks: Vec<String> = vec![];
        if text("address").is_none() {
            lacks.push("their address".into());
        }
        if let Some((treatment, bps)) = tax {
            let buyer = text("tax_id").map(|g| g.to_ascii_uppercase());
            let seller = self.setting("gstin").map(|g| g.to_ascii_uppercase());
            let state = |g: &Option<String>| {
                g.as_ref().filter(|g| g.len() >= 2 && g.is_char_boundary(2)).map(|g| g[..2].to_string())
            };
            let place = state(&buyer).or_else(|| text("region"));
            match &place {
                Some(p) => {
                    out.insert("place_of_supply".into(), json!(p));
                }
                None => {
                    lacks.push("the state they are in (their GSTIN, or the state on their record)".into())
                }
            }
            if let Some(g) = &buyer {
                out.insert("buyer_tax_id".into(), json!(g));
            } else if amount + amount * bps / 10_000 > 5_000_000 {
                lacks.push("their GSTIN (needed on an invoice above ₹50,000)".into());
            }
            // IGST goes to a client in another state, CGST and SGST to one in the same: a mismatch is
            // named, never quietly billed.
            if let (Some(a), Some(b)) = (state(&seller), state(&buyer)) {
                if treatment == "igst" && a == b {
                    return Err(Error::invalid(format!(
                        "{name} is in the same state as you, so IGST does not apply, but GST is added as IGST. Change how GST is added, or bill this client by hand."
                    )));
                }
                if treatment == "cgst_sgst" && a != b {
                    return Err(Error::invalid(format!(
                        "{name} is in another state, so CGST and SGST do not apply, but GST is added as CGST and SGST. Change how GST is added, or bill this client by hand."
                    )));
                }
            }
        }
        if !lacks.is_empty() {
            return Err(Error::invalid(format!(
                "{name} cannot be billed yet: it needs {}.",
                lacks.join(" and ")
            )));
        }
        Ok(out)
    }

    /// The price an answer gives, or why it cannot be read.
    fn price(&self, param: &str) -> std::result::Result<Num, String> {
        price_answer(&self.params, param)
    }

    /// Plan one record's bill under one rule. `Ok(None)` when nothing is owed; `Err` is a problem
    /// for the owner, with the reason.
    async fn plan(&self, rule: &InvoiceRule, rid: &str, period: &str) -> Result<Option<Planned>> {
        let pb = self.pb;
        let (from, to) = match rule.every {
            Every::Month => self.month(period)?,
            Every::Once => ("0000-01-01".to_string(), self.month(period)?.1),
        };
        let when = match rule.every {
            Every::Month => period.to_string(),
            Every::Once => "once".into(),
        };
        let scope = Scope {
            record: Some(rid.to_string()),
            from: Some(from.clone()),
            to: Some(to.clone()),
            ..Default::default()
        };
        let start = if rule.every == Every::Once {
            i64::MIN
        } else {
            time::start_of(self.tz, &from).unwrap_or(i64::MIN)
        };
        let end = time::end_of(self.tz, &to).unwrap_or(i64::MAX);
        // A quantity below zero (refunds larger than what was counted) is never billed as if it
        // were nothing: whatever the rule says, the owner is told.
        if let Some(mid) = &rule.quantity
            && let Some(def) = pb.measure.metrics.iter().find(|m| &m.id == mid)
        {
            let mut sc = scope.clone();
            if def.per.is_none() {
                sc.record = None;
            }
            let v = metrics::scoped(self.c, pb, mid, &self.today, &sc, 0).await?;
            if let Some(n) = v.get("value").and_then(runtime::number).filter(|n| n.0 < 0) {
                return Err(Error::invalid(format!(
                    "{} for {} is negative ({n}): refunds are larger than what was counted. Nothing was drafted; agree a credit with the client.",
                    def.title,
                    crate::show::month_name(period)
                )));
            }
        }
        let days = held_days(
            self.c,
            pb,
            rule.billed.rule.as_deref(),
            rid,
            &self.params,
            start,
            end,
            &scope,
            self.tz,
        )
        .await?;
        if days.is_empty() {
            return Ok(None);
        }
        let customer = match &rule.billed.bill_to {
            None => rid.to_string(),
            Some(f) => {
                let rec = self.c.call("objects.get", json!({"id": rid})).await?;
                rec["fields"][f]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| rec["fields"][f]["id"].as_str().map(str::to_string))
                    .ok_or_else(|| {
                        Error::invalid(format!(
                            "{} has no {f}, so there is nobody to bill. Fill it in.",
                            rec["title"].as_str().unwrap_or(rid)
                        ))
                    })?
            }
        };
        let tax = self.tax()?;
        let mut lines = vec![];
        for comp_id in &rule.components {
            let comp = pb
                .business
                .pricing
                .components
                .iter()
                .find(|x| &x.id == comp_id)
                .ok_or_else(|| Error::invalid(format!("There is no price component {comp_id}.")))?;
            let price = self
                .price(&comp.price)
                .map_err(|why| Error::invalid(format!("{} cannot be billed: {why}.", comp.label)))?;
            let mut line = match comp.kind {
                PriceKind::Recurring if rule.every == Every::Month && self.by_days(comp)? => {
                    // A month the client started or left partway through, by the days the rule
                    // held, as the owner chose when installing.
                    let total = crate::show::day(&to).unwrap_or(0) - crate::show::day(&from).unwrap_or(0) + 1;
                    let n = days.len() as i64;
                    if n >= total {
                        json!({"description": comp.label, "unit_minor": minor(price, &self.currency), "qty": 1})
                    } else {
                        let part = Num(price.0 * i128::from(n) / i128::from(total.max(1)));
                        let first = days.first().and_then(|d| crate::show::date(d)).unwrap_or_default();
                        let last = days.last().and_then(|d| crate::show::date(d)).unwrap_or_default();
                        json!({"description": format!("{}, {n} of {total} days ({first} to {last})", comp.label), "unit_minor": minor(part, &self.currency), "qty": 1})
                    }
                }
                PriceKind::Fixed | PriceKind::Recurring => {
                    json!({"description": comp.label, "unit_minor": minor(price, &self.currency), "qty": 1})
                }
                PriceKind::PerUnit | PriceKind::Share => {
                    let mid = rule
                        .quantity
                        .as_ref()
                        .ok_or_else(|| Error::invalid(format!("{} needs a quantity metric.", rule.id)))?;
                    let def = pb
                        .measure
                        .metrics
                        .iter()
                        .find(|m| &m.id == mid)
                        .ok_or_else(|| Error::invalid(format!("There is no metric {mid}.")))?;
                    let mut sc = scope.clone();
                    if def.per.is_none() {
                        sc.record = None;
                    }
                    let v = metrics::scoped(self.c, pb, mid, &self.today, &sc, 0).await?;
                    let base = v.get("value").and_then(runtime::number).unwrap_or(Num::int(0));
                    if base.0 < 0 {
                        return Err(Error::invalid(format!(
                            "{} for {} is negative ({}): refunds are larger than what was counted. Nothing was drafted; agree a credit with the client.",
                            def.title,
                            crate::show::month_name(period),
                            base
                        )));
                    }
                    if base.0 == 0 {
                        continue;
                    }
                    if comp.kind == PriceKind::PerUnit {
                        let unit = comp.unit.clone().unwrap_or_else(|| "units".into());
                        if base.0 % crate::expr::SCALE == 0 {
                            json!({"description": format!("{} ({unit})", comp.label), "unit_minor": minor(price, &self.currency), "qty": base.to_i64()})
                        } else {
                            // A fraction is billed as it is, never cut to a whole number.
                            let amount = Num(base.0 * price.0 / crate::expr::SCALE);
                            let shown = crate::show::money(price, &self.currency);
                            json!({"description": format!("{}: {base} {unit} at {shown}", comp.label), "unit_minor": minor(amount, &self.currency), "qty": 1})
                        }
                    } else {
                        // A share in minor units, rounded half away from zero to the paisa.
                        let share = Num(base.0 * price.0 / crate::expr::SCALE / 100);
                        let shown = crate::show::money(base, &self.currency);
                        json!({"description": format!("{}: {price}% of {shown}", comp.label), "unit_minor": minor(share, &self.currency), "qty": 1})
                    }
                }
            };
            if let Some((_, bps)) = &tax {
                line["tax_bps"] = json!(bps);
            }
            if line["unit_minor"].as_i64().unwrap_or(0) > 0 {
                lines.push(line);
            }
        }
        if lines.is_empty() {
            return Ok(None);
        }
        let amount: i64 = lines
            .iter()
            .map(|l| l["unit_minor"].as_i64().unwrap_or(0) * l["qty"].as_i64().unwrap_or(0))
            .sum();
        let key = self.key(rule, rid, &when);
        if pb.manifest.id == "job-search-service"
            && rule.id == "service"
            && !self.c.read(|db| binding::has_issued_claim(db, self.c.workspace()?, &key))?
        {
            let price = chausar_kernel::Money { minor: amount, currency: self.currency.clone() };
            crate::job_search_fee::check_charge(self.c, rid, &customer, &price, &tax)?;
        }
        let mut notes = match rule.every {
            Every::Month => format!("{} for {}.", rule.title, crate::show::month_name(period)),
            Every::Once => format!("{}.", rule.title),
        };
        if tax.is_none() {
            notes.push_str(" No tax added.");
        }
        let mut input =
            json!({"customer": customer, "lines": lines, "currency": self.currency, "notes": notes});
        if let Some((t, _)) = &tax {
            input["tax_treatment"] = json!(t);
            if self.currency == "INR" {
                if let Some(g) = self.setting("gstin") {
                    input["seller_tax_id"] = json!(g.to_ascii_uppercase());
                }
                if let Some(code) =
                    self.answer(&self.pb.billing.service_code).and_then(|v| v.as_str().map(str::to_string))
                {
                    for l in input["lines"].as_array_mut().into_iter().flatten() {
                        l["code"] = json!(code);
                    }
                }
                if let Some(v) = self.answer(&self.pb.billing.reverse_charge) {
                    let yes = matches!(v.as_str(), Some("yes" | "true")) || v == Value::Bool(true);
                    input["reverse_charge"] = json!(yes);
                }
            }
        }
        for (k, v) in self.client_details(&customer, amount, &tax).await? {
            input[k] = v;
        }
        let due =
            self.pb.billing.due_days.as_ref().and_then(|p| self.params.get(p)).and_then(runtime::number);
        if let Some(d) = due {
            input["due_days"] = json!(d.to_i64());
        }
        Ok(Some(Planned {
            key,
            rule: rule.id.clone(),
            record: rid.to_string(),
            when,
            notes,
            amount,
            adjust_from: None,
            input,
        }))
    }

    /// How tax is added, from the owner's answers: `None` when no tax is added.
    fn tax(&self) -> Result<Option<(String, i64)>> {
        tax_terms(self.pb, &self.params)
    }

    /// Hand back a draft or recover the next step for an issued invoice.
    async fn already(&self, p: &Planned, base: Value, inv: String, terms: &str) -> Result<Value> {
        let c = self.c;
        c.call("objects.get", json!({"id": inv})).await?;
        let ws = c.workspace()?;
        let (now, progress) = c.write(|tx| {
            let recovered = binding::recover(tx, ws, &inv, p, terms)?;
            let progress = if recovered.needs_fee_review {
                Some(Progress::Review(binding::REVIEW_ISSUED_FEE.into()))
            } else if let Some(record) = &recovered.fee_record
                && recovered.invoice.state.as_deref() != Some("draft")
            {
                Some(letters::recover(c, tx, ws, &inv, record)?)
            } else {
                None
            };
            Ok((recovered.invoice, progress))
        })?;
        if now.state.as_deref() == Some("draft") {
            return Ok(merge(base, json!({"invoice": inv, "already": true})));
        }
        let number = now.fields["number"].as_str().unwrap_or_default();
        let (letter, problem) = match progress {
            None => (self.generic_letter(&p.record, number).await, None),
            Some(Progress::None) => ("none", None),
            Some(Progress::Waiting) => ("waiting", None),
            Some(Progress::Sent) => ("sent", None),
            Some(Progress::Review(why)) => {
                raise(c, json!({
                    "kind": "playbook_billing", "key": format!("invoice-letter:{inv}"), "fingerprint": why,
                    "title": "Review an issued invoice", "body": why, "severity": "high",
                    "evidence": [&p.record, &inv],
                })).await?;
                ("review", Some(why))
            }
        };
        let mut issued = merge(
            base,
            json!({"invoice": inv, "already": true, "issued": true, "number": number,
                   "issue_date": now.fields["issue_date"], "letter": letter}),
        );
        if let Some(problem) = problem {
            issued["problem"] = json!(problem);
        }
        Ok(issued)
    }

    /// Some generic playbooks send an invoice reference in a letter without attaching the PDF.
    async fn generic_letter(&self, record: &str, number: &str) -> &'static str {
        let c = self.c;
        let mut letter = "none";
        if !number.is_empty()
            && let Ok(r) = c.call("objects.get", json!({"id": record})).await
            && let Some(kind) = r["type"].as_str()
            && let Ok(page) =
                c.call("outreach.list", json!({"about": {"type": kind, "id": record}, "limit": 200})).await
        {
            for seq in page["sequences"].as_array().into_iter().flatten() {
                if !seq["subject"].as_str().unwrap_or("").contains(number) {
                    continue;
                }
                if seq["sent"].as_i64().unwrap_or(0) > 0 {
                    letter = "sent";
                    break;
                }
                if !matches!(seq["state"].as_str(), Some("stopped" | "bounced")) {
                    letter = "waiting";
                }
            }
        }
        letter
    }

    /// Claim, draft and record one bill. Returns what happened.
    async fn draft(&self, p: &Planned) -> Result<Value> {
        let c = self.c;
        let ws = c.workspace()?;
        let terms = binding::planned(&p.input)?;
        enum Claim {
            Done(String),
            Busy,
            Draft,
        }
        let claim = c.write(|tx| {
            let had: Option<(String, i64, Option<String>)> = tx.query_row(
                "SELECT invoice, claimed_at, invoice_terms FROM market_bills WHERE workspace_id=?1 AND key=?2",
                params![ws, p.key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            ).optional()?;
            if let Some(from) = p.adjust_from
                && !had.as_ref().is_some_and(|(id, _, _)| !id.is_empty())
            {
                let (original, _) = p.key.rsplit_once(":adj:").ok_or_else(binding::changed)?;
                let latest: i64 = tx.query_row(
                    "SELECT COALESCE(amount_minor,0) FROM market_bills WHERE workspace_id=?1 AND key=?2",
                    params![ws, original], |r| r.get(0),
                )?;
                if latest != from {
                    return Err(binding::changed());
                }
            }
            Ok(match had {
                Some((inv, _, _)) if !inv.is_empty() => Claim::Done(inv),
                Some((_, _, Some(saved))) if saved == terms => {
                    // The money operation can safely race or replay for the same claim.
                    Claim::Draft
                }
                Some((_, at, _)) if tx.now - at < 10 * 60_000 => Claim::Busy,
                Some((_, _, prior)) => {
                    if prior.is_none() {
                        // The old code could have committed an orphan whose fields were then edited.
                        // An empty legacy link cannot establish whether a draft already exists.
                        return Err(Error::conflict(binding::RECONCILE));
                    }
                    tx.execute(
                        "UPDATE market_bills SET claimed_at=?3, invoice_terms=?4, adjust_from=?5, amount_minor=?6, currency=?7, notes=?8
                         WHERE workspace_id=?1 AND key=?2",
                        params![ws, p.key, tx.now, terms, p.adjust_from, p.amount, self.currency, p.notes],
                    )?;
                    Claim::Draft
                }
                None => {
                    tx.execute(
                        "INSERT INTO market_bills(key, workspace_id, installation, invoice, created_at, rule, record, period, notes, amount_minor, currency, claimed_at, invoice_terms, adjust_from)
                         VALUES (?1, ?2, ?3, '', ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?4, ?11, ?12)",
                        params![p.key, ws, self.inst.id, tx.now, p.rule, p.record, p.when, p.notes, p.amount, self.currency, terms, p.adjust_from],
                    )?;
                    Claim::Draft
                }
            })
        })?;
        let base = json!({"rule": p.rule, "record": p.record, "period": p.when});
        match claim {
            Claim::Done(inv) => return self.already(p, base, inv, &terms).await,
            Claim::Busy => {
                return Ok(merge(
                    base,
                    json!({"busy": true, "note": "Another run is drafting this bill now."}),
                ));
            }
            Claim::Draft => {}
        }
        let mut input = p.input.clone();
        input["bill_key"] = json!(p.key);
        let invoice = c.call("money.invoice_create", input).await?;
        let inv = invoice["id"].as_str().ok_or_else(|| Error::internal("The draft invoice has no id."))?;
        if invoice["state"] != "draft" {
            return self.already(p, base, inv.to_string(), &terms).await;
        }
        Ok(merge(base, json!({"invoice": inv, "lines": p.input["lines"], "amount_minor": p.amount})))
    }

    /// Tell the owner about a record that could not be billed, with a way to try again.
    async fn problem(&self, rule: &str, rid: &str, period: &str, why: &str) -> Result<()> {
        let title = self
            .c
            .call("objects.get", json!({"id": rid}))
            .await
            .ok()
            .and_then(|o| o["title"].as_str().map(str::to_string))
            .unwrap_or_else(|| rid.into());
        raise(
            self.c,
            json!({
                "kind": "playbook_billing", "key": format!("bill:{}:{rule}:{rid}:{period}", self.inst.id), "fingerprint": why,
                "title": format!("{title} was not billed for {}", crate::show::month_name(period)),
                "body": format!("{why} Correct it, then bill again; everyone else was billed."),
                "severity": "high", "evidence": [rid],
                "suggestion": {"title": "Bill again", "op": "playbooks.bill", "input": {"installation": self.inst.id, "period": period, "record": rid, "rule": rule}},
            }),
        )
        .await?;
        Ok(())
    }
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Some(x), Value::Object(y)) = (a.as_object_mut(), b) {
        x.extend(y);
    }
    a
}

/// A record as it was at moment `at`, from its history: its fields (as stored) and state, or
/// `None` if it did not exist yet.
fn as_of(now: &Value, history: &[Value], at: i64) -> Option<(Map<String, Value>, Option<String>)> {
    let mut fields = now.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut state = now.get("state").and_then(Value::as_str).map(str::to_string);
    // History is newest first: undo everything after `at`.
    for h in history {
        let t = h["at"].as_i64().unwrap_or(0);
        if t <= at {
            break;
        }
        match h["kind"].as_str().unwrap_or_default() {
            "created" => return None,
            "state" => state = h["changes"]["from"].as_str().map(str::to_string),
            "updated" => {
                for (k, ch) in h["changes"].as_object().into_iter().flatten() {
                    match ch.get("from") {
                        Some(Value::Null) | None => {
                            fields.remove(k);
                        }
                        Some(v) => {
                            fields.insert(k.clone(), v.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some((fields, state))
}

/// The days of the period, in the workspace's time zone, on which the rule held at some moment,
/// oldest first. Empty when it never held.
#[allow(clippy::too_many_arguments)]
async fn held_days(
    c: &Ctx,
    pb: &Playbook,
    rule: Option<&str>,
    rid: &str,
    params: &Map<String, Value>,
    start: i64,
    end: i64,
    scope: &Scope,
    tz: chrono_tz::Tz,
) -> Result<Vec<String>> {
    let now = c.call("objects.get", json!({"id": rid})).await?;
    let history: Vec<Value> =
        c.call("objects.history", json!({"id": rid})).await?.as_array().cloned().unwrap_or_default();
    let mut moments = vec![start.max(i64::MIN + 1)];
    moments.extend(history.iter().filter_map(|h| h["at"].as_i64()).filter(|t| *t > start && *t <= end));
    moments.push(end);
    moments.sort();
    moments.dedup();
    let base = live::record(c, pb, rid, params, None).await?;
    let ty = now["type"].as_str().unwrap_or_default().to_string();
    let mut days = std::collections::BTreeSet::new();
    for (i, at) in moments.iter().enumerate() {
        let Some((fields, state)) = as_of(&now, &history, *at) else { continue };
        let holds = match rule {
            None => true,
            Some(rule) => {
                let mut ctx = base.clone();
                ctx["fields"] = live::plain(&Value::Object(fields));
                ctx["state"] = json!(state);
                runtime::decorate(pb, &ty, &mut ctx, None);
                super::rule_holds(c, pb, rule, &mut ctx, scope).await?
            }
        };
        if !holds {
            continue;
        }
        // From this moment until the next change, or this moment alone at the end.
        let until = moments.get(i + 1).map(|n| (*n - 1).max(*at)).unwrap_or(*at);
        let (a, b) = (time::day_in(tz, (*at).max(start)), time::day_in(tz, until.min(end)));
        let (Some(a), Some(b)) = (crate::show::day(&a), crate::show::day(&b)) else { continue };
        for d in a..=b {
            days.insert(crate::show::iso(d));
        }
    }
    Ok(days.into_iter().collect())
}

/// Bill one installation for one period. Records that cannot be billed are reported to the
/// owner and listed under `problems`; the rest are billed.
pub async fn bill(c: &Ctx, inst: &crate::store::Installation, pb: &Playbook, i: &BillInput) -> Result<Value> {
    let run = Run::new(c, inst, pb).await?;
    let period = i.period.clone().unwrap_or_else(|| metrics::previous_month(&run.today));
    run.month(&period)?;
    if i.adjust {
        return adjust(&run, i, &period).await;
    }
    // The owner's own details come first and are asked for once: nothing is drafted until they are
    // given, so no invoice is made without them.
    let lacks = run.business_lacks();
    if !lacks.is_empty() {
        let why = format!("Before the first bill, say {}.", lacks.join("; "));
        if !i.dry_run {
            raise(
                c,
                json!({
                    "kind": "playbook_billing", "key": format!("bill:{}:business", inst.id), "fingerprint": why,
                    "title": "Your details are needed before the first bill",
                    "body": format!("{why} They are printed on every invoice. Add them in Settings, under Workspace, then bill again."),
                    "severity": "high", "evidence": [],
                    "suggestion": {"title": "Add your business details", "op": "workspaces.list", "input": {}},
                }),
            )
            .await?;
        }
        return Ok(
            json!({"period": period, "drafts": [], "problems": [{"problem": why}], "needs": lacks, "changed_since_billed": []}),
        );
    }
    let mut out = vec![];
    let mut problems = vec![];
    for rule in pb.billing.invoices.iter().filter(|r| i.rule.as_ref().is_none_or(|x| x == &r.id)) {
        let rows = all_rows(c, json!({"type": rule.billed.object_type})).await?;
        for row in rows {
            let Some(rid) = row["id"].as_str().map(str::to_string) else { continue };
            if i.record.as_ref().is_some_and(|r| r != &rid) {
                continue;
            }
            let planned = match run.plan(rule, &rid, &period).await {
                Ok(Some(p)) => p,
                Ok(None) => continue,
                Err(e) => {
                    run.problem(&rule.id, &rid, &period, &e.message).await?;
                    problems.push(json!({"rule": rule.id, "record": rid, "problem": e.message}));
                    continue;
                }
            };
            if i.dry_run {
                out.push(json!({"rule": rule.id, "record": rid, "period": planned.when, "would_draft": planned.input}));
                continue;
            }
            match run.draft(&planned).await {
                Ok(v) => {
                    if let Some(why) = v["problem"].as_str() {
                        problems.push(
                            json!({"rule": rule.id, "record": rid, "invoice": v["invoice"], "problem": why}),
                        );
                    }
                    out.push(v);
                }
                Err(e) => {
                    run.problem(&rule.id, &rid, &period, &e.message).await?;
                    problems.push(json!({"rule": rule.id, "record": rid, "problem": e.message}));
                }
            }
        }
    }
    let changed = if i.dry_run { vec![] } else { review(&run).await? };
    // Drafts to go on with; the issued ones apart; and what a run has left to do: the drafts, then the
    // issued ones whose letter was never written.
    let (issued, drafts): (Vec<Value>, Vec<Value>) = out.into_iter().partition(|v| v["issued"] == true);
    let mut to_go_on: Vec<_> =
        drafts.iter().filter(|v| i.dry_run || v["invoice"].is_string()).cloned().collect();
    to_go_on.extend(issued.iter().filter(|v| v["letter"] == "none").cloned());
    Ok(
        json!({"period": period, "drafts": drafts, "issued": issued, "to_go_on": to_go_on, "problems": problems, "changed_since_billed": changed}),
    )
}

/// Months already billed, compared with what their records owe now. Each difference is shown to
/// the owner once, with the adjustment ready.
async fn review(run: &Run<'_>) -> Result<Vec<Value>> {
    let ws = run.c.workspace()?.to_string();
    let billed: Vec<(String, String, String, String, i64)> = run.c.read(|db| {
        let mut q = db.prepare(
            "SELECT key, rule, record, period, COALESCE(amount_minor, 0) FROM market_bills
             WHERE workspace_id=?1 AND installation=?2 AND invoice<>'' AND period<>'once' AND period<>'' AND key NOT LIKE '%:adj:%'",
        )?;
        let rows = q.query_map(params![ws, run.inst.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    })?;
    let mut out = vec![];
    for (key, rule_id, rid, period, had) in billed {
        let Some(rule) = run.pb.billing.invoices.iter().find(|r| r.id == rule_id) else { continue };
        // Only quantities can move after the fact; fixed prices are what they were.
        if rule.quantity.is_none() {
            continue;
        }
        let now = match run.plan(rule, &rid, &period).await {
            Ok(p) => p.map(|p| p.amount).unwrap_or(0),
            Err(e) => {
                run.problem(&rule.id, &rid, &period, &e.message).await?;
                continue;
            }
        };
        if now == had {
            continue;
        }
        let diff = now - had;
        let title = run
            .c
            .call("objects.get", json!({"id": rid}))
            .await
            .ok()
            .and_then(|o| o["title"].as_str().map(str::to_string))
            .unwrap_or_else(|| rid.clone());
        let money = |m: i64| {
            crate::show::money(
                Num::int(m).div_pow10(chausar_kernel::money::exponent(&run.currency)),
                &run.currency,
            )
        };
        let body = format!(
            "{}'s {} for {} was billed at {} before tax. Payments recorded or refunded since make it {}, which is {}.",
            title,
            rule.title.to_lowercase(),
            crate::show::month_name(&period),
            money(had),
            money(now),
            if diff > 0 { format!("{} more", money(diff)) } else { format!("{} less", money(-diff)) }
        );
        raise(
            run.c,
            json!({
                "kind": "playbook_billing", "key": format!("bill-changed:{key}"), "fingerprint": format!("{now}"),
                "title": format!("{title}: {} changed after it was billed", crate::show::month_name(&period)),
                "body": body, "severity": "medium", "evidence": [rid],
                "suggestion": {"title": "Bring the bill up to date", "op": "playbooks.bill", "input": {"installation": run.inst.id, "period": period, "record": rid, "rule": rule.id, "adjust": true}},
            }),
        )
        .await?;
        out.push(
            json!({"rule": rule.id, "record": rid, "period": period, "billed_minor": had, "now_minor": now}),
        );
    }
    Ok(out)
}

/// Bring one billed month up to date.
async fn adjust(run: &Run<'_>, i: &BillInput, period: &str) -> Result<Value> {
    let (Some(rid), Some(rule_id)) = (&i.record, &i.rule) else {
        return Err(Error::invalid("Say which record and which billing rule to bring up to date."));
    };
    let rule = run
        .pb
        .billing
        .invoices
        .iter()
        .find(|r| &r.id == rule_id)
        .ok_or_else(|| Error::not_found("billing rule", rule_id))?;
    let key = run.key(rule, rid, period);
    let ws = run.c.workspace()?;
    let row: Option<(String, i64)> = run.c.read(|db| {
        Ok(db
            .query_row(
                "SELECT invoice, COALESCE(amount_minor,0) FROM market_bills WHERE workspace_id=?1 AND key=?2",
                params![ws, key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    })?;
    let Some((inv, had)) = row.filter(|r| !r.0.is_empty()) else {
        return Err(Error::invalid(format!(
            "{} was not billed under {rule_id}; bill it instead.",
            crate::show::month_name(period)
        )));
    };
    let planned = run.plan(rule, rid, period).await?;
    let now = planned.as_ref().map(|p| p.amount).unwrap_or(0);
    let current = run.c.call("objects.get", json!({"id": inv})).await?;
    if let Some(p) = &planned {
        let terms = binding::planned(&p.input)?;
        run.c.write(|tx| binding::recover(tx, ws, &inv, p, &terms))?;
    }
    if now == had {
        return Ok(json!({"outcome": "unchanged", "invoice": inv}));
    }
    if current["state"] == "draft" {
        // Not issued yet: correct the draft itself.
        if let Some(p) = &planned {
            let terms = binding::planned(&p.input)?;
            run.c.write(|tx| binding::prepare_correction(tx, ws, &key, &inv, &terms))?;
            let mut upd = p.input.clone();
            upd["id"] = json!(inv);
            upd["bill_key"] = json!(key);
            upd["version"] = current["version"].clone();
            run.c.call("money.invoice_update", upd).await?;
        } else {
            let (workspace, draft) = (ws.to_string(), inv.clone());
            run.c.clone().with_write_check(move |db| binding::check_draft(db, &workspace, &draft))
                .call("money.invoice_void", json!({"id": inv, "reason": "Payments recorded since leave nothing to bill for this month."})).await?;
            run.c.write(|tx| {
                tx.execute("UPDATE market_bills SET amount_minor=0, pending_terms=NULL WHERE workspace_id=?1 AND key=?2", params![ws, key])?;
                Ok(())
            })?;
        }
        return Ok(
            json!({"outcome": "draft_corrected", "invoice": inv, "billed_minor": had, "now_minor": now}),
        );
    }
    let diff = now - had;
    if diff < 0 {
        return Err(Error::invalid(format!(
            "The invoice for {} has been issued, and the client now owes {} less. A negative invoice cannot be drafted: agree a credit or refund with the client.",
            crate::show::month_name(period),
            crate::show::money(
                Num::int(-diff).div_pow10(chausar_kernel::money::exponent(&run.currency)),
                &run.currency
            )
        )));
    }
    let n: i64 = run.c.read(|db| {
        Ok(db.query_row(
            "SELECT COUNT(*) FROM market_bills WHERE workspace_id=?1 AND substr(key,1,length(?2))=?2 AND invoice<>''",
            params![ws, format!("{key}:adj:")],
            |r| r.get(0),
        )?)
    })?;
    let notes = format!(
        "Adjustment to {} Payments recorded after it was billed.",
        planned.as_ref().map(|p| p.notes.clone()).unwrap_or_default()
    );
    let mut input = planned.as_ref().map(|p| p.input.clone()).unwrap_or_default();
    let line = &input["lines"][0];
    input["lines"] = json!([{"description": format!("Adjustment: {} for {}", rule.title, crate::show::month_name(period)), "unit_minor": diff, "qty": 1, "tax_bps": line["tax_bps"].as_i64().unwrap_or(0), "code": line["code"]}]);
    input["notes"] = json!(notes);
    let adj = Planned {
        key: format!("{key}:adj:{}", n + 1),
        rule: rule.id.clone(),
        record: rid.clone(),
        when: period.to_string(),
        notes,
        amount: diff,
        adjust_from: Some(had),
        input,
    };
    let made = run.draft(&adj).await?;
    if made["busy"] == true {
        return Ok(json!({"outcome": "busy", "adjustment": made}));
    }
    Ok(json!({"outcome": "adjustment_drafted", "adjustment": made, "billed_minor": had, "now_minor": now}))
}

/// Compare every billed month of every installation; for the daily clock.
pub async fn review_all(c: &Ctx, parsed: &super::Parsed) -> Result<Vec<Value>> {
    let mut out = vec![];
    for inst in installed(c)? {
        let Some(pb) = parsed.get(&inst) else { continue };
        let run = Run::new(c, &inst, &pb).await?;
        out.extend(review(&run).await?);
    }
    Ok(out)
}

/// What `playbooks.bill` gives back, for each installation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BillOutput {
    pub installations: Vec<Billed>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Billed {
    pub installation: String,
    #[serde(default)]
    pub period: String,
    /// Each invoice drafted: `rule`, `record` (who is billed), `period`, `invoice` (the draft's
    /// id), `lines` and `amount_minor`. A month already billed gives `already: true` instead of lines.
    #[serde(default)]
    pub drafts: Vec<Value>,
    /// Bills already issued on an earlier run, apart from the drafts: `invoice`, `number`,
    /// `issue_date` and `letter` (`none`, `waiting`, `sent` or `review`).
    #[serde(default)]
    pub issued: Vec<Value>,
    /// What a run has left to do: the drafts, then the issued bills whose letter was never written.
    /// A workflow loops over this, issues what is still a draft and writes each letter once.
    #[serde(default)]
    pub to_go_on: Vec<Value>,
    #[serde(default)]
    pub problems: Vec<Value>,
    #[serde(default)]
    pub changed_since_billed: Vec<Value>,
    /// With `adjust`: `outcome` (`unchanged`, `draft_corrected` or `adjustment_drafted`) and the
    /// amounts billed and due now.
    #[serde(flatten)]
    pub adjusted: serde_json::Map<String, Value>,
}

pub fn register(s: &mut Setup, parsed: std::sync::Arc<super::Parsed>) {
    binding::register(s);
    let p2 = parsed.clone();
    s.ops.add(
        Op::write("playbooks.bill", "Draft the month's invoices to clients")
            .describe("Draft the owner's invoices from each installed playbook's billing rules for a month that has ended (the last one unless given): prices from the owner's answers, shares and counts from metrics worked out for each client and that month. Each rule, client and month is drafted once. Nothing is issued: the owner issues each draft. With adjust, brings a month already billed up to date.")
            .timeout(300),
        move |c: Ctx, i: BillInput| {
            let parsed = parsed.clone();
            async move {
                let mut out = vec![];
                for inst in installed(&c)? {
                    if i.installation.as_ref().is_some_and(|x| x != &inst.id) {
                        continue;
                    }
                    let Some(pb) = parsed.get(&inst) else { continue };
                    let v = merge(json!({"installation": inst.id}), bill(&c, &inst, &pb, &i).await?);
                    out.push(serde_json::from_value::<Billed>(v)?);
                }
                Ok(BillOutput { installations: out })
            }
        },
    );
    s.ops.add(
        Op::write("playbooks.bill_review", "Compare billed months with payments since")
            .describe("For every month already billed by a playbook, work the bill out again and tell the owner about any month whose payments were recorded or refunded after it was billed, with the adjustment ready.")
            .timeout(300),
        move |c: Ctx, _i: Value| {
            let parsed = p2.clone();
            async move { Ok(json!({"changed": review_all(&c, &parsed).await?})) }
        },
    );
}
