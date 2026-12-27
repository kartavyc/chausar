//! Reading the old service's databases. They are copies, opened so that nothing can be written to
//! them, and checked against the layout this importer was written for before a row is believed.

use crate::{text, time};
use chausar_kernel::rusqlite::{Connection, OpenFlags, types::ValueRef};
use chausar_kernel::{Code, Error, Ms, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// Tables whose key is somebody's number or address.
const BY_ADDRESS: [&str; 2] = ["wa.contacts", "resources.do_not_contact"];

/// Database, table, the columns that identify a row, and every column we know about. A missing
/// column stops the import; an extra one is reported, so nothing is dropped without a word.
type Table = (&'static str, &'static str, &'static str);
#[rustfmt::skip]
pub const TABLES: &[Table] = &[
    ("resources.do_not_contact", "value", "value reason since"),
    ("resources.links", "", ""),
    ("resources.lookups", "", ""),
    ("signups.signups", "id", "id phone_e164 name role city age_confirmed created_at updated_at status linkedin_url current_company current_role years_exp why_switching switch_type target_field ref_code referred_by"),
    ("signups.submissions", "id", "id phone_e164 data ip_hash at"),
    ("signups.consents", "id", "id phone_e164 purpose granted version text source ip_hash user_agent at"),
    ("signups.outbox", "", ""),
    ("signups.status_log", "", ""),
    ("wa.contacts", "phone", "phone member_ref name state invited_at opted_in_at opted_out_at last_inbound_at updated_at"),
    ("wa.messages", "", ""),
    ("wa.inbox", "", ""),
    ("wa.queue", "", ""),
    ("wa.approval_requests", "", ""),
    ("wa.media", "", ""),
    ("case.tombstones", "ref", "ref deleted_at reason"),
    ("case.members", "ref", "ref name phone email owner stage stage_at stage_deadline nudges_this_stage paused pause_reason consent_version opted_in_at opted_out_at employer_domains prefs daily_cap weekly_cap autopilot send_mode referral_opt_in awaiting close_reason last_activity_at created_at updated_at"),
    ("case.stage_events", "id", "id ref from_stage to_stage reason actor at"),
    ("case.targets", "id", "id ref company role_title role_url person_name person_title person_kind email email_status score why referral_path status tier route send_mode match_id role_id resource_person_id shortlist_no deal_stage seq_step last_sent_at rest_until draft_id created_at decided_at"),
    ("case.matches", "id", "id ref role_id grade why must_haves_ok route status send_mode cycle created_at"),
    ("case.watch", "ref company_id", "ref company_id why origin decided tier created_at"),
    ("case.claims", "id", "id ref role_id contact_email company_domain kind claimed_at expires_at outcome"),
    ("case.flags", "id", "id ref lane kind summary owner created_at deadline escalated_at status decision decided_by decided_at"),
    ("case.tasks", "id", "id bot ref kind detail created_at done_at note"),
    ("case.costs", "id", "id ref bot kind units unit inr usd at source"),
    ("case.policy", "version", "version sha256 activated_at"),
    ("case.digest", "id", "id ref kind text created_at sent_at"),
    ("case.runs", "", ""),
    ("case.meta", "", ""),
    ("outbox.members", "ref", "ref display_name employer_domains employer_none paused updated_at email"),
    ("outbox.drafts", "id", "id member_ref account from_address to_email to_name subject body kind parent_id person_id role_id purpose created_by created_at hash status review_verdict review_notes reviewed_by reviewed_at approved_at approved_via approval_evidence approval_sig sent_at gmail_id thread_id rfc_message_id error updated_at"),
    ("outbox.replies", "gmail_id", "gmail_id thread_id draft_id member_ref from_addr from_name subject received_at kind status forward_gmail_id wa_status error created_at updated_at"),
    ("outbox.events", "id", "id draft_id at actor action detail"),
    ("outbox.seen_inbox", "", ""),
    ("pages.pages", "ref", "ref token version published_at expires_at published_by first_name revoked"),
    ("pages.versions", "", "ref version data"),
    ("pages.actions", "id", "id ref item version action value detail at"),
    ("pages.gmail", "ref", "ref connection_id email connected_at checked_at"),
    ("jobs.companies", "id", "id name domain ats ats_slug careers_url city_list added_by watch last_swept_at last_deep_at sweep_errors created_at"),
    ("jobs.roles", "id", "id company_id title title_norm city remote level salary_min salary_max url source fingerprint posted_at first_seen_at last_seen_at status heat miss_count last_checked_at raw_path field"),
    ("jobs.role_contacts", "", ""),
    ("jobs.company_stats", "company_id", "company_id emails_sent replies bounces median_reply_hours last_reply_at dnc"),
    ("jobs.signals", "id", "id company_id kind summary url seen_at"),
    ("jobs.dossiers", "", ""),
    ("jobs.sweep_runs", "", ""),
    ("jobs.plans", "", ""),
    ("jobs.spend", "id", "id at source usd note"),
];
pub const FILES: [&str; 7] = ["resources", "signups", "wa", "case", "outbox", "pages", "jobs"];

/// One row of an old table.
#[derive(Debug, Clone)]
pub struct Row {
    pub key: String,
    pub sum: String,
    v: Map<String, Value>,
}
impl Row {
    pub fn text(&self, k: &str) -> Option<String> {
        match self.v.get(k)? {
            Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }
    /// The text, or nothing at all.
    pub fn say(&self, k: &str) -> String {
        self.text(k).unwrap_or_default()
    }
    pub fn int(&self, k: &str) -> Option<i64> {
        match self.v.get(k)? {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    pub fn yes(&self, k: &str) -> bool {
        self.int(k).unwrap_or(0) != 0
    }
    pub fn at(&self, k: &str) -> Option<Ms> {
        time::parse(self.v.get(k)?)
    }
    pub fn json(&self, k: &str) -> Value {
        self.text(k).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null)
    }
    /// An amount of money in millionths, read digit by digit so no rounding creeps in.
    pub fn micros(&self, k: &str) -> Option<i64> {
        self.text(k).and_then(|s| scaled(&s, 6))
    }
    pub fn email(&self, k: &str) -> Option<String> {
        self.text(k).and_then(|e| text::email(&e))
    }
    pub fn phone(&self, k: &str) -> Option<String> {
        self.text(k).and_then(|p| text::phone(&p))
    }
}
/// `12.5` with three places is 12500.
pub fn scaled(s: &str, places: usize) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = s.strip_prefix('-').map_or((false, s), |r| (true, r));
    let (whole, part) = s.split_once('.').unwrap_or((s, ""));
    if whole.is_empty() || !whole.bytes().chain(part.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let part: String = part.chars().chain(std::iter::repeat('0')).take(places).collect();
    let n: i64 = format!("{whole}{part}").parse().ok()?;
    Some(if neg { -n } else { n })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OldFile {
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
}

pub struct Old {
    pub files: Vec<OldFile>,
    /// Tables and columns this importer does not know. Nothing in them is brought in.
    pub unknown: Vec<String>,
    /// Locked, so that a comparison can be held while another module is asked something.
    db: HashMap<&'static str, Mutex<Connection>>,
}
fn bad(m: impl Into<String>, r: &str) -> Error {
    Error::new(Code::InvalidInput, m).recovery(r)
}
fn hash(p: &Path) -> Result<(String, u64)> {
    use sha2::Digest;
    use std::io::Read;
    let (mut f, mut h, mut n) = (std::fs::File::open(p)?, sha2::Sha256::new(), 0);
    let mut part = vec![0; 1 << 16];
    loop {
        match f.read(&mut part)? {
            0 => break,
            k => {
                h.update(&part[..k]);
                n += k as u64;
            }
        }
    }
    Ok((hex::encode(h.finalize()), n))
}
pub fn path(folder: &Path, file: &str) -> PathBuf {
    folder.join(format!("{file}.db"))
}

impl Old {
    pub fn open(folder: &str) -> Result<Old> {
        let folder = Path::new(folder);
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(bad(
                "That folder was not found.",
                "Give the full path of the folder with the copies.",
            ));
        }
        let mut old = Old { files: vec![], unknown: vec![], db: HashMap::new() };
        for name in FILES {
            let p = path(folder, name);
            if !p.is_file() {
                return Err(bad(
                    format!("{name}.db is missing from that folder."),
                    "Copy all seven databases in one go, while the old service is stopped.",
                ));
            }
            // Recent changes sit in a file of their own until the database folds them in.
            if p.with_extension("db-wal").metadata().is_ok_and(|m| m.len() > 0) {
                return Err(bad(
                    format!("{name}.db was copied while it was in use, so its latest changes are not in it."),
                    "Copy it with sqlite3's .backup command, or while the old service is stopped.",
                ));
            }
            let (sha256, bytes) = hash(&p)?;
            old.files.push(OldFile { name: format!("{name}.db"), sha256, bytes });
            let uri = format!(
                "file:{}?immutable=1",
                p.to_string_lossy().replace('%', "%25").replace('?', "%3f").replace('#', "%23")
            );
            let db = Connection::open_with_flags(
                uri,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
            )?;
            let health: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).unwrap_or_default();
            if health != "ok" {
                return Err(bad(format!("{name}.db is damaged or is not a database."), "Make a new copy."));
            }
            old.db.insert(name, Mutex::new(db));
        }
        old.check_layout()?;
        Ok(old)
    }
    fn check_layout(&mut self) -> Result<()> {
        for name in FILES {
            let db = self.db[name].lock().unwrap_or_else(|e| e.into_inner());
            let mut q = db.prepare("SELECT name FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
            let there: Vec<String> =
                q.query_map([], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
            for (source, key, columns) in TABLES.iter().filter(|t| t.0.split('.').next() == Some(name)) {
                let table = source.split_once('.').unwrap_or_default().1;
                if !there.iter().any(|t| t == table) {
                    // A table nobody reads may be missing; one we rely on may not.
                    if key.is_empty() && columns.is_empty() {
                        continue;
                    }
                    return Err(bad(
                        format!("{name}.db has no {table} table."),
                        "Check that this is the right database.",
                    ));
                }
                if columns.is_empty() {
                    continue;
                }
                let mut q = db.prepare("SELECT name FROM pragma_table_info(?)")?;
                let have: Vec<String> =
                    q.query_map([table], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
                if let Some(c) = columns.split(' ').find(|c| !have.iter().any(|h| h == c)) {
                    return Err(bad(
                        format!("{name}.db has no {c} column in {table}."),
                        "The old service's layout differs from the one this was written for. Nothing was read.",
                    ));
                }
                for h in
                    have.iter().filter(|h| !key.is_empty() && !columns.split(' ').any(|c| c == h.as_str()))
                {
                    self.unknown.push(format!("{source}.{h}"));
                }
            }
            let known = |t: &str| TABLES.iter().any(|k| k.0 == format!("{name}.{t}"));
            self.unknown.extend(there.iter().filter(|t| !known(t)).map(|t| format!("{name}.{t}")));
        }
        Ok(())
    }
    pub fn key_of(source: &str) -> &'static str {
        TABLES.iter().find(|t| t.0 == source).map_or("", |t| t.1)
    }
    pub fn has(&self, source: &str) -> bool {
        self.count(source).is_ok()
    }
    fn at(&self, source: &str) -> (MutexGuard<'_, Connection>, String) {
        let (file, table) = source.split_once('.').unwrap_or_default();
        (self.db[file].lock().unwrap_or_else(|e| e.into_inner()), table.to_string())
    }
    pub fn count(&self, source: &str) -> Result<u64> {
        let (db, table) = self.at(source);
        Ok(db
            .query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |r| r.get::<_, i64>(0))?
            .unsigned_abs())
    }
    /// The answer to a yes-or-no question of ours about one database.
    pub fn holds(&self, file: &str, sql: &str) -> Result<bool> {
        let db = self.db[file].lock().unwrap_or_else(|e| e.into_inner());
        Ok(db.query_row(sql, [], |r| r.get::<_, i64>(0))? != 0)
    }
    /// Tables that are not the same in two sets of copies.
    pub fn differs(&self, other: &Old) -> Result<Vec<String>> {
        let sums = |o: &Old, t: &str| -> Result<Vec<String>> {
            let mut v: Vec<String> = o.rows(t)?.into_iter().map(|r| r.sum).collect();
            v.sort_unstable();
            Ok(v)
        };
        let mut out = vec![];
        for (t, ..) in TABLES.iter().filter(|t| self.has(t.0) || other.has(t.0)) {
            if self.has(t) != other.has(t) || sums(self, t)? != sums(other, t)? {
                out.push(t.to_string());
            }
        }
        Ok(out)
    }
    /// Every row, in key order.
    pub fn rows(&self, source: &str) -> Result<Vec<Row>> {
        let (db, table) = self.at(source);
        let keys: Vec<&str> = Self::key_of(source).split(' ').filter(|k| !k.is_empty()).collect();
        let order = if keys.is_empty() { "rowid".to_string() } else { keys.join(",") };
        let mut q = db.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY {order}"))?;
        let names: Vec<String> = q.column_names().map(str::to_string).collect();
        let mut rows = q.query([])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            let mut v = BTreeMap::new();
            for (i, n) in names.iter().enumerate() {
                let x = match r.get_ref(i)? {
                    ValueRef::Null => Value::Null,
                    ValueRef::Integer(n) => n.into(),
                    ValueRef::Real(f) => f.into(),
                    ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                    ValueRef::Blob(b) => b.iter().map(|b| format!("{b:02x}")).collect::<String>().into(),
                };
                v.insert(n.clone(), x);
            }
            let sum = text::sha(&serde_json::to_string(&v)?);
            let v: Map<String, Value> = v.into_iter().collect();
            let row = Row { key: String::new(), sum, v };
            // Tables without a key of their own may hold the same line twice.
            let key = if keys.is_empty() {
                format!("{}:{}", out.len(), &row.sum[..16])
            } else if BY_ADDRESS.contains(&source) {
                // The key is somebody's number or address. Only a fingerprint of it is kept, so
                // the record of an import holds nobody's details.
                text::sha(&keys.iter().map(|k| row.say(k)).collect::<String>())[..24].to_string()
            } else {
                keys.iter().map(|k| row.say(k)).collect::<Vec<_>>().join("/")
            };
            out.push(Row { key, ..row });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn money_is_read_without_rounding() {
        assert_eq!(scaled("12.5", 7), Some(125_000_000));
        assert_eq!(scaled("0.1", 6), Some(100_000));
        assert_eq!(scaled("-3", 2), Some(-300));
        assert_eq!(scaled("1e5", 2), None);
        assert_eq!(scaled("", 2), None);
    }
}
