//! Commercial terms. Each one is unset until the owner decides it, and anything that would state an
//! unset one is refused, with a flag asking the owner to decide.

use crate::db::{all, opt};
use chausar_kernel::rusqlite::{Connection, Row, params};
use chausar_kernel::{
    Actor, Code, Ctx, Empty, Error, Money, Ms, Op, Result, Role, Setup, enum_str, rusqlite,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Term {
    Price,
    InterviewPromise,
    Deadline,
    Guarantee,
    Refund,
    Renewal,
}
pub const TERMS: [Term; 6] =
    [Term::Price, Term::InterviewPromise, Term::Deadline, Term::Guarantee, Term::Refund, Term::Renewal];
impl Term {
    pub fn words(self) -> &'static str {
        match self {
            Term::Price => "the price",
            Term::InterviewPromise => "the number of interviews",
            Term::Deadline => "the time limit",
            Term::Guarantee => "the guarantee",
            Term::Refund => "the refund rule",
            Term::Renewal => "renewal",
        }
    }
    /// What may be said while the owner has not decided.
    pub fn neutral(self) -> &'static str {
        match self {
            Term::Price | Term::Refund | Term::Renewal => "A team member will explain this to you directly.",
            _ => "We work on your applications every week and show you what was done.",
        }
    }
}
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// The decision as data, one shape per term. Which shape goes with which term is checked: a price
/// for `price` and `renewal`'s `price`, `interviews` and `within_days` for `interview_promise`, and so on.
/// The words a candidate reads are only ever the owner's `sentence`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum TermValue {
    /// `price`: what the service costs.
    Price(Money),
    /// `interview_promise`: this many interviews within this many days.
    Interviews { interviews: u32, within_days: u32 },
    /// `refund`: this share of the price back, if asked within this many days.
    Refund { percent: u8, within_days: u32 },
    /// `renewal`: this price again every this many days.
    Renewal { price: Money, every_days: u32 },
    /// `deadline` and `guarantee`: a number of days.
    Days { days: u32 },
}
impl TermValue {
    /// Read a value for a term, refusing one of another term's shape.
    pub fn read(term: Term, v: &Value) -> Result<Self> {
        let wrong = || {
            let shape = match term {
                Term::Price => "{minor, currency}",
                Term::InterviewPromise => "{interviews, within_days}",
                Term::Refund => "{percent, within_days}",
                Term::Renewal => "{price: {minor, currency}, every_days}",
                Term::Deadline | Term::Guarantee => "{days}",
            };
            Error::invalid(format!("{} is given as {shape}.", capital(term.words())))
        };
        let keys: Vec<&str> =
            v.as_object().map(|m| m.keys().map(String::as_str).collect()).unwrap_or_default();
        let only = |want: &[&str]| keys.len() == want.len() && want.iter().all(|k| keys.contains(k));
        let fits = match term {
            Term::Price => only(&["minor", "currency"]),
            Term::InterviewPromise => only(&["interviews", "within_days"]),
            Term::Refund => only(&["percent", "within_days"]),
            Term::Renewal => only(&["price", "every_days"]),
            Term::Deadline | Term::Guarantee => only(&["days"]),
        };
        if !fits {
            return Err(wrong());
        }
        let t: TermValue = serde_json::from_value(v.clone()).map_err(|_| wrong())?;
        match &t {
            TermValue::Price(m) | TermValue::Renewal { price: m, .. } => {
                chausar_kernel::op::parse::<Money>(serde_json::to_value(m)?).map_err(|_| wrong())?;
            }
            TermValue::Refund { percent, .. } if *percent > 100 => return Err(wrong()),
            _ => {}
        }
        Ok(t)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TermRow {
    pub term: Term,
    pub is_set: bool,
    /// The decision as data, in the shape of its term.
    pub value: Option<TermValue>,
    /// The only sentence that may state it.
    pub sentence: Option<String>,
    pub set_at: Option<Ms>,
    /// Filled when it applies to one candidate only.
    pub candidate_id: Option<String>,
}
fn row(r: &Row) -> rusqlite::Result<TermRow> {
    let value: Option<String> = r.get("value")?;
    Ok(TermRow {
        term: chausar_kernel::enum_col(r, "term")?,
        is_set: value.is_some(),
        value: value.and_then(|v| serde_json::from_str(&v).ok()),
        sentence: r.get("sentence")?,
        set_at: r.get("at")?,
        candidate_id: r.get("candidate_id")?,
    })
}
/// The latest decision, the candidate's own before the general one. `None` means not decided.
pub fn current(c: &Connection, ws: &str, candidate: Option<&str>, term: Term) -> Result<Option<TermRow>> {
    let t = enum_str(&term)?;
    let of = |who: Option<&str>| {
        opt(
            c,
            "SELECT * FROM careers_terms WHERE workspace_id=? AND term=? AND candidate_id IS ? ORDER BY id DESC LIMIT 1",
            params![ws, t, who],
            row,
        )
    };
    if let Some(id) = candidate
        && let Some(r) = of(Some(id))?
        && r.is_set
    {
        return Ok(Some(r));
    }
    Ok(of(None)?.filter(|r| r.is_set))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TermSet {
    pub term: Term,
    /// In the shape of its term (see `TermValue`). Leave out both this and `sentence` to unset it again.
    pub value: Option<Value>,
    /// The exact sentence that may be used to state it.
    pub sentence: Option<String>,
    /// Only for this candidate.
    pub candidate_id: Option<String>,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct TermSay {
    pub term: Term,
    pub candidate_id: Option<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Said {
    /// Whether the owner has decided this term.
    pub is_set: bool,
    /// The words that may be used.
    pub text: String,
}

/// Wording for a term, or the neutral wording plus a flag for the owner.
pub fn say(ctx: &Ctx, term: Term, candidate: Option<&str>) -> Result<Said> {
    let ws = ctx.workspace()?.to_string();
    if let Some(t) = ctx.read(|c| current(c, &ws, candidate, term))?
        && let Some(s) = t.sentence
    {
        return Ok(Said { is_set: true, text: s });
    }
    ctx.write(|tx| flag_unset(tx, &ws, term))?;
    Ok(Said { is_set: false, text: term.neutral().into() })
}
pub fn flag_unset(tx: &chausar_kernel::Tx, ws: &str, term: Term) -> Result<()> {
    crate::flags::raise(
        tx,
        ws,
        None,
        "terms",
        &enum_str(&term)?,
        &format!("Something needed to state {}, and you have not decided it.", term.words()),
    )
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaymentAsk {
    pub candidate_id: String,
    /// The id of the payment record, if there is one.
    pub payment_id: Option<String>,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct PaymentAnswer {
    pub confirmed: bool,
    pub text: String,
}
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenewalAsk {
    pub candidate_id: String,
}

pub fn register(s: &mut Setup) {
    s.ops.add(Op::read("careers.terms", "Read the commercial terms").describe("Price, interview promise, time limit, guarantee, refund and renewal. An unset term must never be stated."), |c: Ctx, _: Empty| async move {
        let ws = c.workspace()?;
        c.read(|db| {
            let mut out: Vec<TermRow> = vec![];
            for t in TERMS {
                out.push(current(db, ws, None, t)?.unwrap_or(TermRow { term: t, is_set: false, value: None, sentence: None, set_at: None, candidate_id: None }));
            }
            out.extend(all(db, "SELECT * FROM careers_terms WHERE workspace_id=? AND candidate_id IS NOT NULL AND value IS NOT NULL AND id IN (SELECT max(id) FROM careers_terms GROUP BY candidate_id, term)", [ws], row)?);
            Ok(out)
        })
    });
    s.ops.add(Op::write("careers.terms_set", "Decide a commercial term").ui_only(), |c: Ctx, i: TermSet| async move {
        if !matches!(c.actor, Actor::Owner | Actor::Person { role: Role::Owner, .. }) {
            return Err(Error::new(Code::Denied, "Only the owner decides commercial terms."));
        }
        let ws = c.workspace()?.to_string();
        if i.value.is_some() != i.sentence.as_ref().is_some_and(|s| !s.trim().is_empty()) {
            return Err(Error::invalid("Give both the decision and the exact sentence that states it, or neither to unset it."));
        }
        let value = i.value.as_ref().map(|v| TermValue::read(i.term, v)).transpose()?;
        let who = c.actor.to_string();
        c.write(|tx| {
            tx.execute(
                "INSERT INTO careers_terms(workspace_id,candidate_id,term,value,sentence,set_by,at) VALUES(?,?,?,?,?,?,?)",
                params![ws, i.candidate_id, enum_str(&i.term)?, i.value.as_ref().map(Value::to_string), i.sentence.as_deref().map(str::trim), who, tx.now],
            )?;
            if i.value.is_some() {
                for id in crate::db::strings(tx, "SELECT id FROM careers_flags WHERE workspace_id=? AND state='open' AND key=?", [&ws, &format!("-:terms:{}", enum_str(&i.term)?)])? {
                    tx.advance::<crate::machines::FlagMachine>(&id, crate::machines::FlagEvent::Clear, Some("decided"))?;
                }
            }
            // Screens showing a term, or a sentence built on one, learn it changed.
            let term = enum_str(&i.term)?;
            let id = format!("{}:{term}", i.candidate_id.as_deref().unwrap_or("-"));
            tx.emit(chausar_kernel::NewEvent::new(&ws, "careers_terms", "changed", &id, json!({"term": term, "candidate_id": i.candidate_id, "is_set": i.value.is_some()})))?;
            Ok(TermRow { term: i.term, is_set: i.value.is_some(), value, sentence: i.sentence, set_at: Some(tx.now), candidate_id: i.candidate_id })
        })
    });
    s.ops.add(
        Op::write("careers.terms_say", "Get the approved wording for a commercial term").describe("Returns the owner's exact sentence, or neutral wording when the term is not decided. Never state a term in other words."),
        |c: Ctx, i: TermSay| async move { say(&c, i.term, i.candidate_id.as_deref()) },
    );
    s.ops.add(
        Op::write("careers.payment_check", "Check whether a candidate's payment arrived").describe("Confirms only from the payment provider's own record. What the candidate says, or a screenshot, is not proof."),
        |c: Ctx, i: PaymentAsk| async move {
            crate::access::check(&c, &i.candidate_id, "careers.payment_check")?;
            let ws = c.workspace()?.to_string();
            // Read with this module's own authority: the question is whether a receipt exists.
            let sys = c.clone().with_actor(Actor::system("careers"));
            let rec = match &i.payment_id {
                Some(id) => crate::db::maybe(&sys, "objects.get", json!({ "id": id })).await.ok().flatten(),
                None => None,
            };
            let name: String = c.read(|db| Ok(db.query_row("SELECT name FROM careers_candidates WHERE id=?", [&i.candidate_id], |r| r.get(0))?))?;
            let ok = rec.as_ref().is_some_and(|r| r["type"] == "payment" && r["state"] == "cleared" && r["fields"]["method"] == "payment_link" && r["fields"]["reference"].as_str().is_some_and(|p| !p.is_empty()));
            if ok {
                return Ok(PaymentAnswer { confirmed: true, text: "The payment provider confirms this payment.".into() });
            }
            c.write(|tx| crate::flags::raise(tx, &ws, Some(&i.candidate_id), "money", "payment_claim", &format!("{name} says they paid, and the payment provider has no record of it.")))?;
            Ok(PaymentAnswer { confirmed: false, text: "We have not received a confirmation from the payment provider yet. A team member will check.".into() })
        },
    );
    s.ops.add(
        Op::write("careers.renewal_check", "See whether a renewal may be raised")
            .describe("Renewals stay off until the owner decides the renewal terms."),
        |c: Ctx, i: RenewalAsk| async move {
            crate::access::check(&c, &i.candidate_id, "careers.renewal_check")?;
            say(&c, Term::Renewal, Some(&i.candidate_id))
        },
    );
}
