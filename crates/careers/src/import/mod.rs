//! Bringing records over from the old service's databases.
//!
//! A check runs exactly the import, then undoes it, so what it reports is what would happen. The
//! real run goes in two steps: blocks and consent first, read back and compared, then everything
//! else in one transaction. Every row ever looked at is remembered by its own key, so running it
//! again adds nothing. While the old service is still at work its records go on changing, and what
//! matters for who may be written to is brought up to date (`catch_up`). Other changes are listed.

mod catch_up;
mod contact;
mod old;
mod ops;
mod people;
mod pool;
pub mod work;

pub use catch_up::uncounted;
pub use contact::{Options, Safety, Standing};
pub use old::{Old, OldFile, Row, Row as OldRow, path};
pub use ops::register;

use crate::db::{all, opt};
use crate::machines::ImportState;
use chausar_kernel::rusqlite::{self, Connection, Row as Line, params};
use chausar_kernel::{Error, Ms, NewEvent, Result, Tx, enum_col, json_col, new_id};
use contact::Contact;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Marks an email of ours in the old service's records, followed by its id here.
pub const OURS: &str = "chausar:";

/// What became of one old row.
pub enum Did {
    Added(String),
    /// It describes something that is already here.
    Merged(String),
    Out(String),
    /// Somebody has to decide or be asked first.
    Ask(String),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct TableReport {
    /// Database and table, such as `case.members`.
    pub table: String,
    pub rows: u64,
    /// Fingerprint of every row in the old table.
    pub checksum: String,
    pub added: u64,
    pub merged: u64,
    pub left_out: u64,
    pub ask_first: u64,
    /// Looked at by an earlier import, so nothing was done.
    pub already: u64,
    /// Looked at earlier and different now, so what it became here was brought up to date.
    #[serde(default)]
    pub updated: u64,
    /// Looked at earlier and different now. Nothing was overwritten.
    pub changed: u64,
    pub changed_keys: Vec<String>,
    /// Why rows were left out or held, and how many each.
    pub reasons: BTreeMap<String, u64>,
    /// Every row is accounted for, and the record kept of them has the same fingerprint.
    pub matches: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Report {
    pub tables: Vec<TableReport>,
    /// Tables and columns this importer does not know. Nothing in them was read.
    pub unknown: Vec<String>,
    /// People who need a decision or a fresh yes first: reference and why.
    pub ask_first: Vec<(String, String)>,
    pub safety: Safety,
    /// Things worth knowing, counted.
    pub notes: BTreeMap<String, u64>,
    pub new_rows: u64,
}

pub struct Run<'a> {
    pub tx: &'a Tx<'a>,
    pub ws: &'a str,
    pub opt: &'a Options,
    pub contact: &'a Contact,
    /// Old draft id to whether it left with a receipt.
    pub receipts: HashMap<String, bool>,
    /// Old draft id to old target id.
    pub draft_target: HashMap<String, String>,
    pub last_tap: HashMap<(String, String), String>,
    pub page_items: HashMap<(String, String), serde_json::Value>,
    /// Drafts that may have left without anybody hearing.
    pub unsure: HashSet<String>,
    /// Old targets that are new or different this time.
    moved: HashSet<String>,
    import: &'a str,
    /// Why the table being read now stays behind.
    staying: &'static str,
    report: Report,
}
type Handler = fn(&mut Run, &Row) -> Result<Did>;
/// For a row that became something here before: the row, and what it became.
type Again = fn(&mut Run, &Row, &str) -> Result<Did>;
/// What is remembered of a row: its fingerprint, how it was answered, and what it became.
struct Kept {
    sum: String,
    outcome: String,
    reason: Option<String>,
    id: Option<String>,
}

impl Run<'_> {
    pub fn note(&mut self, what: &str) {
        *self.report.notes.entry(what.into()).or_default() += 1;
    }
    /// What an old row became here.
    pub fn id(&self, source: &str, key: &str) -> Result<Option<String>> {
        Ok(opt(
            self.tx,
            "SELECT entity_id FROM careers_import_rows WHERE workspace_id=? AND source=? AND key=?",
            [self.ws, source, key],
            |r| r.get::<_, Option<String>>(0),
        )?
        .flatten())
    }
    /// The candidate an old reference became, if they were brought over.
    ///
    /// Somebody forgotten here since stays forgotten, however often the old records are read.
    pub fn candidate(&self, who: &str) -> Result<Option<String>> {
        let Some(id) = self.id("case.members", who)? else { return Ok(None) };
        let live = "SELECT 1 FROM careers_candidates WHERE id=? AND name!='Erased'";
        Ok(opt(self.tx, live, [&id], |_| Ok(()))?.map(|()| id))
    }
    pub fn not_here(&self, who: &str) -> Did {
        match self.contact.of(who) {
            Standing::AskFirst(_) => Did::Ask("the person it is about has to be asked first".into()),
            _ => Did::Out("the person it is about was not brought in".into()),
        }
    }
    fn each(&mut self, source: &'static str, rows: Vec<Row>, f: Handler) -> Result<()> {
        self.each_again(source, rows, f, None)
    }
    fn each_again(
        &mut self,
        source: &'static str,
        rows: Vec<Row>,
        f: Handler,
        again: Option<Again>,
    ) -> Result<()> {
        let mut t = TableReport {
            table: source.into(),
            rows: rows.len() as u64,
            checksum: total(rows.iter().map(|r| r.sum.as_str())),
            ..TableReport::default()
        };
        let kept = |tx: &Tx, ws: &str| -> Result<HashMap<String, Kept>> {
            Ok(all(
                tx,
                "SELECT key, checksum, outcome, reason, entity_id FROM careers_import_rows WHERE workspace_id=? AND source=?",
                [ws, source],
                |r| Ok((r.get(0)?, Kept { sum: r.get(1)?, outcome: r.get(2)?, reason: r.get(3)?, id: r.get(4)? })),
            )?
            .into_iter()
            .collect())
        };
        let before = kept(self.tx, self.ws)?;
        for o in &rows {
            let was = before.get(&o.key);
            let same = was.is_some_and(|k| k.sum == o.sum);
            let did = match (was.and_then(|k| k.id.as_deref()), again) {
                (Some(_), _) if same => {
                    t.already += 1;
                    continue;
                }
                (Some(_), None) => {
                    t.changed += 1;
                    if t.changed_keys.len() < 50 {
                        t.changed_keys.push(o.key.clone());
                    }
                    continue;
                }
                (Some(id), Some(g)) => g(self, o, id),
                // New, or nothing came of it last time. The email may have gone out since, or the
                // person it is about may have come over.
                (None, _) => f(self, o),
            }
            .map_err(|e| {
                Error::new(e.code, format!("The import stopped at {source} row {}. {}", o.key, e.message))
                    .recovery("Nothing from this table or the ones after it was kept.")
                    .detail(e.detail.unwrap_or_default())
            })?;
            let (outcome, why, id) = match did {
                Did::Added(id) => ("added", None, Some(id)),
                Did::Merged(id) => ("merged", None, Some(id)),
                Did::Out(why) => ("left_out", Some(why), None),
                Did::Ask(why) => ("ask_first", Some(why), None),
            };
            if outcome == "ask_first" && source == "case.members" {
                self.report.ask_first.push((o.key.clone(), why.clone().unwrap_or_default()));
            }
            if same && was.is_some_and(|k| k.outcome == outcome && k.reason == why) {
                t.already += 1;
                continue;
            }
            if was.is_some() {
                t.updated += 1;
            } else {
                *match outcome {
                    "added" => &mut t.added,
                    "merged" => &mut t.merged,
                    "left_out" => &mut t.left_out,
                    _ => &mut t.ask_first,
                } += 1;
                if let Some(w) = &why {
                    *t.reasons.entry(w.clone()).or_default() += 1;
                }
                self.report.new_rows += 1;
            }
            if source == "case.targets" {
                self.moved.insert(o.key.clone());
            }
            self.tx.execute(
                "INSERT INTO careers_import_rows(workspace_id,source,key,checksum,outcome,reason,entity_id,import_id,at) VALUES(?,?,?,?,?,?,?,?,?) ON CONFLICT DO UPDATE SET checksum=excluded.checksum, outcome=excluded.outcome, reason=excluded.reason, entity_id=excluded.entity_id, import_id=excluded.import_id, at=excluded.at",
                params![self.ws, source, o.key, o.sum, outcome, why, id, self.import, self.tx.now],
            )?;
        }
        // Read the record back rather than trust the counting above.
        let after = kept(self.tx, self.ws)?;
        let differ = rows.iter().filter(|o| after.get(&o.key).is_none_or(|k| k.sum != o.sum)).count() as u64;
        t.matches = t.rows
            == t.added + t.merged + t.left_out + t.ask_first + t.already + t.updated + t.changed
            && rows.iter().all(|o| after.contains_key(&o.key))
            && differ == t.changed;
        self.report.tables.push(t);
        Ok(())
    }
}
fn total<'x>(sums: impl Iterator<Item = &'x str>) -> String {
    let mut s: Vec<&str> = sums.collect();
    s.sort_unstable();
    crate::text::sha(&s.join("\n"))
}

/// Tables that stay behind whole, and why. The last four are never carried without a new yes.
#[rustfmt::skip]
const STAY: &[(&str, &str)] = &[
    ("resources.links", "looked up again when needed"),
    ("signups.outbox", "a message that was not sent is never carried over"),
    ("signups.status_log", "history of the old list"),
    ("case.digest", "put together again from what is due here"),
    ("case.runs", "a log of the old engine"),
    ("case.meta", "settings of the old engine"),
    ("outbox.events", "a log of the old engine"),
    ("outbox.seen_inbox", "a log of the old engine"),
    ("pages.versions", "pages are made again from the records"),
    ("pages.pages", "old links stop working, and a new one is made"),
    ("jobs.dossiers", "each fact needs its own source here, so it is read again"),
    ("jobs.sweep_runs", "a log of the old engine"),
    ("jobs.plans", "worked out again here"),
    ("wa.queue", "a message that was not sent is never carried over"),
    ("wa.approval_requests", "approvals do not carry over"),
    ("wa.inbox", "conversations stay in the old service"),
    ("wa.messages", "conversations stay in the old service"),
    ("wa.media", "files and recordings need a new yes"),
    ("pages.gmail", "access to their mailbox does not carry over, so they connect it again after a new notice"),
    ("resources.lookups", "bought details about other people stay behind"),
    ("jobs.role_contacts", "bought details about other people stay behind"),
];

/// Everything after the blocks and consent, in one go.
pub fn bring(tx: &Tx, ws: &str, import: &str, old: &Old, opt: &Options, contact: &Contact) -> Result<Report> {
    let mut targets = old.rows("case.targets")?;
    let mut drafts = old.rows("outbox.drafts")?;
    let mut last_tap = HashMap::new();
    let actions = old.rows("pages.actions")?;
    for a in actions
        .iter()
        .filter(|a| matches!(a.say("action").as_str(), "interested" | "not_interested" | "undo"))
    {
        last_tap.insert((a.say("ref"), a.say("item")), a.key.clone());
    }
    let mut r = Run {
        tx,
        ws,
        opt,
        contact,
        receipts: drafts
            .iter()
            .filter(|d| d.say("status") == "sent")
            .map(|d| (d.key.clone(), d.text("gmail_id").is_some()))
            .collect(),
        draft_target: targets.iter().filter_map(|t| Some((t.text("draft_id")?, t.key.clone()))).collect(),
        last_tap,
        page_items: work::items(&old.rows("pages.versions")?),
        unsure: work::unsure(old, &opt.found_sent)?,
        moved: HashSet::new(),
        import,
        staying: "",
        report: Report { unknown: old.unknown.clone(), ..Report::default() },
    };
    people::stop_again(&mut r)?;
    r.each("resources.do_not_contact", old.rows("resources.do_not_contact")?, |_, o| {
        Ok(Did::Added(o.key.clone()))
    })?;
    r.each("wa.contacts", old.rows("wa.contacts")?, people::contact)?;
    r.each("signups.consents", old.rows("signups.consents")?, people::consent)?;
    r.each("case.tombstones", old.rows("case.tombstones")?, people::tombstone)?;

    r.each("jobs.companies", old.rows("jobs.companies")?, pool::company)?;
    r.each("jobs.company_stats", old.rows("jobs.company_stats")?, pool::stats)?;
    r.each("jobs.signals", old.rows("jobs.signals")?, pool::signal)?;
    r.each("jobs.roles", old.rows("jobs.roles")?, pool::role)?;
    r.each("jobs.spend", old.rows("jobs.spend")?, pool::spend)?;

    let (members, senders) = (old.rows("case.members")?, old.rows("outbox.members")?);
    r.each_again("case.members", members.clone(), people::member, Some(catch_up::member))?;
    catch_up::hold_back(&mut r)?;
    people::employers(&mut r, &members, &senders)?;
    r.each("outbox.members", senders, people::sender)?;
    r.each("signups.signups", old.rows("signups.signups")?, people::signup)?;
    catch_up::taken_on(&mut r)?;
    r.each("signups.submissions", old.rows("signups.submissions")?, people::submission)?;
    r.each("case.stage_events", old.rows("case.stage_events")?, people::stage_event)?;
    r.each_again("case.flags", old.rows("case.flags")?, people::flag, Some(catch_up::flag))?;

    targets.sort_by_key(work::furthest);
    r.each_again("case.targets", targets.clone(), work::target, Some(|_, _, id| Ok(Did::Merged(id.into()))))?;
    catch_up::roles(&mut r, &targets)?;
    r.each("case.matches", old.rows("case.matches")?, work::grade)?;
    r.each("case.watch", old.rows("case.watch")?, work::watch)?;
    r.each("case.claims", old.rows("case.claims")?, work::claim)?;
    drafts.sort_by_key(|d| d.at("sent_at").unwrap_or(Ms::MAX));
    r.each_again("outbox.drafts", drafts, work::draft, Some(catch_up::draft))?;
    r.each("outbox.replies", old.rows("outbox.replies")?, work::reply)?;
    r.each("pages.actions", actions, work::page_answer)?;
    r.each("case.costs", old.rows("case.costs")?, work::cost)?;
    r.each("case.tasks", old.rows("case.tasks")?, work::task)?;
    r.each("case.policy", old.rows("case.policy")?, work::policy)?;

    for (source, why) in STAY.iter().filter(|s| old.has(s.0)) {
        r.staying = why;
        r.each(source, old.rows(source)?, |r, _| Ok(Did::Out(r.staying.into())))?;
    }
    if r.report.tables.iter().any(|t| !t.matches) {
        return Err(Error::internal("the counts after the import do not match the old tables"));
    }
    Ok(r.report)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Import {
    pub id: String,
    pub state: ImportState,
    pub folder: String,
    /// The copies that were read, with their fingerprints.
    pub files: Vec<OldFile>,
    pub options: Options,
    pub report: Option<Report>,
    /// Why it stopped, if it did.
    pub problem: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn line(r: &Line) -> rusqlite::Result<Import> {
    Ok(Import {
        id: r.get("id")?,
        state: enum_col(r, "state")?,
        folder: r.get("folder")?,
        files: json_col(r, "files")?,
        options: json_col(r, "options")?,
        report: r.get::<_, Option<String>>("report")?.and_then(|s| serde_json::from_str(&s).ok()),
        problem: r.get("problem")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Import> {
    opt(c, "SELECT * FROM careers_imports WHERE workspace_id=? AND id=?", [ws, id], line)?
        .ok_or_else(|| Error::not_found("import", id))
}
fn record(tx: &Tx, ws: &str, folder: &str, old: &Old, opt: &Options, report: &Report) -> Result<Import> {
    let id = new_id("imp");
    tx.execute(
        "INSERT INTO careers_imports(id,workspace_id,state,folder,files,options,report,created_at,updated_at) VALUES(?,?,'checked',?,?,?,?,?,?)",
        params![id, ws, folder, serde_json::to_string(&old.files)?, serde_json::to_string(opt)?, serde_json::to_string(report)?, tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "careers_imports", "created", &id, json!({})))?;
    get(tx, ws, &id)
}
