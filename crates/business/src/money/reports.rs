//! Money reports. Every figure is per currency and carries the ids of the records behind it.
//!
//! billed = issued invoices before tax by issue date; received = cleared payments (cash, tax
//! included) by received date; earned = invoices before tax by supply date, less credit notes;
//! profit = earned less expenses. A forecast is labelled a projection and lists its assumptions.

use super::buyer;
use super::docs::{billing_party, minor, text};
use super::recurring::{self, Schedule};
use crate::objects::{self, Object};
use crate::util::{self, Place};
use chausar_kernel::{Code, Ms, Result, money::div_round};

/// Rounded integer division; the inputs here never overflow.
fn dr(a: i128, b: i128) -> i64 {
    div_round(a, b).unwrap_or(0)
}
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Figure {
    pub minor: i64,
    pub currency: String,
    /// The records this figure was added up from.
    pub ids: Vec<String>,
}
/// One figure per currency, never mixed.
pub type PerCurrency = BTreeMap<String, Figure>;

fn add(map: &mut PerCurrency, cur: &str, n: i64, id: &str) {
    let f = map.entry(cur.to_string()).or_insert_with(|| Figure {
        minor: 0,
        currency: cur.to_string(),
        ids: vec![],
    });
    f.minor += n;
    if !f.ids.iter().any(|x| x == id) {
        f.ids.push(id.to_string());
    }
}
fn cur(o: &Object, k: &str) -> String {
    o.fields
        .get(k)
        .and_then(|v| v.get("currency"))
        .and_then(Value::as_str)
        .or_else(|| text(&o.fields, "currency"))
        .unwrap_or("INR")
        .to_string()
}

/// Records of a type whose date field falls in [from, to], optionally in some states.
pub fn of_type(
    c: &Connection,
    ws: &str,
    ty: &str,
    states: &[&str],
    date: Option<(&str, &str, &str)>,
) -> Result<Vec<Object>> {
    let mut sql = format!(
        "SELECT {} FROM objects WHERE workspace_id=?1 AND type=?2 AND archived_at IS NULL",
        objects::COLS
    );
    if !states.is_empty() {
        sql += &format!(
            " AND state IN ({})",
            states.iter().map(|s| format!("'{}'", s.replace('\'', ""))).collect::<Vec<_>>().join(",")
        );
    }
    let (k, from, to) = date.unwrap_or(("", "", ""));
    if !k.is_empty() {
        sql += &format!(" AND json_extract(fields, '$.{}') BETWEEN ?3 AND ?4", k.replace('\'', ""));
        let mut q = c.prepare(&sql)?;
        return Ok(q.query_map(params![ws, ty, from, to], objects::row)?.collect::<rusqlite::Result<_>>()?);
    }
    let mut q = c.prepare(&sql)?;
    Ok(q.query_map(params![ws, ty], objects::row)?.collect::<rusqlite::Result<_>>()?)
}

const LIVE_INVOICE: &[&str] = &["issued", "part_paid", "paid"];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Period {
    /// First day, `YYYY-MM-DD`. Defaults to the start of this month.
    #[serde(default)]
    pub from: Option<String>,
    /// Last day, included. Defaults to today.
    #[serde(default)]
    pub to: Option<String>,
}
pub fn period(place: &Place, now: Ms, p: &Period) -> Result<(String, String)> {
    let today = place.day(now);
    let from = match &p.from {
        Some(d) => util::parse_date(d)?,
        None => today.with_day(1).unwrap_or(today),
    };
    let to = match &p.to {
        Some(d) => util::parse_date(d)?,
        None => today,
    };
    if to < from {
        return Err(chausar_kernel::Error::invalid("The end of the period is before its start."));
    }
    Ok((util::fmt_date(from), util::fmt_date(to)))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Summary {
    pub from: String,
    pub to: String,
    pub billed: PerCurrency,
    pub credited: PerCurrency,
    pub received: PerCurrency,
    /// Tax customers deducted at source and paid for you.
    pub tds: PerCurrency,
    pub refunded: PerCurrency,
    pub earned: PerCurrency,
    pub expenses: PerCurrency,
    pub profit: PerCurrency,
    /// Still to be paid on issued invoices today, tax included.
    pub outstanding: PerCurrency,
}

pub fn summary(c: &Connection, ws: &str, now: Ms, p: &Period) -> Result<Summary> {
    let place = util::place(c, ws)?;
    let (from, to) = period(&place, now, p)?;
    let mut s = Summary { from: from.clone(), to: to.clone(), ..Default::default() };
    for i in of_type(c, ws, "invoice", LIVE_INVOICE, Some(("issue_date", &from, &to)))? {
        add(&mut s.billed, &cur(&i, "total"), minor(&i.fields, "taxable"), &i.id);
    }
    for i in of_type(c, ws, "invoice", LIVE_INVOICE, Some(("supply_date", &from, &to)))? {
        add(&mut s.earned, &cur(&i, "total"), minor(&i.fields, "taxable"), &i.id);
    }
    for n in of_type(c, ws, "credit_note", &[], Some(("issue_date", &from, &to)))? {
        let k = cur(&n, "total");
        add(&mut s.credited, &k, minor(&n.fields, "taxable"), &n.id);
        add(&mut s.earned, &k, -minor(&n.fields, "taxable"), &n.id);
    }
    for pm in of_type(c, ws, "payment", &["cleared"], Some(("received_on", &from, &to)))? {
        let k = cur(&pm, "amount");
        add(&mut s.received, &k, minor(&pm.fields, "amount"), &pm.id);
        let t = minor(&pm.fields, "tds");
        if t > 0 {
            add(&mut s.tds, &k, t, &pm.id);
        }
    }
    for r in of_type(c, ws, "refund", &[], Some(("refunded_on", &from, &to)))? {
        add(&mut s.refunded, &cur(&r, "amount"), minor(&r.fields, "amount"), &r.id);
    }
    for e in of_type(c, ws, "expense", &[], Some(("spent_on", &from, &to)))? {
        add(&mut s.expenses, &cur(&e, "amount"), minor(&e.fields, "amount"), &e.id);
    }
    for (k, f) in &s.earned {
        for id in &f.ids {
            add(&mut s.profit, k, 0, id);
        }
        s.profit.get_mut(k).expect("just added").minor += f.minor;
    }
    for (k, f) in &s.expenses {
        for id in &f.ids {
            add(&mut s.profit, k, 0, id);
        }
        s.profit.get_mut(k).expect("just added").minor -= f.minor;
    }
    for i in of_type(c, ws, "invoice", &["issued", "part_paid"], None)? {
        add(&mut s.outstanding, &cur(&i, "total"), minor(&i.fields, "balance"), &i.id);
    }
    Ok(s)
}

// ---------- receivables ----------

pub const BUCKETS: [&str; 5] = ["not_due", "1_30", "31_60", "61_90", "over_90"];

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Bucket {
    pub name: String,
    pub minor: i64,
    /// Share of the currency's total, in thousandths. Shares add up to 1000.
    pub per_mille: i64,
    pub ids: Vec<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Owed {
    pub invoice: String,
    pub number: Option<String>,
    pub customer: Option<String>,
    pub due_date: Option<String>,
    pub days_late: i64,
    pub minor: i64,
    pub currency: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Receivables {
    pub as_of: String,
    pub total: PerCurrency,
    pub buckets: BTreeMap<String, Vec<Bucket>>,
    /// Oldest first.
    pub invoices: Vec<Owed>,
}

/// Floor each share, give a non-empty bucket at least 1, and put the rest on the largest so the
/// shares add up to exactly 1000.
pub fn per_mille(amounts: &[i64]) -> Vec<i64> {
    let total: i64 = amounts.iter().sum();
    if total <= 0 {
        return vec![0; amounts.len()];
    }
    let mut out: Vec<i64> = amounts
        .iter()
        .map(|a| if *a > 0 { ((*a as i128 * 1000) / total as i128).max(1) as i64 } else { 0 })
        .collect();
    let diff = 1000 - out.iter().sum::<i64>();
    if let Some((i, _)) = amounts.iter().enumerate().max_by_key(|(_, a)| **a) {
        out[i] += diff;
    }
    out
}

pub fn receivables(c: &Connection, ws: &str, now: Ms, as_of: Option<&str>) -> Result<Receivables> {
    let place = util::place(c, ws)?;
    let day = match as_of {
        Some(d) => util::parse_date(d)?,
        None => place.day(now),
    };
    let mut owed = Vec::new();
    for i in of_type(c, ws, "invoice", &["issued", "part_paid"], None)? {
        let bal = minor(&i.fields, "balance");
        if bal <= 0 {
            continue;
        }
        let due = text(&i.fields, "due_date").map(util::parse_date).transpose()?;
        let late = due.map_or(0, |d| (day - d).num_days().max(0));
        let customer = buyer::live_party(c, ws, &i)?.map(|party| party.id);
        owed.push(Owed {
            invoice: i.id.clone(),
            number: text(&i.fields, "number").map(str::to_string),
            customer,
            due_date: due.map(util::fmt_date),
            days_late: late,
            minor: bal,
            currency: cur(&i, "total"),
        });
    }
    owed.sort_by(|a, b| b.days_late.cmp(&a.days_late).then(a.invoice.cmp(&b.invoice)));
    let mut total = PerCurrency::new();
    let mut raw: BTreeMap<String, [(i64, Vec<String>); 5]> = BTreeMap::new();
    for o in &owed {
        add(&mut total, &o.currency, o.minor, &o.invoice);
        let b = match o.days_late {
            0 => 0,
            1..=30 => 1,
            31..=60 => 2,
            61..=90 => 3,
            _ => 4,
        };
        let slot = &mut raw.entry(o.currency.clone()).or_default()[b];
        slot.0 += o.minor;
        slot.1.push(o.invoice.clone());
    }
    let buckets = raw
        .into_iter()
        .map(|(k, v)| {
            let shares = per_mille(&v.iter().map(|x| x.0).collect::<Vec<_>>());
            let list = v
                .into_iter()
                .zip(shares)
                .zip(BUCKETS)
                .map(|(((n, ids), pm), name)| Bucket { name: name.into(), minor: n, per_mille: pm, ids })
                .collect();
            (k, list)
        })
        .collect();
    Ok(Receivables { as_of: util::fmt_date(day), total, buckets, invoices: owed })
}

// ---------- profit by customer and unit economics ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    /// Customer or service id; empty when the report has no current record to link.
    pub id: String,
    pub title: String,
    pub currency: String,
    pub earned: Figure,
    pub costs: Figure,
    /// Of the costs, what agents spent.
    pub agent_costs: Figure,
    pub profit: i64,
    /// Margin in basis points of earned, when anything was earned.
    pub margin_bps: Option<i64>,
    pub orders: usize,
}

fn live_customer_title(c: &Connection, ws: &str, id: &str) -> Result<Option<String>> {
    match billing_party(c, ws, id) {
        Ok(o) => Ok(Some(o.title)),
        Err(e) if e.code == Code::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Who or what a record belongs to: `by` is `customer` or `service`.
fn owner_of(
    c: &Connection,
    ws: &str,
    o: &Object,
    by: &str,
    cache: &mut BTreeMap<String, Option<Object>>,
) -> String {
    if let Some(v) = text(&o.fields, by) {
        return v.to_string();
    }
    let mut look = |id: &str| -> Option<Object> {
        cache.entry(id.to_string()).or_insert_with(|| objects::load(c, ws, id).ok()).clone()
    };
    for via in ["order", "about", "invoice"] {
        if let Some(id) = text(&o.fields, via)
            && let Some(x) = look(id)
        {
            if x.type_ == by {
                return x.id;
            }
            if let Some(v) = text(&x.fields, by) {
                return v.to_string();
            }
            if let Some(ord) = text(&x.fields, "order").and_then(&mut look)
                && let Some(v) = text(&ord.fields, by)
            {
                return v.to_string();
            }
        }
    }
    String::new()
}

/// Earned, costs and profit grouped by customer or by service.
pub fn breakdown(c: &Connection, ws: &str, now: Ms, p: &Period, by: &str) -> Result<Vec<Line>> {
    let place = util::place(c, ws)?;
    let (from, to) = period(&place, now, p)?;
    let mut out = breakdown_totals(c, ws, &from, &to, by, true)?;
    for l in &mut out {
        l.profit = l.earned.minor - l.costs.minor;
        l.margin_bps = (l.earned.minor > 0).then(|| dr(l.profit as i128 * 10_000, l.earned.minor as i128));
    }
    out.sort_by(|a, b| b.profit.cmp(&a.profit).then(a.id.cmp(&b.id)));
    Ok(out)
}

fn breakdown_totals(
    c: &Connection,
    ws: &str,
    from: &str,
    to: &str,
    by: &str,
    show_identities: bool,
) -> Result<Vec<Line>> {
    let mut cache = BTreeMap::new();
    let mut titles: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut lines: BTreeMap<(String, String), Line> = BTreeMap::new();
    let mut entry = |o: &Object, k: &str| -> Result<(String, String)> {
        let mut key = owner_of(c, ws, o, by, &mut cache);
        let title = if !show_identities || key.is_empty() {
            None
        } else {
            match titles.get(&key) {
                Some(title) => title.clone(),
                None => {
                    let title = if by == "customer" {
                        live_customer_title(c, ws, &key)?
                    } else if objects::forgotten(c, ws, &key)? {
                        None
                    } else {
                        Some(
                            objects::load_visible(c, ws, &key)
                                .map(|o| o.title)
                                .unwrap_or_else(|_| key.clone()),
                        )
                    };
                    titles.insert(key.clone(), title.clone());
                    title
                }
            }
        };
        if show_identities && title.is_none() {
            key.clear();
        }
        let id = (key, k.to_string());
        lines.entry(id.clone()).or_insert_with(|| Line {
            id: id.0.clone(),
            title: title.unwrap_or_else(|| "Not linked".into()),
            currency: k.into(),
            earned: Figure { currency: k.into(), ..Default::default() },
            costs: Figure { currency: k.into(), ..Default::default() },
            agent_costs: Figure { currency: k.into(), ..Default::default() },
            ..Default::default()
        });
        Ok(id)
    };
    let mut ops: Vec<((String, String), &'static str, i64, String)> = Vec::new();
    for i in of_type(c, ws, "invoice", LIVE_INVOICE, Some(("supply_date", from, to)))? {
        let k = entry(&i, &cur(&i, "total"))?;
        ops.push((k, "earned", minor(&i.fields, "taxable"), i.id.clone()));
    }
    for n in of_type(c, ws, "credit_note", &[], Some(("issue_date", from, to)))? {
        let k = entry(&n, &cur(&n, "total"))?;
        ops.push((k, "earned", -minor(&n.fields, "taxable"), n.id.clone()));
    }
    for e in of_type(c, ws, "expense", &[], Some(("spent_on", from, to)))? {
        let k = entry(&e, &cur(&e, "amount"))?;
        let a = minor(&e.fields, "amount");
        ops.push((k.clone(), "costs", a, e.id.clone()));
        if text(&e.fields, "category") == Some("agents") {
            ops.push((k, "agent_costs", a, e.id.clone()));
        }
    }
    for o in of_type(c, ws, "order", &["open", "delivered", "closed"], Some(("ordered_on", from, to)))? {
        let k = entry(&o, &cur(&o, "total"))?;
        ops.push((k, "orders", 1, o.id.clone()));
    }
    for (k, what, n, id) in ops {
        let l = lines.get_mut(&k).expect("entry made above");
        let f = match what {
            "earned" => &mut l.earned,
            "costs" => &mut l.costs,
            "agent_costs" => &mut l.agent_costs,
            _ => {
                l.orders += 1;
                continue;
            }
        };
        f.minor += n;
        if !f.ids.contains(&id) {
            f.ids.push(id);
        }
    }
    Ok(lines.into_values().collect())
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct UnitEconomics {
    pub from: String,
    pub to: String,
    pub by_service: Vec<Line>,
    /// Per currency: customers who were invoiced, earned per customer, agent cost per order.
    pub per_customer: BTreeMap<String, PerUnit>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PerUnit {
    pub customers: usize,
    pub orders: usize,
    pub earned_per_customer: Option<i64>,
    pub cost_per_order: Option<i64>,
    pub agent_cost_per_order: Option<i64>,
}

pub fn unit_economics(c: &Connection, ws: &str, now: Ms, p: &Period) -> Result<UnitEconomics> {
    let place = util::place(c, ws)?;
    let (from, to) = period(&place, now, p)?;
    let by_service = breakdown(c, ws, now, p, "service")?;
    // Distinct buyer counts still include historical invoices. No buyer rows leave this report.
    let by_customer = breakdown_totals(c, ws, &from, &to, "customer", false)?;
    let mut per: BTreeMap<String, (PerUnit, i64, i64, i64)> = BTreeMap::new();
    for l in &by_customer {
        let e = per.entry(l.currency.clone()).or_default();
        if l.earned.minor > 0 && !l.id.is_empty() {
            e.0.customers += 1;
        }
        e.0.orders += l.orders;
        e.1 += l.earned.minor;
        e.2 += l.costs.minor;
        e.3 += l.agent_costs.minor;
    }
    let per_customer = per
        .into_iter()
        .map(|(k, (mut u, earned, costs, agents))| {
            let d = |n: i64, by: usize| (by > 0).then(|| dr(n as i128, by as i128));
            u.earned_per_customer = d(earned, u.customers);
            u.cost_per_order = d(costs, u.orders);
            u.agent_cost_per_order = d(agents, u.orders);
            (k, u)
        })
        .collect();
    Ok(UnitEconomics { from, to, by_service, per_customer })
}

// ---------- recurring revenue and forecast ----------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Recurring {
    /// Monthly recurring revenue before tax: a quarterly plan counts a third, a yearly one a twelfth.
    pub monthly: PerCurrency,
    pub yearly: PerCurrency,
    pub plans: usize,
}

fn monthly_of(p: &Object) -> i64 {
    let t = minor(&p.fields, "taxable");
    match text(&p.fields, "every") {
        Some("quarter") => dr(t as i128, 3),
        Some("year") => dr(t as i128, 12),
        _ => t,
    }
}

pub fn recurring(c: &Connection, ws: &str) -> Result<Recurring> {
    let plans = recurring::active_plans(c, ws)?;
    let mut monthly = PerCurrency::new();
    for p in &plans {
        add(&mut monthly, &cur(p, "total"), monthly_of(p), &p.id);
    }
    let yearly =
        monthly.iter().map(|(k, f)| (k.clone(), Figure { minor: f.minor * 12, ..f.clone() })).collect();
    Ok(Recurring { monthly, yearly, plans: plans.len() })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ForecastMonth {
    pub month: String,
    pub recurring: PerCurrency,
    pub receivables: PerCurrency,
    pub usual: PerCurrency,
    pub total: PerCurrency,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Forecast {
    /// Always true: these are projections, not promises.
    pub projection: bool,
    pub assumptions: Vec<String>,
    pub months: Vec<ForecastMonth>,
}

/// Cash expected in each coming month, before tax for plans and with tax for open invoices.
pub fn forecast(c: &Connection, ws: &str, now: Ms, months: u32) -> Result<Forecast> {
    let place = util::place(c, ws)?;
    let months = months.clamp(1, 12);
    let today = place.day(now);
    let first = today.with_day(1).unwrap_or(today);
    let starts: Vec<NaiveDate> = (0..=months as i32).map(|i| util::add_months(first, i, 1)).collect();
    let slot = |d: NaiveDate| starts.windows(2).position(|w| d >= w[0] && d < w[1]);
    let mut out: Vec<ForecastMonth> = starts[..months as usize]
        .iter()
        .map(|d| ForecastMonth {
            month: format!("{:04}-{:02}", d.year(), d.month()),
            recurring: PerCurrency::new(),
            receivables: PerCurrency::new(),
            usual: PerCurrency::new(),
            total: PerCurrency::new(),
        })
        .collect();
    for p in recurring::active_plans(c, ws)? {
        let schedule = Schedule::read(&p.fields)?;
        let mut next = schedule.next(c, ws, &p)?;
        while next < *starts.last().expect("months >= 1") && schedule.includes(next) {
            if let Some(i) = slot(next.max(first)) {
                add(&mut out[i].recurring, &cur(&p, "total"), minor(&p.fields, "taxable"), &p.id);
            }
            let Some(after) = schedule.after(next) else { break };
            next = after;
        }
    }
    for i in of_type(c, ws, "invoice", &["issued", "part_paid"], None)? {
        let due = text(&i.fields, "due_date").and_then(|d| util::parse_date(d).ok()).unwrap_or(today);
        if let Some(s) = slot(due.max(today)) {
            add(&mut out[s].receivables, &cur(&i, "total"), minor(&i.fields, "balance"), &i.id);
        }
    }
    // Usual one-off billing: the average of the last three full months, leaving out plan invoices.
    let back = (util::fmt_date(util::add_months(first, -3, 1)), util::fmt_date(first - chrono::Days::new(1)));
    let mut usual = PerCurrency::new();
    for i in of_type(c, ws, "invoice", LIVE_INVOICE, Some(("issue_date", &back.0, &back.1)))? {
        if text(&i.fields, "plan").is_none() {
            add(&mut usual, &cur(&i, "total"), minor(&i.fields, "taxable"), &i.id);
        }
    }
    for f in usual.values_mut() {
        f.minor = dr(f.minor as i128, 3);
    }
    for (n, m) in out.iter_mut().enumerate() {
        if n > 0 || today.day() == 1 {
            m.usual = usual.clone();
        }
        for src in [&m.recurring, &m.receivables, &m.usual] {
            for (k, f) in src {
                for id in &f.ids {
                    add(&mut m.total, k, 0, id);
                }
                m.total.get_mut(k).expect("added").minor += f.minor;
            }
        }
    }
    Ok(Forecast {
        projection: true,
        assumptions: vec![
            "Active recurring plans invoice on schedule and are paid in the same month.".into(),
            "Open invoices are paid on their due date; late ones are counted in the first month.".into(),
            format!(
                "Other billing matches the average of {} to {}, a third of it each month, from next month.",
                back.0, back.1
            ),
            "Nothing is counted for deals that are not yet ordered.".into(),
        ],
        months: out,
    })
}

// ---------- winning and keeping customers ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Count {
    pub n: usize,
    /// The customers counted whose records are still visible.
    pub ids: Vec<String>,
}
impl Count {
    fn include(&mut self, id: &str, visible: bool) {
        self.n += 1;
        if visible {
            self.ids.push(id.to_string());
        }
    }
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    /// Customers invoiced in the period before.
    pub before: Count,
    /// Of those, invoiced again in this one.
    pub stayed: Count,
    /// Out of 10,000: 7,500 is three in four. Left out when nobody was invoiced before.
    pub rate_bps: Option<i64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Economics {
    pub from: String,
    pub to: String,
    /// Always true: these are rough, and the notes say why.
    pub estimate: bool,
    /// Customers whose first invoice was in the period.
    pub won: Count,
    /// Customers named on their first cleared receipt in this period, before refunds.
    /// This is separate from first invoices and never changes the acquisition cost denominator.
    pub first_paid: Count,
    /// Expenses in the category `marketing` in the period.
    pub winning_spend: PerCurrency,
    /// What each customer won cost: that spend divided by the customers won, per currency.
    pub cost_per_customer: BTreeMap<String, i64>,
    pub kept: Kept,
    /// What the figures are and are not.
    pub notes: Vec<String>,
}

/// The customers behind issued invoices, with the date of each one's first and last invoice.
fn billing_days(c: &Connection, ws: &str) -> Result<BTreeMap<String, Vec<String>>> {
    let mut days: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for i in of_type(c, ws, "invoice", LIVE_INVOICE, None)? {
        let (Some(who), Some(d)) = (text(&i.fields, "customer"), text(&i.fields, "issue_date")) else {
            continue;
        };
        days.entry(who.to_string()).or_default().push(d.to_string());
    }
    Ok(days)
}

/// What winning a customer cost and how many stay. The estimate uses invoices and expenses only.
/// Marketing spend not marked as such is missed, spend and winning do not
/// always fall in the same month, and a customer who is simply between jobs counts as gone.
pub fn economics(c: &Connection, ws: &str, now: Ms, p: &Period) -> Result<Economics> {
    let place = util::place(c, ws)?;
    let (from, to) = period(&place, now, p)?;
    let (f, t) = (util::parse_date(&from)?, util::parse_date(&to)?);
    let len = (t - f).num_days() + 1;
    let before_to = f - chrono::Duration::days(1);
    let before_from = f - chrono::Duration::days(len);
    let (bf, bt) = (util::fmt_date(before_from), util::fmt_date(before_to));
    let days = billing_days(c, ws)?;
    let inside = |d: &String, a: &str, b: &str| d.as_str() >= a && d.as_str() <= b;
    let mut out = Economics { from: from.clone(), to: to.clone(), estimate: true, ..Default::default() };
    for (who, ds) in &days {
        let first = ds.iter().min().expect("at least one day");
        let visible = live_customer_title(c, ws, who)?.is_some();
        if inside(first, &from, &to) {
            out.won.include(who, visible);
        }
        if ds.iter().any(|d| inside(d, &bf, &bt)) {
            out.kept.before.include(who, visible);
            if ds.iter().any(|d| inside(d, &from, &to)) {
                out.kept.stayed.include(who, visible);
            }
        }
    }
    // Group before filtering by date. A part payment and its balance are one payer, even
    // across periods or currencies. A shared receipt without one named payer stays in cash only.
    let mut payers = c.prepare(
        "SELECT json_extract(fields,'$.customer') AS payer FROM objects
         WHERE workspace_id=?1 AND type='payment' AND state='cleared' AND archived_at IS NULL
           AND json_extract(fields,'$.amount.minor')>0 AND json_type(fields,'$.customer')='text'
         GROUP BY payer HAVING min(json_extract(fields,'$.received_on')) BETWEEN ?2 AND ?3
         ORDER BY payer",
    )?;
    for id in payers.query_map(params![ws, from, to], |row| row.get::<_, String>(0))? {
        let id = id?;
        out.first_paid.include(&id, live_customer_title(c, ws, &id)?.is_some());
    }
    out.kept.rate_bps =
        (out.kept.before.n > 0).then(|| dr(out.kept.stayed.n as i128 * 10_000, out.kept.before.n as i128));
    for e in of_type(c, ws, "expense", &[], Some(("spent_on", &from, &to)))? {
        if text(&e.fields, "category") == Some("marketing") {
            add(&mut out.winning_spend, &cur(&e, "amount"), minor(&e.fields, "amount"), &e.id);
        }
    }
    if out.won.n > 0 {
        for (k, f) in &out.winning_spend {
            out.cost_per_customer.insert(k.clone(), dr(f.minor as i128, out.won.n as i128));
        }
    }
    out.notes = vec![
        "A customer is won in the period when their first invoice was issued in it.".into(),
        "The cost of winning is what you spent in the category marketing in the period, divided by the customers won. Spend in other categories, and your own time, are not counted.".into(),
        format!("A customer stays when they were invoiced between {bf} and {bt} and are invoiced again between {from} and {to}. Someone between jobs counts as gone."),
        "These are estimates: a short period, or few customers, makes them jump about.".into(),
    ];
    Ok(out)
}
