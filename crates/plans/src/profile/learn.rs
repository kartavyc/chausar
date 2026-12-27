//! Learning, correcting and taking away, with what each fact rests on.

use super::{Doubt, Every, Fact, Kind, Origin, Value, all, get};
use crate::figures::Typed;
use crate::{said, sensitive, words};
use chausar_kernel::rusqlite::{Connection, params};
use chausar_kernel::{Ctx, DONE, Error, Money, Ms, NewEvent, Op, Result, Setup, Tx, enum_str, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

const MOST: usize = 200;
const LONG: usize = 300;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "ProfileValueInput")]
pub struct ValueInput {
    /// An amount such as `25000`, with `every`.
    pub amount: Option<Typed>,
    /// The workspace's own when left out.
    pub currency: Option<String>,
    pub every: Option<Every>,
    /// Or hours they can give in a week.
    pub hours_a_week: Option<u32>,
}
impl ValueInput {
    fn read(&self, home: &str) -> Result<Option<Value>> {
        match (&self.amount, self.hours_a_week) {
            (Some(a), None) => {
                let money = Money::parse(&a.0, self.currency.as_deref().unwrap_or(home))?;
                Ok(Some(Value::Money { money, every: self.every.unwrap_or(Every::Month) }))
            }
            (None, Some(h)) if h <= 168 => Ok(Some(Value::Hours { a_week: h })),
            (None, Some(_)) => Err(Error::invalid("A week has 168 hours.")),
            (Some(_), Some(_)) => Err(Error::invalid("Give an amount or hours, not both.")),
            (None, None) => Ok(None),
        }
    }
}

/// One thing learnt, with the words it rests on.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProfileTold")]
pub struct Told {
    pub kind: Kind,
    /// One short sentence about them, such as "Taught physics at a school for 9 years".
    pub text: String,
    #[serde(default)]
    pub value: Option<ValueInput>,
    /// The exact words it rests on, copied, not rewritten. Without them it is kept as a guess.
    #[serde(default)]
    pub quote: Option<String>,
    /// The document the words are in, by id or path. Leave it out when the person said them here.
    #[serde(default)]
    pub file: Option<String>,
    /// The message, if you know its id; otherwise their messages in this conversation are searched.
    #[serde(default)]
    pub message_id: Option<String>,
    /// The fact this one takes the place of.
    #[serde(default)]
    pub replaces: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Learn {
    pub facts: Vec<Told>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Learnt {
    pub facts: Vec<Fact>,
    /// What was not taken as it was given, and why.
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Profile {
    pub facts: Vec<Fact>,
    /// What would change the advice and nobody has said yet, the most useful first.
    pub unknown: Vec<Kind>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct FactCorrect {
    /// Leave it out to add something new.
    pub id: Option<String>,
    pub kind: Option<Kind>,
    /// Leave everything out but the id to say that it is right as it stands.
    pub text: Option<String>,
    pub value: Option<ValueInput>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FactRemove {
    pub id: String,
    /// For an agent: the person's own words asking for it.
    #[serde(default)]
    pub quote: Option<String>,
}

fn sentence(text: &str) -> Result<String> {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match t.chars().count() {
        0 => Err(Error::invalid("Write what it is, in one sentence.")),
        n if n > LONG => {
            Err(Error::invalid("That is too long for one fact.").recovery("Keep it to one short sentence."))
        }
        _ => Ok(t),
    }
}
fn mark(kind: Kind, text: &str) -> String {
    hex::encode(Sha256::digest(format!("{kind:?}\n{}", words::flat(text))))
}
/// Where an origin's words stand: the message or document, and from where to where.
fn spot(o: &Origin) -> Option<(String, u32, u32)> {
    match o {
        Origin::Message { message_id, from, to, .. } => Some((message_id.clone(), *from, *to)),
        Origin::Document { file_id, path, from, to, .. } => {
            Some((file_id.clone().or_else(|| path.clone())?, *from, *to))
        }
        _ => None,
    }
}
fn taken_away(c: &Connection, ws: &str, kind: Kind, text: &str, o: &Origin) -> Result<bool> {
    let (id, from, to) = spot(o).map_or((None, 0, 0), |(i, a, b)| (Some(i), a, b));
    Ok(c.query_row(
        "SELECT EXISTS(SELECT 1 FROM profile_removed WHERE workspace_id=?1 AND (hash=?2 OR source_id=?3 AND from_at<?5 AND to_at>?4))",
        params![ws, mark(kind, text), id, from, to],
        |r| r.get(0),
    )?)
}
fn news(tx: &Tx, ws: &str, id: &str, what: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "plans", "profile", id, json!({ "what": what })))?;
    Ok(())
}
fn save(tx: &Tx, ws: &str, f: &Fact, conv: Option<&str>) -> Result<()> {
    tx.execute(
        "INSERT INTO profile_facts(id,workspace_id,kind,text,value,origin,settled_at,conversation_id,created_at,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
         ON CONFLICT(id) DO UPDATE SET kind=?3, text=?4, value=?5, origin=?6, settled_at=?7, updated_at=?10",
        params![
            f.id, ws, enum_str(&f.kind)?, f.text,
            f.value.as_ref().map(serde_json::to_string).transpose()?,
            serde_json::to_string(&f.origin)?, f.settled_at, conv, f.created_at, f.updated_at
        ],
    )?;
    Ok(())
}

/// Where the words of one thing learnt really stand. The second is why it is only a guess.
async fn origin(
    c: &Ctx,
    conv: Option<&str>,
    t: &Told,
    value: Option<&Value>,
) -> Result<(Origin, Option<Ms>)> {
    let guess = |why: Doubt| Ok((Origin::Guess { why }, None));
    let Some(quote) = t.quote.as_deref().map(str::trim).filter(|q| !q.is_empty()) else {
        return guess(Doubt::NobodySaidIt);
    };
    let (o, at) = if let Some(file) = &t.file {
        let Some(w) = said::in_document(c, file, quote).await? else {
            return guess(Doubt::NotInDocument);
        };
        if t.kind.wish() {
            return guess(Doubt::DocumentCannotKnow);
        }
        let (from, to, page) = (w.place.from, w.place.to, w.place.page);
        (
            Origin::Document {
                file_id: w.file_id,
                path: w.path,
                name: w.name,
                page,
                quote: quote.into(),
                from,
                to,
            },
            None,
        )
    } else {
        let Some(s) = said::by_owner(c, conv, t.message_id.as_deref(), quote).await? else {
            return guess(Doubt::NotTheirWords);
        };
        let o = Origin::Message {
            message_id: s.message_id,
            conversation_id: s.conversation_id,
            quote: quote.into(),
            from: s.place.from,
            to: s.place.to,
        };
        (o, Some(s.at))
    };
    // A number the words do not hold was made up on the way, however real the words are.
    let heard = words::said_numbers(quote);
    let mut stated = words::numbers(&t.text);
    match value {
        Some(Value::Money { money, .. }) => _ = stated.insert(crate::figures::as_number(money)),
        Some(Value::Hours { a_week }) => {
            let n = words::whole((*a_week).into());
            if words::daily(quote) != Some(n) {
                stated.insert(n);
            }
        }
        None => {}
    }
    if !stated.is_subset(&heard) {
        return guess(Doubt::NumberNotSaid);
    }
    Ok((o, at))
}

async fn learn(c: &Ctx, i: Learn) -> Result<Learnt> {
    let ws = c.workspace()?.to_string();
    if i.facts.is_empty() || i.facts.len() > 40 {
        return Err(Error::invalid("Give between one and forty facts at a time."));
    }
    let conv = said::conversation(c).await;
    let home = currency(c, &ws)?;
    let (mut facts, mut notes) = (vec![], vec![]);
    for t in i.facts {
        let text = match sentence(&t.text) {
            Ok(x) => x,
            Err(e) => {
                notes.push(format!("Not kept: {}", e.message));
                continue;
            }
        };
        if let Some(what) = sensitive::found(&text) {
            notes.push(format!(
                "Not kept, because it tells about {what}: leave that out, and say only what matters for work."
            ));
            continue;
        }
        let value = match t.value.as_ref().map_or(Ok(None), |v| v.read(&home)) {
            Ok(v) => v,
            Err(e) => {
                notes.push(format!("Not kept, \"{text}\": {}", e.message));
                continue;
            }
        };
        let (mut o, at) = origin(c, conv.as_deref(), &t, value.as_ref()).await?;
        if let Origin::Message { quote, .. } | Origin::Document { quote, .. } = &o
            && sensitive::found(quote).is_some()
        {
            o = Origin::Guess { why: Doubt::Private };
        }
        if let Origin::Guess { why } = &o {
            notes.push(format!("\"{text}\" is kept as a guess. {}", why.note()));
        }
        let kept = c.write(|tx| keep(tx, &ws, conv.as_deref(), &t, &text, value.clone(), o.clone(), at))?;
        match kept {
            Ok(f) => facts.push(f),
            Err(why) => notes.push(format!("Not kept, \"{text}\": {why}")),
        }
    }
    Ok(Learnt { facts, notes })
}

/// Put one thing learnt beside what is known, or say why it stays out.
#[allow(clippy::too_many_arguments)]
fn keep(
    tx: &Tx,
    ws: &str,
    conv: Option<&str>,
    t: &Told,
    text: &str,
    value: Option<Value>,
    origin: Origin,
    said_at: Option<Ms>,
) -> Result<std::result::Result<Fact, String>> {
    if taken_away(tx, ws, t.kind, text, &origin)? {
        return Ok(Err("the person took this away before. Ask them if it matters.".into()));
    }
    let known = all(tx, ws)?;
    let guess = matches!(origin, Origin::Guess { .. });
    let like = known.iter().find(|f| f.kind == t.kind && words::flat(&f.text) == words::flat(text));
    let old = match &t.replaces {
        Some(id) => Some(known.iter().find(|f| f.id == *id).ok_or_else(|| Error::not_found("fact", id))?),
        None => like.or_else(|| known.iter().find(|f| t.kind.single() && f.kind == t.kind)),
    };
    if let Some(f) = old {
        if f.settled_at.is_some_and(|at| said_at.is_none_or(|s| s <= at)) {
            return Ok(Err(format!(
                "the person settled \"{}\" themselves. Only something they say after that changes it.",
                f.text
            )));
        }
        if guess && !f.guess() {
            return Ok(Err(format!("\"{}\" is known, and a guess does not change it.", f.text)));
        }
    } else if known.len() >= MOST {
        return Ok(Err("there are enough facts already. Replace one that no longer holds.".into()));
    }
    let f = Fact {
        id: old.map_or_else(|| new_id("fact"), |f| f.id.clone()),
        kind: t.kind,
        text: text.into(),
        value: value.or_else(|| old.filter(|f| f.text == text).and_then(|f| f.value.clone())),
        origin,
        settled_at: None,
        created_at: old.map_or(tx.now, |f| f.created_at),
        updated_at: tx.now,
    };
    save(tx, ws, &f, conv)?;
    news(tx, ws, &f.id, "learnt")?;
    Ok(Ok(f))
}

pub fn currency(c: &Ctx, ws: &str) -> Result<String> {
    c.read(|db| Ok(chausar_kernel::base::workspace(db, ws)?.currency))
}

fn correct(tx: &Tx, ws: &str, i: &FactCorrect, value: Option<Value>) -> Result<Fact> {
    let old = i.id.as_deref().map(|id| get(tx, ws, id)).transpose()?;
    let text = match (&i.text, &old) {
        (Some(t), _) => sentence(t)?,
        (None, Some(f)) => f.text.clone(),
        (None, None) => return Err(Error::invalid("Write what it is, in one sentence.")),
    };
    let kind = i
        .kind
        .or(old.as_ref().map(|f| f.kind))
        .ok_or_else(|| Error::invalid("Say what kind of thing it is."))?;
    if old.is_none() && all(tx, ws)?.len() >= MOST {
        return Err(
            Error::invalid("There are enough facts already.").recovery("Remove one that no longer holds.")
        );
    }
    // Changed words no longer rest on what the old ones were read from, nor does an old number.
    let same = old.as_ref().is_some_and(|f| f.text == text && f.kind == kind);
    let f = Fact {
        id: old.as_ref().map_or_else(|| new_id("fact"), |f| f.id.clone()),
        kind,
        value: value.or_else(|| old.as_ref().filter(|_| same).and_then(|f| f.value.clone())),
        text,
        origin: match &old {
            Some(f) if same && i.value.is_none() && !f.guess() => f.origin.clone(),
            _ => Origin::Person,
        },
        settled_at: Some(tx.now),
        created_at: old.as_ref().map_or(tx.now, |f| f.created_at),
        updated_at: tx.now,
    };
    save(tx, ws, &f, None)?;
    // One that takes the place of others of its kind.
    if kind.single() {
        tx.execute(
            "DELETE FROM profile_facts WHERE workspace_id=? AND kind=? AND id<>?",
            params![ws, enum_str(&kind)?, f.id],
        )?;
    }
    news(tx, ws, &f.id, "corrected")?;
    Ok(f)
}

fn remove(tx: &Tx, ws: &str, id: &str) -> Result<()> {
    let f = get(tx, ws, id)?;
    let (source, from, to) =
        spot(&f.origin).map_or((None, None, None), |(i, a, b)| (Some(i), Some(a), Some(b)));
    tx.execute(
        "INSERT INTO profile_removed(id,workspace_id,source_id,from_at,to_at,hash,at) VALUES(?,?,?,?,?,?,?)",
        params![new_id("gone"), ws, source, from, to, mark(f.kind, &f.text), tx.now],
    )?;
    tx.execute("DELETE FROM profile_facts WHERE id=?", [id])?;
    news(tx, ws, id, "removed")
}

pub(crate) fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("profile.get", "What we know about you")
            .describe("What Chausar knows about the person it works for, for advice on how to earn: skills, interests, experience, time, place, means, income goal and the rest, each with where it comes from. `unknown` says what would change the advice and nobody has said yet."),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            let facts = c.read(|db| all(db, &ws))?;
            let has = |k: &[Kind]| facts.iter().any(|f| k.contains(&f.kind) && !f.guess());
            let mut unknown = vec![];
            for (kinds, ask) in [
                (&[Kind::Skill, Kind::Experience][..], Kind::Skill),
                (&[Kind::Time][..], Kind::Time),
                (&[Kind::IncomeGoal][..], Kind::IncomeGoal),
                (&[Kind::Means][..], Kind::Means),
                (&[Kind::Network, Kind::Place][..], Kind::Network),
                (&[Kind::Interest][..], Kind::Interest),
                (&[Kind::Constraint, Kind::Risk][..], Kind::Constraint),
            ] {
                if !has(kinds) {
                    unknown.push(ask);
                }
            }
            Ok(Profile { facts, unknown })
        },
    );
    o.add(
        Op::write("profile.learn", "Note something about you")
            .describe("Keep facts about the person while advising them on how to earn. Give the exact words each rests on (`quote`), from what they said in this conversation or from a document (`file`). Words that are not really there make it a guess, and the person sees it as one. Leave out age, religion, health, family and identity numbers."),
        |c: Ctx, i: Learn| async move { learn(&c, i).await },
    );
    o.add(
        Op::write("profile.correct", "Correct what we know about you")
            .describe("Write, change or confirm a fact about yourself. It outranks everything else.")
            .ui_only(),
        |c: Ctx, i: FactCorrect| async move {
            let ws = c.workspace()?.to_string();
            let home = currency(&c, &ws)?;
            let value = i.value.as_ref().map_or(Ok(None), |v| v.read(&home))?;
            c.write(|tx| correct(tx, &ws, &i, value))
        },
    );
    o.add(
        Op::write("profile.clear", "Forget everything about you")
            .describe("Take away everything Chausar noted about you for finding work. What was advised stays until you put it aside.")
            .ui_only(),
        |c: Ctx, _: chausar_kernel::Empty| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                tx.execute("DELETE FROM profile_facts WHERE workspace_id=?", [&ws])?;
                tx.execute("DELETE FROM profile_removed WHERE workspace_id=?", [&ws])?;
                news(tx, &ws, &ws, "cleared")
            })?;
            Ok(DONE)
        },
    );
    o.add(
        Op::write("profile.remove", "Forget a fact about you")
            .describe("Take away something known about the person. An agent gives the person's own words asking for it."),
        |c: Ctx, i: FactRemove| async move {
            let ws = c.workspace()?.to_string();
            if !matches!(c.actor, chausar_kernel::Actor::Owner) {
                let conv = said::conversation(&c).await;
                let asked = match i.quote.as_deref() {
                    Some(q) => said::by_owner(&c, conv.as_deref(), None, q).await?.is_some(),
                    None => false,
                };
                if !asked {
                    return Err(Error::invalid("The person has not asked for that in those words.").recovery("Quote what they said, or leave it as it is."));
                }
            }
            c.write(|tx| remove(tx, &ws, &i.id))?;
            Ok(DONE)
        },
    );
}
