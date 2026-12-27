//! The do-not-contact list: for the whole workspace, whatever the purpose or channel, and checked
//! before every message including replies. If it cannot be read, nothing may be sent.
//!
//! - `asha@example.com` covers that mailbox, however it is written (see `address`).
//! - `example.com` covers addresses at exactly that domain.
//! - `@example.com` covers the domain and everything under it.
//! - `+44 20 7946 0958` covers the number on every channel that uses phone numbers.
//!
//! Someone who asked to be forgotten is not on the list, because their address is gone. The kernel
//! keeps a mark of it that cannot be read back. `barred` looks at both.

use crate::address::{self, Address};
use crate::{owner_only, sequence, settings, unplaced};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, Row, params};
use chausar_kernel::{
    Code, Ctx, Effect, Error, Facts, Ms, NewEvent, Op, Result, Setup, Tx, enum_col, enum_str, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

const FORGOTTEN: &str = "They asked to be forgotten.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Covers {
    Address,
    Domain,
    DomainAndSubdomains,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Suppression {
    pub id: String,
    pub covers: Covers,
    /// As it is compared and exported.
    pub value: String,
    pub reason: String,
    pub source: Option<String>,
    pub added_by: String,
    pub created_at: Ms,
    /// Set when an owner took it off the list. The entry itself stays for the record.
    pub removed_at: Option<Ms>,
    pub removed_by: Option<String>,
    pub removed_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionAdd {
    /// An email address, a phone number, `example.com`, or `@example.com` to include subdomains.
    pub value: String,
    pub reason: String,
    /// Where it came from, such as `inbox:msg_...`.
    #[serde(default)]
    pub source: Option<String>,
    /// Only for chat ids, which mean nothing without their channel.
    #[serde(default)]
    pub channel: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionAdded {
    /// Absent for someone who asked to be forgotten: they are never contacted as it is, and their
    /// address is not kept.
    pub entry: Option<Suppression>,
    /// It was on the list before.
    pub already: bool,
    /// Sequences to this person that stopped because of it.
    pub stopped: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionCheck {
    pub addresses: Vec<String>,
    #[serde(default)]
    pub channel: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionAnswer {
    pub address: String,
    /// True when they must not be contacted, and also when the address cannot be read.
    pub suppressed: bool,
    pub why: Option<String>,
    pub entry: Option<Suppression>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct SuppressionList {
    /// Part of an address or reason.
    pub search: Option<String>,
    /// Include entries an owner took off.
    pub removed: bool,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionPage {
    pub entries: Vec<Suppression>,
    pub total: u32,
    /// Addresses of people who asked to be forgotten. They are never contacted either, and what they
    /// were cannot be shown.
    pub forgotten: u32,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionRemove {
    /// The entry's id, or the value as shown on the list.
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    /// Why it is safe to contact them again.
    pub reason: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionImport {
    /// One per line. From a spreadsheet, the first column is used and a second becomes the reason.
    pub text: String,
    #[serde(default)]
    pub reason: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Unreadable {
    pub line: u32,
    pub value: String,
    pub why: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionImported {
    pub added: u32,
    pub already: u32,
    /// Lines that could not be read. These people are not on the list: fix and import them again.
    pub unreadable: Vec<Unreadable>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SuppressionExport {
    pub csv: String,
    pub count: u32,
}

fn load(r: &Row) -> chausar_kernel::rusqlite::Result<Suppression> {
    Ok(Suppression {
        id: r.get("id")?,
        covers: enum_col(r, "kind")?,
        value: r.get("value")?,
        reason: r.get("reason")?,
        source: r.get("source")?,
        added_by: r.get("added_by")?,
        created_at: r.get("created_at")?,
        removed_at: r.get("removed_at")?,
        removed_by: r.get("removed_by")?,
        removed_note: r.get("removed_note")?,
    })
}

/// What one value on the list covers: how, the form shown, the form compared.
fn read_value(raw: &str, channel: Option<&str>, code: Option<&str>) -> Result<(Covers, String, String)> {
    let v = raw.trim().trim_matches(['"', '\'', ',', ';']).trim();
    if let Some(d) = v.strip_prefix('@').or_else(|| v.strip_prefix("*@")).or_else(|| v.strip_prefix("*.")) {
        let d = address::domain(d)?;
        return Ok((Covers::DomainAndSubdomains, format!("@{d}"), d));
    }
    let phone = v.chars().filter(char::is_ascii_digit).count() >= 6 && !v.chars().any(char::is_alphabetic);
    if channel.is_none() && !v.contains('@') && !phone && v.contains('.') {
        let d = address::domain(v)?;
        return Ok((Covers::Domain, d.clone(), d));
    }
    match Address::parse_in(v, channel, code) {
        Ok(a) => Ok((Covers::Address, a.exact(), a.key())),
        // No country can be known, so it covers every full number that ends in these digits.
        Err(_) if code.is_none() && channel.is_none_or(|c| address::family(c) == address::Family::Phone) => {
            match unplaced::key_of(v) {
                Some(key) => Ok((Covers::Address, v.to_string(), key)),
                None => Address::parse_in(v, channel, code).map(|a| (Covers::Address, a.exact(), a.key())),
            }
        }
        Err(e) => Err(e),
    }
}

/// The entry on the list that covers this address, if any. `barred` is the whole question.
pub fn find(c: &Connection, ws: &str, who: &Address) -> Result<Option<Suppression>> {
    let mut q = c.prepare_cached(
        "SELECT * FROM outreach_suppressions WHERE workspace_id=? AND kind=? AND match_key=? AND removed_at IS NULL",
    )?;
    if let Some(s) = q.query_row(params![ws, "address", who.key()], load).optional()? {
        return Ok(Some(s));
    }
    // A number saved without a country, where none could be known, covers any that ends in it.
    for tail in unplaced::candidates(&who.key()) {
        if let Some(s) = q.query_row(params![ws, "address", tail], load).optional()? {
            return Ok(Some(s));
        }
    }
    let Some(host) = who.domain() else { return Ok(None) };
    // Googlemail and Gmail are one service, so a rule for either covers both.
    let hosts: &[&str] = if matches!(host, "gmail.com" | "googlemail.com") {
        &["gmail.com", "googlemail.com"]
    } else {
        &[host]
    };
    for host in hosts {
        if let Some(s) = q.query_row(params![ws, "domain", host], load).optional()? {
            return Ok(Some(s));
        }
        let mut parent = Some(*host);
        while let Some(d) = parent {
            if let Some(s) = q.query_row(params![ws, "domain_and_subdomains", d], load).optional()? {
                return Ok(Some(s));
            }
            parent = d.split_once('.').map(|(_, rest)| rest);
        }
    }
    Ok(None)
}

/// Whether this is the address of someone who asked to be forgotten.
pub fn forgotten(c: &Connection, ws: &str, key: &str) -> Result<bool> {
    let mut keys = vec![key.to_string()];
    if unplaced::any_forgotten(c, ws)? {
        keys.extend(unplaced::candidates(key));
    }
    Ok(chausar_kernel::forget::forgotten(c, ws, &keys)?.contains(&true))
}
/// Why this address may never be written to, if so: an entry on the list, or a person who asked to
/// be forgotten. An error here means "do not send".
pub fn barred(c: &Connection, ws: &str, who: &Address) -> Result<Option<String>> {
    if let Some(s) = find(c, ws, who)? {
        return Ok(Some(s.reason));
    }
    Ok(forgotten(c, ws, &who.key())?.then(|| FORGOTTEN.to_string()))
}

pub fn add(tx: &Tx, ws: &str, i: &SuppressionAdd) -> Result<SuppressionAdded> {
    let code = settings::code(tx, ws)?;
    let (covers, value, key) = read_value(&i.value, i.channel.as_deref(), code.as_deref())?;
    if covers == Covers::Address && forgotten(tx, ws, &key)? {
        let stopped = sequence::suppressed(tx, ws, covers, &key)?;
        return Ok(SuppressionAdded { entry: None, already: true, stopped });
    }
    let kind = enum_str(&covers)?;
    let live: Option<Suppression> = tx
        .query_row("SELECT * FROM outreach_suppressions WHERE workspace_id=? AND kind=? AND match_key=? AND removed_at IS NULL", params![ws, kind, key], load)
        .optional()?;
    let already = live.is_some();
    let entry = match live {
        Some(e) => e,
        None => {
            let id = new_id("sup");
            let reason = if i.reason.trim().is_empty() { "No reason given" } else { i.reason.trim() };
            tx.execute(
                "INSERT INTO outreach_suppressions(id,workspace_id,kind,value,match_key,reason,source,added_by,created_at) VALUES(?,?,?,?,?,?,?,?,?)",
                params![id, ws, kind, value, key, reason.chars().take(500).collect::<String>(), i.source, tx.actor(), tx.now],
            )?;
            tx.emit(NewEvent::new(ws, "suppression", "added", &id, json!({ "covers": covers })))?;
            tx.query_row("SELECT * FROM outreach_suppressions WHERE id=?", [&id], load)?
        }
    };
    let stopped = sequence::suppressed(tx, ws, covers, &key)?;
    Ok(SuppressionAdded { entry: Some(entry), already, stopped })
}

fn remove(tx: &Tx, ws: &str, i: &SuppressionRemove) -> Result<Suppression> {
    if i.reason.trim().is_empty() {
        return Err(Error::invalid("Say why it is right to contact them again."));
    }
    let id: Option<String> = match (&i.id, &i.value) {
        (Some(id), _) => tx
            .query_row(
                "SELECT id FROM outreach_suppressions WHERE id=? AND workspace_id=? AND removed_at IS NULL",
                params![id, ws],
                |r| r.get(0),
            )
            .optional()?,
        (None, Some(v)) => {
            let code = settings::code(tx, ws)?;
            let by_key = match read_value(v, None, code.as_deref()) {
                Ok((Covers::Address, _, key)) if forgotten(tx, ws, &key)? => {
                    return Err(Error::new(Code::NotAllowedNow, format!("{FORGOTTEN} That cannot be taken back here."))
                        .recovery("They can still write to you, and you can read what they wrote."));
                }
                Ok((covers, _, key)) => tx
                    .query_row("SELECT id FROM outreach_suppressions WHERE workspace_id=? AND kind=? AND match_key=? AND removed_at IS NULL", params![ws, enum_str(&covers)?, key], |r| r.get(0))
                    .optional()?,
                Err(_) => None,
            };
            match by_key {
                Some(id) => Some(id),
                None => tx
                    .query_row(
                        "SELECT id FROM outreach_suppressions WHERE workspace_id=? AND value=? AND removed_at IS NULL",
                        params![ws, v.trim()],
                        |r| r.get(0),
                    )
                    .optional()?,
            }
        }
        _ => return Err(Error::invalid("Say which entry to take off the list.")),
    };
    let id = id.ok_or_else(|| {
        Error::not_found("do-not-contact entry", i.id.as_deref().or(i.value.as_deref()).unwrap_or(""))
    })?;
    tx.execute(
        "UPDATE outreach_suppressions SET removed_at=?, removed_by=?, removed_note=? WHERE id=?",
        params![tx.now, tx.actor(), i.reason.trim(), id],
    )?;
    tx.emit(NewEvent::new(ws, "suppression", "removed", &id, json!({})))?;
    Ok(tx.query_row("SELECT * FROM outreach_suppressions WHERE id=?", [&id], load)?)
}

/// One line of a CSV file into cells, with quotes.
fn cells(line: &str) -> Vec<String> {
    let (mut out, mut cell, mut quoted) = (vec![], String::new(), false);
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            '"' => quoted = !quoted,
            ',' | ';' | '\t' if !quoted => out.push(std::mem::take(&mut cell)),
            _ => cell.push(c),
        }
    }
    out.push(cell);
    out.iter().map(|c| c.trim().to_string()).collect()
}

fn import(tx: &Tx, ws: &str, i: &SuppressionImport) -> Result<SuppressionImported> {
    let mut out = SuppressionImported { added: 0, already: 0, unreadable: vec![] };
    for (n, line) in i.text.trim_start_matches('\u{feff}').lines().enumerate() {
        let c = cells(line);
        let value = c[0].trim_start_matches('\'');
        let header = n == 0
            && ["email", "address", "value", "phone", "domain", "emails", "email address"]
                .contains(&value.to_lowercase().as_str());
        if value.is_empty() || value.starts_with('#') || header {
            continue;
        }
        let reason = c
            .get(1)
            .filter(|r| !r.is_empty())
            .cloned()
            .or_else(|| i.reason.clone())
            .unwrap_or_else(|| "Imported list".into());
        match add(
            tx,
            ws,
            &SuppressionAdd { value: value.into(), reason, source: Some("import".into()), channel: None },
        ) {
            Ok(a) if a.already => out.already += 1,
            Ok(_) => out.added += 1,
            Err(e) if e.code == Code::InvalidInput => {
                out.unreadable.push(Unreadable { line: n as u32 + 1, value: value.into(), why: e.message })
            }
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

/// Quoted for spreadsheets. Text from outside cannot start a formula.
fn cell(s: &str) -> String {
    let risky = s.starts_with(['=', '+', '-', '@', '\t', '\r']);
    format!("\"{}{}\"", if risky { "'" } else { "" }, s.replace('"', "\"\"").replace(['\r', '\n'], " "))
}

fn list(c: &Connection, ws: &str, i: &SuppressionList) -> Result<SuppressionPage> {
    let like = i
        .search
        .as_ref()
        .filter(|s| !s.trim().is_empty())
        .map(|s| format!("%{}%", s.trim().to_lowercase().replace('%', "")));
    let filter = "workspace_id=?1 AND (?2 OR removed_at IS NULL) AND (?3 IS NULL OR lower(value) LIKE ?3 OR lower(reason) LIKE ?3)";
    let total = c.query_row(
        &format!("SELECT count(*) FROM outreach_suppressions WHERE {filter}"),
        params![ws, i.removed, like],
        |r| r.get(0),
    )?;
    let mut q = c.prepare_cached(&format!(
        "SELECT * FROM outreach_suppressions WHERE {filter} ORDER BY created_at DESC, id DESC LIMIT ?4 OFFSET ?5"
    ))?;
    let entries = q.query_map(
        params![ws, i.removed, like, i.limit.unwrap_or(100).min(1000), i.offset.unwrap_or(0)],
        load,
    )?;
    let entries = entries.collect::<chausar_kernel::rusqlite::Result<_>>()?;
    let forgotten =
        c.query_row("SELECT count(*) FROM forgotten_addresses WHERE workspace_id=?", [ws], |r| r.get(0))?;
    Ok(SuppressionPage { entries, total, forgotten })
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::write("suppression.add", "Never contact someone again")
            .describe("Put an email address, phone number, domain (example.com) or a domain with its subdomains (@example.com) on the do-not-contact list. Takes effect at once for every channel and stops sequences to them. Do this whenever someone asks not to be contacted."),
        |c: Ctx, i: SuppressionAdd| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| add(tx, &ws, &i))
        },
    );
    o.add(
        Op::read("suppression.check", "Check the do-not-contact list")
            .describe("Whether each address is on the do-not-contact list, and the entry that covers it. An address that cannot be read counts as not allowed."),
        |c: Ctx, i: SuppressionCheck| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let code = settings::code(db, &ws)?;
                i.addresses
                    .iter()
                    .map(|raw| {
                        Ok(match Address::parse_in(raw, i.channel.as_deref(), code.as_deref()) {
                            Err(e) => SuppressionAnswer { address: raw.clone(), suppressed: true, why: Some(e.message), entry: None },
                            Ok(a) => {
                                let why = barred(db, &ws, &a)?;
                                SuppressionAnswer { address: raw.clone(), suppressed: why.is_some(), why, entry: find(db, &ws, &a)? }
                            }
                        })
                    })
                    .collect::<Result<Vec<_>>>()
            })
        },
    );
    o.add(
        Op::read("suppression.list", "See the do-not-contact list"),
        |c: Ctx, i: SuppressionList| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| list(db, &ws, &i))
        },
    );
    o.add(
        Op::new(Effect::Admin, "suppression.remove", "Allow contact again").ui_only().facts(|v| Facts {
            recipient: v["value"].as_str().map(Into::into),
            summary: Some("Take an entry off the do-not-contact list".into()),
            ..Default::default()
        }),
        |c: Ctx, i: SuppressionRemove| async move {
            owner_only(&c, "take someone off the do-not-contact list")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| remove(tx, &ws, &i))
        },
    );
    o.add(
        Op::write("suppression.import", "Import a do-not-contact list")
            .describe("Add many entries at once from pasted text or a CSV file: one per line, with an optional reason in the second column."),
        |c: Ctx, i: SuppressionImport| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| import(tx, &ws, &i))
        },
    );
    o.add(Op::read("suppression.export", "Export the do-not-contact list"), |c: Ctx, _: chausar_kernel::Empty| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let mut q = db.prepare("SELECT * FROM outreach_suppressions WHERE workspace_id=? AND removed_at IS NULL ORDER BY created_at, id")?;
            let all: Vec<Suppression> = q.query_map([&ws], load)?.collect::<chausar_kernel::rusqlite::Result<_>>()?;
            let mut csv = String::from("value,reason,source,added\r\n");
            for e in &all {
                let day = chrono::DateTime::from_timestamp_millis(e.created_at).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default();
                csv += &format!("{},{},{},{day}\r\n", cell(&e.value), cell(&e.reason), cell(e.source.as_deref().unwrap_or("")));
            }
            Ok(SuppressionExport { csv, count: all.len() as u32 })
        })
    });
}
