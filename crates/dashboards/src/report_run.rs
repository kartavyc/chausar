//! A report from a finished, read-only request. The title identifies a starter,
//! never authority or evidence. Only successful calls in that same run count.
//! Never replay model arguments, copy model prose or run an arbitrary operation.
use crate::{hash, render::ReportLanguage, report_research::plain};
use chausar_business::{
    money::reports::Summary,
    util::{self, Place},
};
use chausar_kernel::{Actor, Code, Ctx, Error, Money, Op, Result, op::Registry};
use chrono::{DateTime, Datelike, NaiveDate};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum ReportTopic {
    Figures,
    Day,
    Meeting,
    Status,
    Research,
}

impl ReportTopic {
    fn title(self, lang: ReportLanguage) -> &'static str {
        match self {
            Self::Figures => lang.text("Business figures", "कारोबार के आँकड़े"),
            Self::Day => lang.text("Plan my day", "आज की योजना बनाएँ"),
            Self::Meeting => lang.text("Meeting briefing", "मुलाकात की तैयारी"),
            Self::Status => lang.text("Status update", "काम की स्थिति"),
            Self::Research => lang.text("Deep research", "गहराई से खोजबीन"),
        }
    }

    fn tools(self) -> &'static [&'static str] {
        match self {
            Self::Figures => &["money.summary"],
            Self::Day => &["objects.query", "tasks.list"],
            Self::Meeting | Self::Research => &["objects.query"],
            Self::Status => &["tasks.list"],
        }
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReportRunSource {
    run_id: String,
    conversation_id: String,
    topic: ReportTopic,
    language: ReportLanguage,
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReportRunCheck {
    source: ReportRunSource,
    revision: String,
    rows: Vec<u32>,
}

#[derive(Serialize, JsonSchema)]
struct ReportRunDraft {
    title: String,
    heading: String,
    rows: Vec<String>,
    revision: String,
    more: bool,
}

pub(crate) fn changed() -> Error {
    Error::conflict("These report sources changed or are unavailable. Start a new request to check them.")
        .data(json!({"source":"run"}))
}

fn empty() -> Error {
    Error::invalid(
        "The assistant found no usable records for this report. Check the dates and try another request.",
    )
}

pub(crate) fn register(o: &mut Registry) {
    o.add(
        Op::read("dashboards.report_from_run", "Prepare a report from chat")
            .describe(
                "Owner only. Read the dated records checked by a finished report request. Nothing is saved.",
            )
            .ui_only()
            .owner_only(),
        |c: Ctx, i: ReportRunSource| async move { prepare(&c, &i).await },
    );
}

impl ReportRunCheck {
    pub(crate) async fn verify(&self, c: &Ctx, format: &str, body: &str) -> Result<()> {
        if format != "markdown" || self.rows.is_empty() || self.rows.windows(2).any(|w| w[0] >= w[1]) {
            return Err(changed());
        }
        let draft = prepare(c, &self.source).await?;
        if draft.revision != self.revision {
            return Err(changed());
        }
        let mut prefix = draft.heading;
        for &i in &self.rows {
            prefix.push_str("\n- ");
            prefix.push_str(draft.rows.get(i as usize).ok_or_else(changed)?);
        }
        if !body.strip_prefix(&prefix).is_some_and(|tail| tail.is_empty() || tail.starts_with("\n\n")) {
            return Err(changed());
        }
        Ok(())
    }
}

async fn prepare(c: &Ctx, i: &ReportRunSource) -> Result<ReportRunDraft> {
    if !matches!(c.actor, Actor::Owner)
        || c.is_local_script()
        || c.model_request().is_some()
        || c.approval().is_some()
    {
        return Err(Error::new(Code::Denied, "Only the owner can prepare a report from chat."));
    }
    let ws = c.workspace()?;
    let local = c.clone().without_optional_fetches();
    let place = c.read(|db| util::place(db, ws))?;
    let input = json!({"id":i.run_id});
    let run = Box::pin(local.call("runs.get", input.clone())).await.map_err(|_| changed())?;
    let day = place.day(run["created_at"].as_i64().ok_or_else(changed)?);
    let title = |lang| format!("{} · {day}", i.topic.title(lang));
    if run["workspace_id"] != ws
        || run["id"] != i.run_id
        || run["conversation_id"] != i.conversation_id
        || run["kind"] != "ask"
        || run["state"] != "done"
        || run["actor"] != json!(Actor::Owner)
        || run["tools"] != json!(i.topic.tools())
        || !(run["title"] == title(ReportLanguage::En) || run["title"] == title(ReportLanguage::Hi))
        || place.day(c.k.now()) != day
    {
        return Err(changed());
    }
    let calls = Box::pin(local.call("runs.calls", input)).await.map_err(|_| changed())?;
    let calls = calls.as_array().ok_or_else(changed)?;
    let mut valid = calls.iter().filter(|call| {
        call["run_id"] == i.run_id
            && call["state"] == "done"
            && call["effect"] == "read"
            && call["name"].as_str().is_some_and(|n| i.topic.tools().contains(&n))
    });
    let mut rows = Vec::new();
    let mut more = false;
    let mut seen = HashSet::new();
    let mut proof = Vec::new();
    let lang = i.language;
    if i.topic == ReportTopic::Figures {
        let current = Box::pin(local.call("money.summary", json!({}))).await.map_err(|_| changed())?;
        let actual = valid
            .rfind(|call| call["output"]["from"] == current["from"] && call["output"]["to"] == current["to"])
            .ok_or_else(empty)?;
        if actual["output"] != current {
            return Err(changed());
        }
        rows = figures(&current, day, lang)?;
        proof.push(current);
    } else {
        // Do not trust fields from the transcript. Reopen the object by identity
        // and check the version even when the visible title stayed the same.
        for call in valid {
            let task = call["name"] == "tasks.list";
            let output = &call["output"];
            let Some(list) = (if task { output } else { &output["rows"] }).as_array() else { continue };
            more |= output["total"].as_u64().is_some_and(|n| n > list.len() as u64);
            for row in list {
                let Some(id) = row["id"].as_str() else { continue };
                if row["workspace_id"] != ws
                    || !eligible(row, task, i.topic, &place, day)
                    || !seen.insert((task, id))
                {
                    continue;
                }
                if rows.len() == 5 {
                    more = true;
                    break;
                }
                let op = if task { "tasks.get" } else { "objects.get" };
                let now = Box::pin(local.call(op, json!({"id":id}))).await.map_err(|_| changed())?;
                if now["id"] != id
                    || now["workspace_id"] != ws
                    || !eligible(&now, task, i.topic, &place, day)
                    || (if task {
                        &now != row
                    } else {
                        now["version"].as_u64().is_none()
                            || now["version"] != row["version"]
                            || now["type"] != row["type"]
                    })
                {
                    return Err(changed());
                }
                rows.push(citation(&now, task, &place, lang).ok_or_else(changed)?);
                proof.push(json!([id, now["version"], now["updated_at"]]));
            }
        }
    }
    if rows.is_empty() {
        return Err(empty());
    }
    let title = title(lang);
    let heading =
        format!("{} · {}\n\n## {}\n", title, place.tz, lang.text("From the records", "रिकॉर्ड में दर्ज जानकारी"));
    let revision = hash(&json!([ws, i, heading, rows, proof]).to_string());
    Ok(ReportRunDraft { title, heading, rows, revision, more })
}

fn eligible(row: &Value, task: bool, topic: ReportTopic, place: &Place, day: NaiveDate) -> bool {
    if task {
        return row["archived_at"].is_null()
            && row["set_aside_at"].is_null()
            && row["state"] != "cancelled"
            && (topic == ReportTopic::Status
                || (topic == ReportTopic::Day
                    && row["state"] != "done"
                    && row["due_at"].as_i64().is_some_and(|at| place.day(at) <= day)));
    }
    if row["archived"] != false || !row["merged_into"].is_null() {
        return false;
    }
    let fields = &row["fields"];
    match row["type"].as_str() {
        Some("appointment") if matches!(topic, ReportTopic::Day | ReportTopic::Meeting) => {
            let max = if topic == ReportTopic::Day { 0 } else { 7 };
            row["state"] == "scheduled"
                && fields["starts_at"]
                    .as_i64()
                    .is_some_and(|at| (0..=max).contains(&(place.day(at) - day).num_days()))
        }
        Some("commitment") if topic == ReportTopic::Day => {
            matches!(row["state"].as_str(), Some("open" | "missed"))
                && fields["due_on"]
                    .as_str()
                    .and_then(|v| v.parse::<NaiveDate>().ok())
                    .is_some_and(|due| due <= day)
        }
        Some("evidence") => topic == ReportTopic::Research,
        _ => false,
    }
}

fn citation(row: &Value, task: bool, place: &Place, lang: ReportLanguage) -> Option<String> {
    let time = |v: &Value| {
        Some(
            DateTime::from_timestamp_millis(v.as_i64()?)?
                .with_timezone(&place.tz)
                .format("%Y-%m-%d %H:%M")
                .to_string(),
        )
    };
    let name = row["title"].as_str()?.trim();
    if name.is_empty() || name.chars().count() > 500 {
        return None;
    }
    let updated = format!("{} {}", lang.text("Updated", "बदला गया"), time(&row["updated_at"])?);
    let mut parts = Vec::new();
    if task {
        let state = match row["state"].as_str()? {
            "todo" => lang.text("To do", "करना है"),
            "working" => lang.text("In progress", "काम जारी है"),
            "stuck" => lang.text("Blocked", "रुका हुआ"),
            "waiting" => lang.text("Waiting", "इंतज़ार है"),
            "done" => lang.text("Finished", "पूरा हुआ"),
            "failed" => lang.text("Failed", "असफल"),
            _ => return None,
        };
        parts.extend([lang.text("Task", "काम").to_owned(), name.into(), state.into()]);
        if let Some(due) = time(&row["due_at"]) {
            parts.push(format!("{} {due}", lang.text("Due", "तय समय")));
        }
        parts.push(updated);
    } else {
        let fields = &row["fields"];
        match row["type"].as_str()? {
            "appointment" => {
                let mut slot = time(&fields["starts_at"])?;
                if let Some(end) = time(&fields["ends_at"]) {
                    slot.push_str(&format!(" – {end}"));
                }
                parts.extend([lang.text("Booked appointment", "तय मुलाकात").to_owned(), name.into(), slot]);
            }
            "commitment" => parts.extend([
                lang.text("Promise", "वादा").to_owned(),
                name.into(),
                format!("{} {}", lang.text("Due", "तय तारीख"), fields["due_on"].as_str()?),
            ]),
            "evidence" => parts.extend([
                lang.text("Saved evidence", "सहेजा गया सबूत").to_owned(),
                name.into(),
                time(&fields["captured_at"])
                    .map_or(updated, |at| format!("{} {at}", lang.text("Captured", "दर्ज किया गया"))),
            ]),
            _ => return None,
        }
    }
    Some(plain(&parts.join(" · ")))
}

fn figures(current: &Value, day: NaiveDate, lang: ReportLanguage) -> Result<Vec<String>> {
    let s: Summary = serde_json::from_value(current.clone()).map_err(|_| changed())?;
    if s.from != day.with_day(1).ok_or_else(changed)?.to_string() || s.to != day.to_string() {
        return Err(changed());
    }
    let mut out = vec![];
    let period = format!("{} – {}", s.from, s.to);
    for (name, group, period) in [
        (lang.text("Sales invoiced before tax", "कर से पहले की बिक्री के बिल"), s.billed, &period),
        (lang.text("Payments received", "मिली रकम"), s.received, &period),
        (lang.text("Refunds", "लौटाई गई रकम"), s.refunded, &period),
        (lang.text("Expenses", "खर्च"), s.expenses, &period),
        (lang.text("Still owed across all open invoices", "सभी खुले बिलों का बकाया"), s.outstanding, &s.to),
    ] {
        let mut amounts = vec![];
        for (currency, f) in group {
            if f.ids.is_empty() || f.currency != currency || f.minor == i64::MIN {
                return Err(changed());
            }
            let mut amount = Money::new(f.minor, &currency).map_err(|_| changed())?.display();
            if matches!(currency.as_str(), "INR" | "USD" | "EUR" | "GBP") {
                amount.push(' ');
                amount.push_str(&currency);
            }
            amounts.push(format!(
                "{amount} ({} · {})",
                lang.text("Source records", "स्रोत रिकॉर्ड"),
                f.ids.len()
            ));
        }
        if !amounts.is_empty() {
            out.push(format!("{} · {period} · {name} · {}", lang.text("Money", "पैसे"), amounts.join(", ")));
        }
    }
    Ok(out)
}
