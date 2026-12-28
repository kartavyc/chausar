//! What each call is about, in the owner's words, for chat steps, approvals and receipts:
//! "Look through overdue invoices", "Add up payments this month", "Open Asha Traders". Built from
//! the actual input with the type's own name, never field names or filters. Lookups that fail
//! fall back to plainer words; this never errors.

use crate::{
    money::{docs, payments},
    objects::Object,
    query::Query,
    types, util,
};
use chausar_kernel::{Ctx, Facts, Money};
use chrono::{Datelike, NaiveDate};
use futures::future::BoxFuture;
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;

/// For `Op::facts_in`: the facts for operation `name`.
pub fn of(name: &'static str) -> impl Fn(Ctx, Value) -> BoxFuture<'static, Facts> + Send + Sync + 'static {
    move |c, v| Box::pin(async move { facts(&c, name, &v) })
}

const MAX: usize = 60;

/// Cut to about 60 characters on a word, with an ellipsis.
pub fn cut(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= MAX {
        return s;
    }
    let mut out: String = s.chars().take(MAX - 1).collect();
    if let Some(i) = out.rfind(' ')
        && i > MAX / 2
    {
        out.truncate(i);
    }
    format!("{}…", out.trim_end_matches([',', ' ', ':']))
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str).filter(|x| !x.is_empty())
}

fn payment_invoices(v: &Value) -> impl Iterator<Item = &str> {
    s(v, "invoice").into_iter().chain(
        v.get("allocations").and_then(Value::as_array).into_iter().flatten().filter_map(|a| s(a, "invoice")),
    )
}

pub(crate) fn payment_step_objects(
    db: &Connection,
    ws: &str,
    payment: &Object,
    event: Option<&str>,
) -> chausar_kernel::Result<Vec<String>> {
    let mut ids: Vec<_> = payments::allocations(payment).into_iter().map(|(invoice, _)| invoice).collect();
    if event == Some("reverse") {
        ids.extend(payments::linked_statement_lines(db, ws, payment)?);
    }
    ids.sort_unstable();
    ids.dedup();
    Ok(ids)
}

pub(crate) fn refund_objects(
    payment: Option<&Object>,
    invoice: Option<&str>,
    credit_note: Option<&str>,
) -> Vec<String> {
    let invoice = invoice.map(str::to_owned).or_else(|| match payments::allocations(payment?).as_slice() {
        [(id, _)] => Some(id.clone()),
        _ => None,
    });
    invoice.into_iter().chain(credit_note.map(str::to_owned)).collect()
}

fn words(k: &str) -> String {
    k.replace('_', " ")
}
fn upper(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A workspace's view of the database, for small lookups.
struct Look<'a> {
    c: &'a Ctx,
    ws: String,
}
impl Look<'_> {
    fn db<T>(&self, f: impl FnOnce(&Connection) -> chausar_kernel::Result<T>) -> Option<T> {
        self.c.read(f).ok()
    }
    /// A type's own singular and plural, in lower case.
    fn noun(&self, ty: &str) -> (String, String) {
        self.db(|db| types::get(db, &self.ws, ty))
            .map(|t| (t.title.to_lowercase(), t.plural.to_lowercase()))
            .unwrap_or_else(|| (words(ty), format!("{} records", words(ty))))
    }
    fn object(&self, id: &str) -> Option<(String, String)> {
        self.db(|db| {
            Ok(db
                .query_row(
                    &format!(
                        "SELECT type, title FROM objects o WHERE id = ?1 AND workspace_id = ?2 AND {}",
                        crate::objects::live_sql("o")
                    ),
                    [id, &self.ws],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })
        .flatten()
    }
    /// A record by name, or "a customer" when it has none, or "a record".
    fn name(&self, id: Option<&str>) -> String {
        match id.and_then(|i| self.object(i)) {
            Some((_, title)) if !title.trim().is_empty() && !title.starts_with("Draft") => title,
            Some((ty, _)) => format!("a {}", self.noun(&ty).0),
            None => "a record".into(),
        }
    }
    /// An invoice by number, or by who it is for while it is a draft.
    fn invoice(&self, id: Option<&str>) -> String {
        let Some(id) = id else { return "an invoice".into() };
        let row: Option<(String, String)> = self
            .db(|db| {
                Ok(db
                    .query_row(
                        "SELECT title, coalesce(json_extract(fields, '$.customer'), '') FROM objects
                         WHERE id = ?1 AND workspace_id = ?2",
                        [id, &self.ws],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?)
            })
            .flatten();
        match row {
            Some((title, _)) if !title.is_empty() && !title.starts_with("Draft") => {
                format!("invoice {title}")
            }
            Some((_, who)) if !who.is_empty() => format!("the draft invoice for {}", self.name(Some(&who))),
            _ => "an invoice".into(),
        }
    }
    fn currency(&self) -> String {
        self.db(|db| Ok(chausar_kernel::base::workspace(db, &self.ws)?.currency))
            .unwrap_or_else(|| "INR".into())
    }
    fn money(&self, v: &Value, key: &str) -> Option<Money> {
        let minor = v.get(key).and_then(Value::as_i64)?;
        let cur = s(v, "currency").map(str::to_string).unwrap_or_else(|| self.currency());
        Money::new(minor, &cur).ok()
    }
    fn today(&self) -> NaiveDate {
        let tz =
            self.db(|db| Ok(chausar_kernel::base::workspace(db, &self.ws)?.timezone)).unwrap_or_default();
        let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::Asia::Kolkata);
        chrono::DateTime::from_timestamp_millis(self.c.k.now())
            .map(|t| t.with_timezone(&tz).date_naive())
            .unwrap_or_default()
    }
    fn table_title(&self, table: &str, id: Option<&str>) -> Option<String> {
        let id = id?;
        self.db(|db| {
            Ok(db
                .query_row(
                    &format!("SELECT title FROM {table} WHERE id = ?1 AND workspace_id = ?2"),
                    [id, &self.ws],
                    |r| r.get::<_, String>(0),
                )
                .optional()?)
        })
        .flatten()
    }
}

/// "this month", "last month", "from 3 Nov to 9 Dec", or nothing.
pub fn period(from: Option<&str>, to: Option<&str>, today: NaiveDate) -> String {
    let d = |x: Option<&str>| x.and_then(|x| util::parse_date(x).ok());
    let (f, t) = (d(from), d(to));
    let first = today.with_day(1).unwrap_or(today);
    let last_first = (first - chrono::Duration::days(1)).with_day(1).unwrap_or(first);
    match (f, t) {
        (None, None) => String::new(),
        (Some(f), t) if f == first && t.is_none_or(|t| t >= today) => " this month".into(),
        (Some(f), Some(t)) if f == last_first && t < first && t >= first - chrono::Duration::days(1) => {
            " last month".into()
        }
        (Some(f), Some(t)) => format!(" from {} to {}", f.format("%-d %b"), t.format("%-d %b")),
        (Some(f), None) => format!(" since {}", f.format("%-d %b")),
        (None, Some(t)) => format!(" up to {}", t.format("%-d %b")),
    }
}

/// States people would say before the noun.
fn adjective(state: &str) -> String {
    match state {
        "issued" | "part_paid" => "unpaid".into(),
        "active" => "current".into(),
        "churned" => "former".into(),
        "void" => "cancelled".into(),
        s => words(s),
    }
}

/// "Look through overdue invoices", "Add up expenses by month", "Search customers for “pune”".
pub fn query(c: &Ctx, ws: &str, v: &Value) -> String {
    let l = Look { c, ws: ws.into() };
    let Ok(q) = serde_json::from_value::<Query>(v.clone()) else { return "Find records".into() };
    let many = l.noun(&q.type_).1;
    let mut states: Vec<String> = Vec::new();
    let mut overdue = false;
    let (mut from, mut to): (Option<String>, Option<String>) = (None, None);
    let mut recent: Option<i64> = None;
    let def = l.db(|db| types::get(db, ws, &q.type_));
    for w in &q.where_ {
        let op =
            serde_json::to_value(w.op).ok().and_then(|x| x.as_str().map(str::to_string)).unwrap_or_default();
        let is_date = def
            .as_ref()
            .and_then(|d| d.field(&w.field))
            .is_some_and(|f| matches!(f.kind, types::FieldKind::Date | types::FieldKind::Datetime))
            || w.field.ends_with("_at");
        if w.field == "state" {
            match (&op[..], &w.value) {
                ("eq", Value::String(x)) => states.push(adjective(x)),
                ("in", Value::Array(xs)) => {
                    xs.iter().filter_map(Value::as_str).map(adjective).for_each(|a| {
                        if !states.contains(&a) {
                            states.push(a)
                        }
                    });
                }
                _ => {}
            }
        } else if w.field == "due_date" && op == "lt" {
            overdue = true;
        } else if is_date {
            let val = w.value.as_str().map(str::to_string);
            match &op[..] {
                "gte" | "gt" => from = val,
                "lte" | "lt" => to = val,
                "within_days" => recent = w.value.as_i64(),
                _ => {}
            }
        }
    }
    let adj = if overdue {
        "overdue ".to_string()
    } else if states.len() == 1 {
        format!("{} ", states[0])
    } else {
        String::new()
    };
    let when = match recent {
        Some(n) => format!(" from the last {n} days"),
        None => period(from.as_deref(), to.as_deref(), l.today()),
    };
    let by = q
        .group_by
        .iter()
        .map(|g| match g.bucket {
            Some(b) => {
                serde_json::to_value(b).ok().and_then(|x| x.as_str().map(str::to_string)).unwrap_or_default()
            }
            None => def
                .as_ref()
                .and_then(|d| d.field(&g.field))
                .map(|f| f.title.to_lowercase())
                .unwrap_or_else(|| if g.field == "state" { "stage".into() } else { words(&g.field) }),
        })
        .collect::<Vec<_>>();
    let by = if by.is_empty() { String::new() } else { format!(" by {}", by.join(" and ")) };
    let fns: Vec<String> = q
        .measures
        .iter()
        .filter_map(|m| serde_json::to_value(m.fn_).ok().and_then(|x| x.as_str().map(str::to_string)))
        .collect();
    let verb = if fns.iter().any(|f| f == "sum") {
        "Add up"
    } else if fns.iter().any(|f| f == "avg") {
        "Average"
    } else if !fns.is_empty() || !q.group_by.is_empty() {
        "Count"
    } else {
        "Look through"
    };
    let text = match q.search.as_deref().filter(|x| !x.trim().is_empty()) {
        Some(t) => format!("Search {adj}{many} for “{}”", t.chars().take(24).collect::<String>()),
        None => format!("{verb} {adj}{many}{when}{by}"),
    };
    cut(&text)
}

fn event(v: &Value) -> String {
    upper(&words(s(v, "event").unwrap_or("change")))
}

/// The facts for one call of a business operation.
pub fn facts(c: &Ctx, name: &str, v: &Value) -> Facts {
    let Ok(ws) = c.workspace().map(str::to_string) else {
        return Facts::default();
    };
    let l = Look { c, ws: ws.clone() };
    let id = s(v, "id");
    let mut object_id = id.map(str::to_string);
    let mut object_ids = Vec::new();
    let mut amount = None;
    let mut content = None;
    let ty = |k: &str| l.noun(s(v, k).unwrap_or("record"));
    let summary = match name {
        "objects.types" => "List the kinds of records".into(),
        "objects.type_get" => format!("Look at how {} are kept", ty("name").1),
        "objects.type_save" => format!("Change how {} are kept", ty("name").1),
        "objects.create" => {
            let (one, _) = ty("type");
            let named = s(v, "type")
                .and_then(|t| l.db(|db| types::get(db, &ws, t)))
                .and_then(|d| v.get("fields")?.get(&d.title_field)?.as_str().map(str::to_string));
            match named {
                Some(n) => format!("Add {one} {n}"),
                None => format!("Add a {one}"),
            }
        }
        "objects.update" => format!("Change {}", l.name(id)),
        "objects.get" => format!("Open {}", l.name(id)),
        "objects.link" | "objects.unlink" => {
            object_id = s(v, "from").map(str::to_string);
            let (a, b) = (l.name(s(v, "from")), l.name(s(v, "to")));
            if name == "objects.link" { format!("Link {a} to {b}") } else { format!("Unlink {a} from {b}") }
        }
        "objects.related" => format!("See what is linked to {}", l.name(id)),
        "objects.move" => format!("{} {}", event(v), l.name(id)),
        "objects.history" => format!("See the history of {}", l.name(id)),
        "objects.archive" => format!("Archive {}", l.name(id)),
        "objects.restore" => format!("Bring back {}", l.name(id)),
        "objects.merge" => {
            object_id = s(v, "into").map(str::to_string);
            format!("Merge duplicates into {}", l.name(s(v, "into")))
        }
        "objects.unmerge" => {
            object_id = s(v, "id").map(str::to_string);
            format!("Undo the merge of {}", l.name(s(v, "id")))
        }
        "objects.whose" => {
            object_id = s(v, "id").map(str::to_string);
            format!("See whose {} is", l.name(s(v, "id")))
        }
        "objects.erase_fields" => "Erase fields from records for good".into(),
        "objects.layout_propose" => "Propose how a kind of client file is read".into(),
        "objects.layout_try" => "Try a layout on a real file".into(),
        "objects.layout_confirm" => "Confirm how a kind of client file is read".into(),
        "objects.layouts" => "List how client files are read".into(),
        "objects.import_file" => "Read a client's file into proposed records".into(),
        "objects.imports" => "List client files read in".into(),
        "objects.import_lines" => "See what a client's file becomes".into(),
        "objects.import_accept" => "Accept what a client's file becomes".into(),
        "objects.import_decline" => "Decline what a client's file becomes".into(),
        "objects.query" => query(c, &ws, v),
        "objects.act" => format!("{} {}", upper(&words(s(v, "action").unwrap_or("act on"))), l.name(id)),
        "objects.project" => format!("Keep a copy of a {}", ty("type").0),
        "objects.import" if v.get("preview").and_then(Value::as_bool) == Some(true) => {
            format!("Preview importing {}", ty("type").1)
        }
        "objects.import" => format!("Import {} from a file", ty("type").1),
        "objects.export" => {
            let q = query(c, &ws, v);
            let rest = q.split_once(' ').map(|x| x.1).unwrap_or("records");
            cut(&format!("Export {}", rest.trim_start_matches("through ").trim_start_matches("up ")))
        }
        "privacy.export" => "Gather everything kept about a person".into(),
        "privacy.forget_preview" => "See what forgetting a person removes".into(),
        "privacy.forget" => {
            let who = s(v, "subject").filter(|x| x.contains('_')).map(|x| l.name(Some(x)));
            format!("Forget {} for good", who.unwrap_or_else(|| "a person".into()))
        }
        "insights.list" => "See what needs attention".into(),
        "insights.dismiss" | "insights.resolve" | "insights.act" => {
            let t = l.table_title("insights", id).unwrap_or_else(|| "a suggestion".into());
            match name {
                "insights.dismiss" => format!("Dismiss: {t}"),
                "insights.resolve" => format!("Mark handled: {t}"),
                _ => format!("Do the suggested step: {t}"),
            }
        }
        "insights.scan" => "Look for things that need attention".into(),
        "insights.raise" => format!("Point out: {}", s(v, "title").unwrap_or("something")),
        "briefings.today" => "Prepare today's briefing".into(),
        "briefings.end_of_day" => "Sum up the day".into(),
        "briefings.customer" => "Review one customer before a call".into(),
        "briefings.follow_ups" => "Review customers who need attention".into(),
        "briefings.private_follow_ups" => "List private follow-ups".into(),
        "briefings.change_follow_up" => "Change a private follow-up".into(),
        "briefings.primary" => "Check the primary agent for Home".into(),
        "briefings.primary_save" => "Choose the primary agent and daily updates".into(),
        "briefings.updates" => "Show today's updates on Home".into(),
        "briefings.update_dismiss" => "Dismiss this update on Home".into(),
        "briefings.home" => "Prepare the briefing for Home".into(),
        "briefings.settings" => "Look at when the briefing comes".into(),
        "briefings.settings_save" => "Change when the briefing comes".into(),
        "briefings.notices" => "Look for a briefing to show".into(),
        "briefings.notice_shown" => "Mark the briefing as shown".into(),
        "notices.list" => "See what the computer may tell you".into(),
        "watches.list" => "See what is watched".into(),
        "watches.save" => format!("Watch {}", s(v, "subject").map(cut).unwrap_or_else(|| "something".into())),
        "watches.pause" => "Stop watching for now".into(),
        "watches.resume" => "Watch again".into(),
        "watches.remove" => "Stop watching".into(),
        "watches.look" => "Look at a watched subject now".into(),
        "money.goal" => "Check progress to the money goal".into(),
        "money.goal_save" => {
            amount = l.money(v, "monthly_minor");
            match &amount {
                Some(m) => format!("Set the monthly goal to {}", m.display()),
                None => "Set the monthly goal".into(),
            }
        }
        "money.price" => "Work out the totals".into(),
        "money.tax_suggest" => "Work out how tax applies".into(),
        "money.gstin_check" => "Check a GSTIN".into(),
        "money.offer_save" if id.is_some() => format!("Change {}", l.name(id)),
        "money.offer_save" => format!("Prepare an offer for {}", l.name(s(v, "customer"))),
        "money.offer_send" => format!("Mark {} as sent", l.name(id)),
        "money.offer_accept" => format!("Accept {}", l.name(id)),
        "money.offer_step" | "money.order_step" | "money.recurring_step" => {
            format!("{} {}", event(v), l.name(id))
        }
        "money.payment_step" => {
            object_ids = id
                .and_then(|id| {
                    l.db(|db| {
                        let payment = docs::load_typed(db, &ws, id, "payment")?;
                        payment_step_objects(db, &ws, &payment, s(v, "event"))
                    })
                })
                .unwrap_or_default();
            format!("{} {}", event(v), l.name(id))
        }
        "money.order_create" => format!("Record an order for {}", l.name(s(v, "customer"))),
        "money.invoice_create" => {
            object_id = s(v, "customer").map(str::to_string);
            format!("Draft an invoice for {}", l.name(s(v, "customer")))
        }
        "money.invoice_update" => format!("Change {}", l.invoice(id)),
        "money.invoice_issue" => format!("Issue {}", l.invoice(id)),
        "money.invoice_void" => format!("Cancel {}", l.invoice(id)),
        "money.credit_note_issue" => {
            object_id = s(v, "invoice").map(str::to_string);
            format!("Credit {}", l.invoice(s(v, "invoice")))
        }
        "money.render" => format!("Print {}", l.invoice(id)),
        "money.recurring_save" => {
            object_id = id.or_else(|| s(v, "customer")).map(str::to_owned);
            content = serde_json::from_value::<docs::RecurringInput>(v.clone())
                .ok()
                .and_then(|i| l.db(|db| docs::recurring_fields(db, &ws, &i)))
                .map(|fields| docs::recurring_content(&fields));
            format!("Set up regular billing for {}", l.name(s(v, "customer")))
        }
        "money.recurring_run" => "Draft the recurring invoices that are due".into(),
        "money.payment_record" => {
            let mut invoices = payment_invoices(v);
            let invoice = invoices.next();
            object_ids.extend(invoices.map(str::to_owned));
            let invoice_row = invoice.and_then(|id| l.db(|db| docs::load_typed(db, &ws, id, "invoice")));
            let cur = s(v, "currency")
                .map(str::to_owned)
                .or_else(|| invoice_row.as_ref().map(docs::currency))
                .or_else(|| {
                    let id = s(v, "bank_line")?;
                    l.db(|db| crate::money::reconcile::line(db, &ws, id.trim())).map(|line| line.currency)
                })
                .unwrap_or_else(|| l.currency());
            amount = serde_json::from_value::<crate::money::payments::Amount>(v.clone())
                .ok()
                .and_then(|a| Money::new(a.get(&cur, "amount received").ok()?, &cur).ok());
            let from = invoice_row
                .as_ref()
                .and_then(|o| docs::text(&o.fields, "customer").map(str::to_owned))
                .or_else(|| s(v, "customer").map(str::to_string));
            object_id = invoice.map(str::to_string).or(from.clone());
            let what = amount.as_ref().map(|m| m.display()).unwrap_or_else(|| "a payment".into());
            match from {
                Some(f) => format!("Record {what} from {}", l.name(Some(&f))),
                None => format!("Record {what} received"),
            }
        }
        "money.refund_record" => {
            let payment_id = s(v, "payment");
            let payment = payment_id.and_then(|id| l.db(|db| docs::load_typed(db, &ws, id, "payment")));
            object_ids = refund_objects(payment.as_ref(), s(v, "invoice"), s(v, "credit_note"));
            let cur = payment.as_ref().map(payments::currency_of_payment).unwrap_or_else(|| l.currency());
            amount = serde_json::from_value::<crate::money::payments::Amount>(v.clone())
                .ok()
                .and_then(|a| Money::new(a.get(&cur, "amount refunded").ok()?, &cur).ok());
            object_id = payment_id.map(str::to_string);
            format!("Refund {}", amount.as_ref().map(|m| m.display()).unwrap_or_else(|| "a payment".into()))
        }
        "money.expense_record" => {
            amount = l.money(v, "amount_minor");
            let what = amount.as_ref().map(|m| m.display()).unwrap_or_else(|| "money".into());
            match s(v, "description") {
                Some(d) => format!("Record {what} spent on {d}"),
                None => format!("Record {what} spent"),
            }
        }
        "money.summary" => format!("Add up money{}", period(s(v, "from"), s(v, "to"), l.today())),
        "money.receivables" => "See who owes what".into(),
        "money.profit_by_customer" => {
            format!("Work out profit by customer{}", period(s(v, "from"), s(v, "to"), l.today()))
        }
        "money.customer_economics" => "Work out what customers cost to win".into(),
        "money.unit_economics" => "Work out what each sale earns".into(),
        "money.recurring_revenue" => "Add up regular income".into(),
        "money.forecast" => match v.get("months").and_then(Value::as_i64) {
            Some(n) => format!("Project income for the next {n} months"),
            None => "Project income for the coming months".into(),
        },
        "money.bank_import" if v.get("preview").and_then(Value::as_bool) == Some(true) => {
            "Preview a bank statement".into()
        }
        "money.bank_import" => "Import a bank statement".into(),
        "money.bank_lines" => "Look through bank statement lines".into(),
        "money.document_check" => "See what a document's paper still needs".into(),
        "money.document_file" => "Make a document as a file".into(),
        "money.bank_suggest" => "Suggest matches for bank lines".into(),
        "money.bank_confirm" | "money.bank_ignore" => {
            if name == "money.bank_confirm" {
                let mut invoices = payment_invoices(v);
                object_id = invoices.next().or_else(|| s(v, "line")).map(str::to_owned);
                object_ids.extend(invoices.map(str::to_owned));
            }
            let line: Option<(i64, String, String)> = s(v, "line").and_then(|id| {
                l.db(|db| {
                    Ok(db
                        .query_row(
                            "SELECT amount_minor, currency, description FROM bank_lines WHERE id = ?1 AND workspace_id = ?2",
                            [id, &ws],
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()?)
                })
                .flatten()
            });
            let what = line
                .and_then(|(n, cur, d)| {
                    let money = Money::new(n.checked_abs()?, &cur).ok()?;
                    let what = format!("{} ({d})", money.display());
                    amount = Some(money);
                    Some(what)
                })
                .unwrap_or_else(|| "a bank line".into());
            if name == "money.bank_confirm" { format!("Match {what}") } else { format!("Set aside {what}") }
        }
        _ => return Facts::default(),
    };
    Facts { summary: Some(cut(&summary)), object_id, object_ids, amount, content, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_on_a_word() {
        let long = "Record ₹12,000 spent on a very long description of hosting and other tools for the year";
        let c = cut(long);
        assert!(c.chars().count() <= MAX && c.ends_with('…'), "{c}");
        assert_eq!(cut("Open  Asha\nTraders"), "Open Asha Traders");
    }

    #[test]
    fn periods_read_naturally() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
        assert_eq!(period(Some("2026-12-01"), None, today), " this month");
        assert_eq!(period(Some("2026-12-01"), Some("2026-12-16"), today), " this month");
        assert_eq!(period(Some("2026-11-01"), Some("2026-11-30"), today), " last month");
        assert_eq!(period(Some("2026-10-03"), Some("2026-11-09"), today), " from 3 Oct to 9 Nov");
        assert_eq!(period(None, None, today), "");
    }
}
