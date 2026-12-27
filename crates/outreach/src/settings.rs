//! What the owner decides: limits, timing, purposes and domains to leave alone.

use crate::{About, address};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Error, NewEvent, Result, Tx};
use chrono::NaiveDate;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "OutreachSettings")]
pub struct Settings {
    /// Messages a day in all. Absent means no limit.
    pub daily: Option<u32>,
    /// Messages a day to one domain. Absent means no limit.
    pub domain_daily: Option<u32>,
    /// Messages a day to one person. Absent means no limit.
    pub recipient_daily: Option<u32>,
    /// Days to leave between sequence messages to one person, whatever they are about.
    pub gap_days: u32,
    /// Minutes between approving a step and the earliest it can leave.
    pub undo_minutes: u32,
    /// How long one approved step stays approved after it is due.
    pub approval_hours: u32,
    /// How long a whole approved sequence stays approved.
    pub sequence_approval_days: u32,
    /// Share of recent messages that may bounce before sending stops, in percent.
    pub bounce_percent: u32,
    /// Local time, such as `22:00`. Between these, nothing unasked goes to a phone.
    pub quiet_from: String,
    pub quiet_to: String,
    /// Working days, 1 is Monday.
    pub working_days: Vec<u8>,
    /// Days off, such as `2026-12-25`.
    pub holidays: Vec<String>,
    /// Move a message due on a day off to the next working day.
    pub skip_days_off: bool,
    /// Only links to these domains may be sent. Absent means any link.
    pub link_domains: Option<Vec<String>>,
    /// Your own addresses, so nobody is sent outreach from themselves.
    pub own_addresses: Vec<String>,
    /// Country calling code to assume for phone numbers written without one, such as `91`.
    pub calling_code: Option<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Settings {
            daily: None,
            domain_daily: None,
            recipient_daily: None,
            gap_days: 1,
            undo_minutes: 10,
            approval_hours: 72,
            sequence_approval_days: 30,
            bounce_percent: 3,
            quiet_from: "22:00".into(),
            quiet_to: "08:00".into(),
            working_days: vec![1, 2, 3, 4, 5],
            holidays: vec![],
            skip_days_off: true,
            link_domains: None,
            own_addresses: vec![],
            calling_code: None,
        }
    }
}

pub fn minute_of_day(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

impl Settings {
    fn checked(mut self) -> Result<Settings> {
        let no = |m: &str| Err(Error::invalid(m));
        if minute_of_day(&self.quiet_from).is_none() || minute_of_day(&self.quiet_to).is_none() {
            return no("Write quiet hours as a time, such as 22:00.");
        }
        if self.working_days.is_empty() || self.working_days.iter().any(|d| !(1..=7).contains(d)) {
            return no("Choose at least one working day, from 1 for Monday to 7 for Sunday.");
        }
        if self.holidays.iter().any(|h| h.parse::<NaiveDate>().is_err()) {
            return no("Write days off as a date, such as 2026-12-25.");
        }
        if !(1..=20).contains(&self.bounce_percent) {
            return no("The bounce limit has to be between 1 and 20 percent.").map_err(|e: Error| {
                e.recovery(
                    "It protects your address from being treated as spam, so it cannot be switched off.",
                )
            });
        }
        if !(1..=90).contains(&self.gap_days) {
            return no("Leave between 1 and 90 days between messages to one person.");
        }
        if self.undo_minutes > 24 * 60
            || !(1..=24 * 30).contains(&self.approval_hours)
            || !(1..=365).contains(&self.sequence_approval_days)
        {
            return no(
                "An approval can wait up to a day to leave, and last up to 30 days for one message or a year for a sequence.",
            );
        }
        self.working_days.sort_unstable();
        self.working_days.dedup();
        self.calling_code = self
            .calling_code
            .map(|c| c.chars().filter(char::is_ascii_digit).collect::<String>())
            .filter(|c| !c.is_empty());
        if self.calling_code.as_ref().is_some_and(|c| c.len() > 3) {
            return no("A country calling code has one to three digits, such as 44.");
        }
        self.link_domains = self
            .link_domains
            .map(|l| l.iter().map(|d| address::domain(d.trim_start_matches('@'))).collect())
            .transpose()?;
        for a in &self.own_addresses {
            address::Address::parse_in(a, None, self.calling_code.as_deref())?;
        }
        Ok(self)
    }
}

/// The calling code to read a number typed without one: the owner's own setting if there is one,
/// else the workspace's country (its `country` setting, or its time zone). `None` when neither says.
pub fn code(c: &Connection, ws: &str) -> Result<Option<String>> {
    if let Some(own) = load(c, ws)?.calling_code {
        return Ok(Some(own));
    }
    Ok(address::calling_code_of(c, ws)?.map(str::to_string))
}

pub fn load(c: &Connection, ws: &str) -> Result<Settings> {
    let raw: Option<String> = c
        .prepare_cached("SELECT body FROM outreach_settings WHERE workspace_id=?")?
        .query_row([ws], |r| r.get(0))
        .optional()?;
    Ok(raw.map(|r| serde_json::from_str(&r)).transpose()?.unwrap_or_default())
}

/// Changes to the settings. What is left out stays as it is; to take a limit away, name it in `clear`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct LimitsSave {
    pub daily: Option<u32>,
    pub domain_daily: Option<u32>,
    pub recipient_daily: Option<u32>,
    pub gap_days: Option<u32>,
    pub undo_minutes: Option<u32>,
    pub approval_hours: Option<u32>,
    pub sequence_approval_days: Option<u32>,
    pub bounce_percent: Option<u32>,
    pub quiet_from: Option<String>,
    pub quiet_to: Option<String>,
    pub working_days: Option<Vec<u8>>,
    pub holidays: Option<Vec<String>>,
    pub skip_days_off: Option<bool>,
    pub link_domains: Option<Vec<String>>,
    pub own_addresses: Option<Vec<String>>,
    pub calling_code: Option<String>,
    /// Settings to return to their default, such as `daily` for no daily limit.
    pub clear: Vec<String>,
}

/// The settings as they would be once these changes are made, checked; nothing is written. The
/// question and the save work this out the same way.
pub fn merged(c: &Connection, ws: &str, i: &LimitsSave) -> Result<Settings> {
    let mut now = serde_json::to_value(load(c, ws)?)?;
    let usual = serde_json::to_value(Settings::default())?;
    for (k, v) in serde_json::to_value(i)?.as_object().into_iter().flatten() {
        if k != "clear" && !v.is_null() {
            now[k] = v.clone();
        }
    }
    for k in &i.clear {
        match usual.get(k) {
            Some(v) => now[k] = v.clone(),
            None => return Err(Error::invalid(format!("There is no setting called \"{k}\"."))),
        }
    }
    serde_json::from_value::<Settings>(now)?.checked()
}

pub fn save(tx: &Tx, ws: &str, i: &LimitsSave) -> Result<Settings> {
    let s = merged(tx, ws, i)?;
    tx.execute(
        "INSERT INTO outreach_settings(workspace_id,body,updated_by,updated_at) VALUES(?,?,?,?) ON CONFLICT(workspace_id) DO UPDATE SET body=excluded.body, updated_by=excluded.updated_by, updated_at=excluded.updated_at",
        params![ws, serde_json::to_string(&s)?, tx.actor(), tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "outreach", "limits", ws, json!({})))?;
    Ok(s)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NeedsConsent {
    Always,
    /// On phone numbers and chats, not by email.
    ExceptEmail,
    Never,
}

/// What a message is for decides which rules it meets. Add your own with `outreach.purpose_save`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "MessagePurpose")]
pub struct Purpose {
    pub name: String,
    pub title: String,
    pub consent: NeedsConsent,
    /// They have no business with us yet: sales, partnership, promotion. One first message per
    /// person about the same thing, ever. Otherwise it belongs to something that already exists
    /// between us, which has to be named (`basis`).
    pub unasked: bool,
    /// We choose the moment, so quiet hours apply. Off for news they are waiting for.
    #[serde(default = "yes")]
    pub our_timing: bool,
    /// Refuse until someone has said which domains this customer wants left alone.
    #[serde(default)]
    pub needs_exclusions: bool,
}

fn yes() -> bool {
    true
}

pub fn built_in() -> Vec<Purpose> {
    let p = |name: &str, title: &str, consent, unasked, our_timing| Purpose {
        name: name.into(),
        title: title.into(),
        consent,
        unasked,
        our_timing,
        needs_exclusions: false,
    };
    use NeedsConsent::{Always, ExceptEmail, Never};
    vec![
        p("reply", "Answering them", Never, false, false),
        p("follow_up", "Following up on a conversation", Never, false, true),
        p("service", "Something they asked for or bought", Never, false, false),
        p("payment_reminder", "Reminding them of a payment", Never, false, true),
        p("delivery", "News about a delivery", Never, false, false),
        p("appointment", "An appointment they have", Never, false, true),
        p("support", "Helping with a problem they reported", Never, false, false),
        p("direct", "A message with no stated purpose", ExceptEmail, true, true),
        p("outreach", "A first message to someone new", ExceptEmail, true, true),
        p("sales", "Selling to someone new", ExceptEmail, true, true),
        p("partnership", "Proposing to work together", ExceptEmail, true, true),
        p("marketing", "Offers and promotion", Always, true, true),
        p("newsletter", "A newsletter", Always, true, true),
    ]
}
pub fn purposes(c: &Connection, ws: &str) -> Result<Vec<Purpose>> {
    let mut out = built_in();
    let mut q = c.prepare_cached("SELECT body FROM outreach_purposes WHERE workspace_id=? ORDER BY name")?;
    for raw in q.query_map([ws], |r| r.get::<_, String>(0))? {
        let p: Purpose = serde_json::from_str(&raw?)?;
        match out.iter_mut().find(|b| b.name == p.name) {
            Some(b) => *b = p,
            None => out.push(p),
        }
    }
    Ok(out)
}
/// A purpose nobody has described counts as unasked and needs agreement.
pub fn purpose(c: &Connection, ws: &str, name: &str) -> Result<Purpose> {
    Ok(purposes(c, ws)?.into_iter().find(|p| p.name == name).unwrap_or_else(|| Purpose {
        name: name.into(),
        title: name.replace('_', " "),
        consent: NeedsConsent::Always,
        unasked: true,
        our_timing: true,
        needs_exclusions: false,
    }))
}
pub fn purpose_save(tx: &Tx, ws: &str, mut p: Purpose, origin: &str) -> Result<Purpose> {
    p.name = crate::consent::purpose_name(&p.name)?;
    if p.name == crate::consent::ANY || p.name == crate::consent::MESSAGES {
        return Err(Error::invalid("That name is taken. Choose another."));
    }
    if p.title.trim().is_empty() {
        return Err(Error::invalid("Give the purpose a name people will read."));
    }
    tx.execute(
        "INSERT INTO outreach_purposes(workspace_id,name,body,origin,updated_at) VALUES(?,?,?,?,?) ON CONFLICT(workspace_id,name) DO UPDATE SET body=excluded.body, origin=excluded.origin, updated_at=excluded.updated_at",
        params![ws, p.name, serde_json::to_string(&p)?, origin, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "outreach", "purposes", &p.name, json!({})))?;
    Ok(p)
}

/// Domains one customer wants left alone: their employer, their own clients, an old supplier.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Exclusions {
    pub about: About,
    /// With their subdomains. An empty list records that they were asked and named none.
    pub domains: Vec<String>,
}
pub fn exclusions(c: &Connection, ws: &str, about: &About) -> Result<Option<Vec<String>>> {
    let raw: Option<String> = c
        .prepare_cached(
            "SELECT domains FROM outreach_exclusions WHERE workspace_id=? AND about_type=? AND about_id=?",
        )?
        .query_row(params![ws, about.kind, about.id], |r| r.get(0))
        .optional()?;
    Ok(raw.map(|r| serde_json::from_str(&r)).transpose()?)
}
pub fn exclusions_save(tx: &Tx, ws: &str, i: &Exclusions) -> Result<Exclusions> {
    let mut domains = i
        .domains
        .iter()
        .map(|d| address::domain(d.trim().trim_start_matches('@')))
        .collect::<Result<Vec<_>>>()?;
    domains.sort();
    domains.dedup();
    let body: Value = json!(domains);
    tx.execute(
        "INSERT INTO outreach_exclusions(workspace_id,about_type,about_id,domains,updated_by,updated_at) VALUES(?,?,?,?,?,?) ON CONFLICT(workspace_id,about_type,about_id) DO UPDATE SET domains=excluded.domains, updated_by=excluded.updated_by, updated_at=excluded.updated_at",
        params![ws, i.about.kind, i.about.id, body.to_string(), tx.actor(), tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "outreach", "exclusions", &i.about.id, json!({})))?;
    Ok(Exclusions { about: i.about.clone(), domains })
}
