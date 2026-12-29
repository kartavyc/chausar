//! What a candidate wants, one constraint at a time, each with where it came from.
//!
//! Two rules decide conflicts. Anything the candidate said outright beats anything inferred, however
//! old it is. Among things they said outright, the latest wins. Nothing is overwritten: the old
//! constraint is ended, with what ended it.

use crate::db::{all, opt};
use crate::{access, evidence, filter, flags, text};
use chausar_kernel::rusqlite::{self, Connection, Row, params};
use chausar_kernel::{
    Actor, ById, Ctx, Error, Money, Ms, Op, Result, Setup, Tx, enum_col, enum_str, json_col, new_id,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Slot {
    /// Job titles they want. A list.
    Roles,
    /// Words that should appear in the role. A list.
    Keywords,
    /// Cities they accept. A list.
    Cities,
    /// true or false.
    RemoteOk,
    /// intern, junior, mid, senior, lead, manager, director or vp. A list.
    Levels,
    /// Lowest yearly pay: {minor, currency}.
    SalaryMin,
    /// Days.
    NoticeDays,
    /// Something they do not want, in a few words. One at a time.
    NotThis,
    /// A company they do not want. One at a time.
    ExcludedCompany,
    /// Only explicit freelance or contract work without a full-time requirement.
    FreelanceOnly,
    /// Only remote roles explicitly advertised worldwide. Local eligibility still needs checking.
    WorldwideRemoteOnly,
    /// The kind of work, in a few words.
    Field,
}
impl Slot {
    /// Slots where each entry stands on its own instead of replacing the last.
    fn adds(self) -> bool {
        matches!(self, Slot::NotThis | Slot::ExcludedCompany)
    }
    pub fn clean(self, v: Value) -> Result<Value> {
        let bad = |m: &str| Err(Error::invalid(m));
        let words = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        match self {
            Slot::Roles | Slot::Keywords | Slot::Cities | Slot::Levels => {
                let list: Vec<String> = match v {
                    Value::String(s) => vec![s],
                    v => serde_json::from_value(v).map_err(|_| Error::invalid("Give a list of words."))?,
                };
                let mut list: Vec<String> = list.iter().map(|s| words(s)).filter(|s| !s.is_empty()).collect();
                if self == Slot::Levels {
                    list.iter_mut().for_each(|s| *s = s.to_lowercase());
                    if let Some(x) = list.iter().find(|x| !text::LEVELS.contains(&x.as_str())) {
                        return Err(Error::invalid(format!("\"{x}\" is not a level."))
                            .recovery(format!("Use one of: {}.", text::LEVELS.join(", "))));
                    }
                }
                if list.is_empty() { bad("Give at least one.") } else { Ok(json!(list)) }
            }
            Slot::RemoteOk | Slot::FreelanceOnly | Slot::WorldwideRemoteOnly => {
                if v.is_boolean() {
                    Ok(v)
                } else {
                    bad("Answer true or false.")
                }
            }
            Slot::SalaryMin => {
                let m: Money = serde_json::from_value(v).map_err(|_| {
                    Error::invalid("Give the yearly amount in the smallest unit, and the currency.")
                })?;
                Ok(serde_json::to_value(Money::new(m.minor, &m.currency)?)?)
            }
            Slot::NoticeDays => match v.as_i64() {
                Some(0..=365) => Ok(v),
                _ => bad("Give a number of days up to 365."),
            },
            Slot::NotThis | Slot::ExcludedCompany | Slot::Field => match v.as_str().map(words) {
                Some(s) if s.len() > 1 => Ok(json!(s)),
                _ => bad("Say what in a few words."),
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    Chat,
    Form,
    Page,
    Call,
    Cv,
    /// Worked out from something else. Never beats what they said.
    Inferred,
    /// Carried over from the old system.
    Import,
    Owner,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Constraint {
    pub id: String,
    pub slot: Slot,
    pub value: Value,
    pub source: Source,
    /// The candidate said this outright.
    pub explicit: bool,
    /// Their words.
    pub quote: Option<String>,
    pub statement_id: Option<String>,
    pub said_at: Ms,
    pub ended_at: Option<Ms>,
    pub ended_why: Option<String>,
}
fn row(r: &Row) -> rusqlite::Result<Constraint> {
    Ok(Constraint {
        id: r.get("id")?,
        slot: enum_col(r, "slot")?,
        value: json_col(r, "value")?,
        source: enum_col(r, "source")?,
        explicit: r.get("explicit")?,
        quote: r.get("quote")?,
        statement_id: r.get("statement_id")?,
        said_at: r.get("said_at")?,
        ended_at: r.get("ended_at")?,
        ended_why: r.get("ended_why")?,
    })
}

/// The constraints in force, ready for the filter.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Prefs {
    pub roles: Vec<String>,
    pub keywords: Vec<String>,
    pub cities: Vec<String>,
    pub remote_ok: Option<bool>,
    pub levels: Vec<String>,
    pub salary_min: Option<Money>,
    pub notice_days: Option<i64>,
    pub not_these: Vec<String>,
    pub excluded_companies: Vec<String>,
    pub freelance_only: bool,
    #[serde(default)]
    pub worldwide_remote_only: bool,
    pub field: Option<String>,
}
impl Prefs {
    /// Enough to look for roles: something to search for and somewhere to search.
    pub fn searchable(&self) -> bool {
        !(self.roles.is_empty() && self.keywords.is_empty())
            && (!self.cities.is_empty() || self.remote_ok == Some(true) || self.worldwide_remote_only)
    }
}
pub fn active(c: &Connection, candidate: &str) -> Result<Vec<Constraint>> {
    all(
        c,
        "SELECT * FROM careers_constraints WHERE candidate_id=? AND ended_at IS NULL ORDER BY said_at, id",
        [candidate],
        row,
    )
}
pub fn load(c: &Connection, candidate: &str) -> Result<Prefs> {
    let mut p = Prefs::default();
    let list = |v: &Value| serde_json::from_value::<Vec<String>>(v.clone()).unwrap_or_default();
    for x in active(c, candidate)? {
        let s = || x.value.as_str().unwrap_or_default().to_string();
        match x.slot {
            Slot::Roles => p.roles = list(&x.value),
            Slot::Keywords => p.keywords = list(&x.value),
            Slot::Cities => p.cities = list(&x.value),
            Slot::Levels => p.levels = list(&x.value),
            Slot::RemoteOk => p.remote_ok = x.value.as_bool(),
            Slot::SalaryMin => p.salary_min = serde_json::from_value(x.value.clone()).ok(),
            Slot::NoticeDays => p.notice_days = x.value.as_i64(),
            Slot::NotThis => p.not_these.push(s()),
            Slot::ExcludedCompany => p.excluded_companies.push(s()),
            Slot::FreelanceOnly => p.freelance_only = x.value == true,
            Slot::WorldwideRemoteOnly => p.worldwide_remote_only = x.value == true,
            Slot::Field => p.field = Some(s()),
        }
    }
    Ok(p)
}

pub struct New<'a> {
    pub slot: Slot,
    pub value: Value,
    pub source: Source,
    pub explicit: bool,
    pub quote: Option<&'a str>,
    pub statement: Option<&'a str>,
    pub said_at: Ms,
}
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Saved {
    /// The constraint now in force for this slot.
    pub in_force: Constraint,
    /// False when what was already there wins.
    pub took_effect: bool,
    /// Plain words for what happened.
    pub because: String,
    /// Open shortlist roles that no longer fit and were taken off.
    pub removed_roles: usize,
}

/// Record one constraint and settle it against what is there.
pub fn put(tx: &Tx, ws: &str, candidate: &str, n: New) -> Result<Saved> {
    let value = n.slot.clean(n.value)?;
    let same = |a: &Value, b: &Value| match (a.as_str(), b.as_str()) {
        (Some(a), Some(b)) => text::squash(a) == text::squash(b),
        _ => a == b,
    };
    let held: Vec<Constraint> = active(tx, candidate)?
        .into_iter()
        .filter(|c| c.slot == n.slot && (!n.slot.adds() || same(&c.value, &value)))
        .collect();
    let id = new_id("cst");
    let insert = |ended: Option<&str>| -> Result<()> {
        tx.execute(
            "INSERT INTO careers_constraints(id,workspace_id,candidate_id,slot,value,source,explicit,quote,statement_id,said_at,ended_at,ended_by,ended_why,actor,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, ws, candidate, enum_str(&n.slot)?, value.to_string(), enum_str(&n.source)?, n.explicit, n.quote, n.statement, n.said_at, ended.map(|_| tx.now), held.first().filter(|_| ended.is_some()).map(|h| h.id.clone()), ended, tx.actor(), tx.now],
        )?;
        Ok(())
    };
    let winner =
        held.iter().find(|h| if h.explicit == n.explicit { h.said_at > n.said_at } else { h.explicit });
    if let Some(h) = winner {
        let why = if h.explicit && !n.explicit {
            "they said something different outright"
        } else {
            "they gave a later answer"
        };
        insert(Some(why))?;
        return Ok(Saved {
            in_force: h.clone(),
            took_effect: false,
            because: format!("Kept what was there, because {why}."),
            removed_roles: 0,
        });
    }
    for h in &held {
        tx.execute(
            "UPDATE careers_constraints SET ended_at=?, ended_by=?, ended_why='a newer answer' WHERE id=?",
            params![tx.now, id, h.id],
        )?;
    }
    insert(None)?;
    let removed_roles = after_change(tx, ws, candidate, &format!("{} changed", enum_str(&n.slot)?))?;
    let in_force = tx.query_row("SELECT * FROM careers_constraints WHERE id=?", [&id], row)?;
    Ok(Saved {
        in_force,
        took_effect: true,
        because: if held.is_empty() {
            "Saved.".into()
        } else {
            "Replaced the earlier answer, which is kept in the history.".into()
        },
        removed_roles,
    })
}

/// Look again at every open role after preferences change: some no longer fit, some now do.
fn after_change(tx: &Tx, ws: &str, candidate: &str, what: &str) -> Result<usize> {
    let n = filter::recheck(tx, ws, candidate)?;
    crate::db::changed(tx, ws, "careers_candidates", candidate, what)?;
    Ok(n)
}

pub fn take_back(tx: &Tx, ws: &str, candidate: &str, id: &str, why: &str) -> Result<usize> {
    let n = tx.execute("UPDATE careers_constraints SET ended_at=?, ended_why=? WHERE id=? AND candidate_id=? AND ended_at IS NULL", params![tx.now, why, id, candidate])?;
    if n == 0 {
        return Err(Error::not_found("preference", id));
    }
    after_change(tx, ws, candidate, "a preference was taken back")
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PrefSave {
    pub candidate_id: String,
    pub slot: Slot,
    pub value: Value,
    pub source: Source,
    /// True only when the candidate said it themselves. Then `statement_id` and `quote` must show
    /// where.
    #[serde(default)]
    pub explicit: bool,
    /// Their exact words, copied from the statement.
    pub quote: Option<String>,
    pub statement_id: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct PrefRemove {
    pub candidate_id: String,
    pub constraint_id: String,
    /// The candidate's words or your reason.
    pub why: String,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct PrefView {
    pub now: Prefs,
    /// Newest first, including ended ones.
    pub history: Vec<Constraint>,
    /// Things worth checking with the candidate.
    pub audit: Vec<String>,
}

/// Compare preferences with everything the candidate has said and what is on the shortlist. Finds
/// what a single update could have missed.
fn audit(c: &Connection, candidate: &str) -> Result<Vec<String>> {
    let mut out = vec![];
    let p = load(c, candidate)?;
    for x in active(c, candidate)?.iter().filter(|x| !x.explicit) {
        out.push(format!(
            "{} is inferred, not something they said. Ask them.",
            enum_str(&x.slot)?.replace('_', " ")
        ));
    }
    let said: Option<(Ms, String)> = opt(
        c,
        "SELECT at, text FROM careers_statements WHERE candidate_id=? AND kind IN ('chat','page','call') ORDER BY at DESC LIMIT 1",
        [candidate],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let latest = active(c, candidate)?.iter().map(|x| x.said_at).max().unwrap_or(0);
    if let Some((at, t)) = said
        && at > latest
        && [
            "only",
            "prefer",
            "don't want",
            "do not want",
            "not interested in",
            "open to",
            "also ok",
            "now accept",
            "no longer",
        ]
        .iter()
        .any(|w| text::squash(&t).contains(w))
    {
        out.push("Their latest message may change a preference that has not been updated.".into());
    }
    for (title, why) in filter::conflicts(c, candidate, &p)? {
        out.push(format!("{title} is on the shortlist but conflicts: {why}"));
    }
    Ok(out)
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.candidate_prefer", "Record what a candidate wants")
            .describe("Record one preference at a time. Use freelance_only for freelance or contract work without a full-time requirement. Use worldwide_remote_only only if they require worldwide listings. Mark explicit only with their statement and exact words. Their latest explicit answer wins over inference."),
        |c: Ctx, i: PrefSave| async move {
            access::check(&c, &i.candidate_id, "careers.candidate_prefer")?;
            let ws = c.workspace()?.to_string();
            let owner = matches!(c.actor, Actor::Owner | Actor::Person { .. });
            c.write(|tx| {
                let mut said_at = tx.now;
                if i.explicit && i.source == Source::Inferred {
                    return Err(Error::invalid("Something inferred is not something they said."));
                }
                match (&i.statement_id, &i.quote) {
                    (Some(st), Some(q)) => said_at = evidence::own_words(tx, &i.candidate_id, st, q)?.at,
                    _ if i.explicit && !owner => {
                        return Err(Error::invalid("An explicit preference needs the statement it came from and the candidate's exact words.").recovery("Save what they said with careers.statement_add first."));
                    }
                    _ => {}
                }
                put(tx, &ws, &i.candidate_id, New { slot: i.slot, value: i.value, source: i.source, explicit: i.explicit, quote: i.quote.as_deref(), statement: i.statement_id.as_deref(), said_at })
            })
        },
    );
    s.ops.add(
        Op::write("careers.candidate_prefer_remove", "Take back one of a candidate's preferences"),
        |c: Ctx, i: PrefRemove| async move {
            access::check(&c, &i.candidate_id, "careers.candidate_prefer_remove")?;
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                take_back(tx, &ws, &i.candidate_id, &i.constraint_id, &i.why)?;
                load(tx, &i.candidate_id)
            })
        },
    );
    s.ops.add(Op::read("careers.candidate_preferences", "Read what a candidate wants, with sources and history"), |c: Ctx, i: ById| async move {
        access::check(&c, &i.id, "careers.candidate_preferences")?;
        c.read(|db| {
            Ok(PrefView {
                now: load(db, &i.id)?,
                history: all(db, "SELECT * FROM careers_constraints WHERE candidate_id=? ORDER BY created_at DESC, id DESC LIMIT 200", [&i.id], row)?,
                audit: audit(db, &i.id)?,
            })
        })
    });
}

/// Ask for what is missing before roles can be searched. One question at a time.
pub fn ask_missing(tx: &Tx, ws: &str, candidate: &str) -> Result<bool> {
    let p = load(tx, candidate)?;
    if p.searchable() {
        flags::withdraw_questions(tx, candidate, "preferences", "answered")?;
        return Ok(false);
    }
    let (key, q) = if p.roles.is_empty() && p.keywords.is_empty() {
        ("roles", "Which job titles are you looking for?")
    } else {
        ("cities", "Which cities work for you, and is remote work fine?")
    };
    flags::ask(tx, ws, candidate, ("preferences", key), q, &[], json!({ "slot": key }))?;
    Ok(true)
}
