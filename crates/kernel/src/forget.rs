//! Forgetting a person, in one transaction and two passes.
//!
//! 1. Recognise: every module's `also_known` says what else it knows about the same person (more
//!    addresses, records, published copies), following only firm links: the same record or a
//!    verified address, never a matching name. Repeated until nothing new appears.
//! 2. Clear: every module's `forget` hook runs with the full list, so module order does not matter.
//!    Then the kernel clears their values from what it keeps itself (events, approvals, receipts,
//!    decisions, transitions, jobs), keeping that something happened, when and by whom, and marks
//!    their addresses so they are never written to again.
//!
//! Then a second look (`again`), once the work that was running at that moment has ended.

mod again;
mod asked;
mod held;
mod mark;
mod scrub;
mod who;

pub(crate) use again::{Again, KIND as AGAIN};
pub use held::{Held, Item, LeftOut, Read, ReadOnly, mentioned};
pub use mark::{forgotten, hash, lift, mark};
pub use scrub::{GONE, scrub, scrub_json, scrub_table, scrub_table_where, scrub_table_with};
pub use who::{Who, gone};

use crate::{Kernel, NewEvent, Result, Tx};
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

/// A copy a module published through `objects.project`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
pub struct Copy {
    #[serde(rename = "type")]
    pub type_: String,
    pub key: String,
}

/// Who to forget. Given to every module's hooks.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Forget {
    pub workspace_id: String,
    /// The person's main record.
    pub record_id: String,
    /// Their other records (the same person as a lead, a customer, a contact, in any module).
    #[serde(default)]
    pub other_ids: Vec<String>,
    /// Their email addresses, phone numbers and chat accounts (`telegram:702`), as stored.
    pub addresses: Vec<String>,
    /// Their names, to clear from free text. Single short words are ignored to spare other people.
    #[serde(default)]
    pub names: Vec<String>,
    /// Copies published about them through `objects.project`.
    #[serde(default)]
    pub copies: Vec<Copy>,
}
impl Forget {
    pub fn ids(&self) -> Vec<&str> {
        std::iter::once(self.record_id.as_str())
            .chain(self.other_ids.iter().map(String::as_str))
            .filter(|id| !id.is_empty())
            .collect()
    }
    /// Every address as a key (`address::key`): full international forms only.
    pub fn keys(&self) -> Vec<String> {
        let mut k: Vec<String> = self.addresses.iter().filter_map(|a| crate::address::key(a).ok()).collect();
        k.sort();
        k.dedup();
        k
    }
    /// The values to clear from free text: addresses, their keys, chat ids and full names, longest
    /// first.
    pub fn values(&self) -> Vec<String> {
        let keys = self.keys();
        let chat_ids = keys.iter().filter_map(|k| k.split_once(':').map(|(_, id)| id.to_string()));
        // How a number is written at home, alone and in two halves, for clearing text only.
        let national = keys.iter().filter_map(|k| crate::address::national(k)).flat_map(|n| {
            let half = n.len() / 2;
            [format!("{} {}", &n[..half], &n[half..]), format!("0{n}"), n]
        });
        let mut v: Vec<String> = self
            .addresses
            .iter()
            .cloned()
            .chain(keys.iter().cloned())
            .chain(chat_ids)
            .chain(national)
            // A full name anywhere; a first name alone is too common (see `Who::text_linked`).
            .chain(self.names.iter().filter(|n| full_name(n)).cloned())
            .map(|s| s.trim().to_string())
            .filter(|s| s.chars().count() >= 4)
            .collect();
        v.sort_by_key(|s| (std::cmp::Reverse(s.len()), s.clone()));
        v.dedup();
        v
    }
    /// Add what a module recognised. True when something was new.
    fn learn(&mut self, k: Known) -> bool {
        let mut new = false;
        let mut add = |list: &mut Vec<String>, v: String| {
            if !v.trim().is_empty() && !list.contains(&v) {
                list.push(v);
                new = true;
            }
        };
        for id in k.record_ids {
            if id != self.record_id {
                add(&mut self.other_ids, id);
            }
        }
        for a in k.addresses {
            add(&mut self.addresses, a);
        }
        for n in k.names {
            if !self.names.contains(&n) && !n.trim().is_empty() {
                self.names.push(n);
            }
        }
        for c in k.copies {
            if !self.copies.contains(&c) {
                self.copies.push(c);
                new = true;
            }
        }
        new
    }
}

/// A name that is safe to clear anywhere: two words or more, or written in a script without spaces
/// (Chinese, Japanese), where the whole name is one run of characters.
fn full_name(n: &str) -> bool {
    let unspaced = |c: char| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}');
    n.split_whitespace().count() >= 2 || (n.chars().count() >= 2 && n.chars().all(unspaced))
}

/// What a module knows about the same person, through firm links only.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Known {
    #[serde(default)]
    pub record_ids: Vec<String>,
    #[serde(default)]
    pub addresses: Vec<String>,
    /// Names from their own records, to clear from text. Never used to find more.
    #[serde(default)]
    pub names: Vec<String>,
    #[serde(default)]
    pub copies: Vec<Copy>,
}

/// Something a module kept, and why. Shown to the owner.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Kept {
    pub what: String,
    pub why: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Forgotten {
    /// Everything recognised as this person, and so removed.
    pub recognised: Forget,
    /// Kept on purpose, with the reason.
    pub kept: Vec<Kept>,
    /// Kernel rows whose payloads were cleared.
    pub cleared: usize,
    /// Addresses newly kept as one-way fingerprints, so they are never contacted or added again.
    /// The addresses cannot be read back from them.
    pub marked: usize,
    /// Modules that have no forget hook yet: what they hold about the person may remain.
    pub not_covered: Vec<String>,
    /// About copies made before now.
    pub backups: String,
}

/// Recognition stops after this many rounds; a longer chain is refused rather than followed.
const ROUNDS: usize = 6;

impl Kernel {
    /// Everything that will be removed, for the owner to see before confirming.
    pub fn recognise(&self, c: &Connection, start: &Forget) -> Result<Forget> {
        let mut f = start.clone();
        for _ in 0..ROUNDS {
            let mut new = false;
            for m in self.modules() {
                let k = m.also_known(c, &f).map_err(|e| e.detail(format!("recognising in {}", m.name())))?;
                new |= f.learn(k);
            }
            if !new {
                return Ok(f);
            }
        }
        Err(crate::Error::invalid(
            "This person is linked to too many other records to forget safely in one go.",
        )
        .recovery("Forget the linked records one at a time, starting with this one."))
    }

    /// Forget one person everywhere, in one transaction: recognise, then every module's hook with
    /// the full list, then the kernel's own records. Backups made earlier are not touched; the
    /// answer's `backups` says so.
    pub fn forget(&self, actor: &str, start: &Forget) -> Result<Forgotten> {
        self.forget_held(actor, start, |_, _| Ok(()))
    }
    /// `forget`, with `hold` called in the transaction that clears, on everything recognised there
    /// as this person, before anything goes (docs/design/what-a-yes-covers.md).
    pub fn forget_held(
        &self,
        actor: &str,
        start: &Forget,
        hold: impl FnOnce(&crate::db::Tx, &Forget) -> Result<()>,
    ) -> Result<Forgotten> {
        let out = self.db().write_as(actor, |tx| {
            let f = self.recognise(tx, start)?;
            hold(tx, &f)?;
            let out = clear(self, tx, &f, None)?;
            again::arrange(self, tx, &f)?;
            Ok(out)
        })?;
        // Pages freed before today still hold old copies of rows: rebuild the file, then empty the
        // write-ahead log.
        self.db().vacuum()?;
        if !self.db().checkpoint()? {
            tracing::warn!(
                "forget: the write-ahead log could not be emptied yet; it will be at the next checkpoint"
            );
        }
        let until = chrono::DateTime::from_timestamp_millis(self.now() + 8 * crate::DAY)
            .map(|d| d.format("%-d %B %Y").to_string())
            .unwrap_or_default();
        Ok(Forgotten {
            backups: format!(
                "Backups made before now still hold this person. Daily backups are kept for seven days, so the last of them is gone by {until}. Backups you made yourself keep it until you delete them."
            ),
            ..out
        })
    }

    /// For each address someone typed, whether it belongs to a forgotten person. `calling_code`
    /// reads national numbers (see `address::calling_code_of`). Addresses that cannot be read are
    /// `false`. Free when nobody in the workspace has been forgotten.
    pub fn is_forgotten(
        &self,
        ws: &str,
        addresses: &[String],
        calling_code: Option<&str>,
    ) -> Result<Vec<bool>> {
        let keys: Vec<String> =
            addresses.iter().map(|a| crate::address::key_in(a, calling_code).unwrap_or_default()).collect();
        self.db().read(|c| forgotten(c, ws, &keys))
    }
}

/// The second pass: every module's hook, or only those of `only`, then what the kernel keeps itself.
fn clear(k: &Kernel, tx: &Tx, f: &Forget, only: Option<&BTreeSet<&str>>) -> Result<Forgotten> {
    let ws = f.workspace_id.clone();
    // Deleted content is overwritten with zeros, not left in free pages.
    tx.execute_batch("PRAGMA secure_delete = ON;")?;
    let who = Who::new(f)?;
    let (mut kept, mut not_covered) = (Vec::new(), Vec::new());
    for m in k.modules().iter().filter(|m| only.is_none_or(|o| o.contains(m.name()))) {
        match m.forget(tx, f).map_err(|e| e.detail(format!("forgetting in {}", m.name())))? {
            Some(k) => kept.extend(k),
            None => not_covered.push(m.name().to_string()),
        }
    }
    // What happened to their own records stays; what the records said does not.
    let list = serde_json::to_string(&f.ids())?;
    let mut cleared = tx.execute(
        "UPDATE events SET data = '{\"forgotten\":true}' WHERE workspace_id = ?1
         AND entity_id IN (SELECT value FROM json_each(?2)) AND data <> '{\"forgotten\":true}'",
        params![ws, list],
    )?;
    let w = Some(ws.as_str());
    cleared += scrub_table_with(tx, "events", "seq", &["data"], w, &who)?;
    cleared += scrub_table_with(tx, "transitions", "id", &["reason"], w, &who)?;
    cleared += scrub_table_with(tx, "jobs", "id", &["payload", "result", "error"], w, &who)?;
    cleared += scrub_table_with(tx, "job_steps", "rowid", &["output"], None, &who)?;
    let receipt = ["summary", "request", "response", "error"];
    cleared += scrub_table_with(tx, "receipts", "id", &receipt, w, &who)?;
    cleared += asked::clear(tx, &ws, &who)?;
    cleared += scrub_table_with(tx, "decisions", "id", &["because", "summary"], w, &who)?;
    let marked = mark(tx, &ws, &f.keys())?;
    tx.execute_batch("PRAGMA secure_delete = OFF;")?;
    let data = json!({"kept": kept.len(), "cleared": cleared});
    tx.emit(NewEvent::new(&ws, "privacy", "forgotten", &f.record_id, data))?;
    Ok(Forgotten { recognised: f.clone(), kept, cleared, marked, not_covered, backups: String::new() })
}
