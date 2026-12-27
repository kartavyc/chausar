//! What we know about the person: facts of one sentence, each with where it comes from. Their own
//! words, a document with the place in it, or a guess that is shown as one. What the person corrects
//! outranks everything but their own later words.

mod learn;

use crate::figures::Wants;
use crate::words;
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension};
use chausar_kernel::{Error, Money, Ms, Result, enum_col, json_col};
pub(crate) use learn::register;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProfileKind")]
pub enum Kind {
    Skill,
    Interest,
    Experience,
    /// Something they have that work can use: a shop, a car, a list of readers.
    Asset,
    /// What they earn today, and from what.
    Revenue,
    /// What they want to earn.
    IncomeGoal,
    /// Hours they can give.
    Time,
    Place,
    /// Something that rules a way out.
    Constraint,
    /// People and places they can reach.
    Network,
    /// Money and tools they can put in.
    Means,
    /// How much they are willing to risk.
    Risk,
}
impl Kind {
    /// There is one of it at a time; a newer one takes its place.
    fn single(self) -> bool {
        matches!(self, Kind::IncomeGoal | Kind::Time | Kind::Place | Kind::Risk)
    }
    /// Only the person can say what they want. A document says what was so when it was written.
    fn wish(self) -> bool {
        matches!(self, Kind::IncomeGoal | Kind::Time | Kind::Risk | Kind::Means | Kind::Constraint)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProfileEvery")]
pub enum Every {
    Once,
    Hour,
    Day,
    Week,
    Month,
    Year,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "ProfileValue")]
pub enum Value {
    Money { money: Money, every: Every },
    Hours { a_week: u32 },
}

/// Where a fact comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[schemars(rename = "ProfileOrigin")]
pub enum Origin {
    /// They wrote it on the page about them, or said it is right.
    Person,
    Message {
        message_id: String,
        conversation_id: String,
        quote: String,
        #[serde(default)]
        from: u32,
        #[serde(default)]
        to: u32,
    },
    Document {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        name: String,
        /// The page or slide the words are on, when the document has them.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        page: Option<u32>,
        quote: String,
        #[serde(default)]
        from: u32,
        #[serde(default)]
        to: u32,
    },
    /// Nobody said it. Shown as a guess until the person says whether it is right.
    Guess { why: Doubt },
}
/// Why a fact is only a guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "ProfileDoubt")]
pub enum Doubt {
    NobodySaidIt,
    /// The words given are not in what the person said.
    NotTheirWords,
    NotInDocument,
    /// A document does not say what somebody wants today.
    DocumentCannotKnow,
    /// The words are real; the number is not in them.
    NumberNotSaid,
    /// The words also say something private.
    Private,
}
impl Doubt {
    fn note(self) -> &'static str {
        match self {
            Doubt::NobodySaidIt => "No words were given for it.",
            Doubt::NotTheirWords => "They have not said it in those words here.",
            Doubt::NotInDocument => "Those words are not in the document.",
            Doubt::DocumentCannotKnow => "A document does not say what they want today. Ask them.",
            Doubt::NumberNotSaid => "The words quoted do not give that number.",
            Doubt::Private => "The words quoted also say something private. Quote only the part about work.",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "ProfileFact")]
pub struct Fact {
    pub id: String,
    pub kind: Kind,
    /// One sentence.
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    pub origin: Origin,
    /// When the person wrote, corrected or confirmed it here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<Ms>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
impl Fact {
    pub fn guess(&self) -> bool {
        matches!(self.origin, Origin::Guess { .. })
    }
    /// Every sentence in it a figure can be traced to. A guess is nobody's word.
    pub fn trace(&self, t: &mut crate::honest::Traced) {
        if self.guess() {
            return;
        }
        t.text(&self.text);
        if let Origin::Message { quote, .. } | Origin::Document { quote, .. } = &self.origin {
            t.text(quote);
        }
        if let Some(Value::Money { money, .. }) = &self.value {
            t.money(money);
        }
    }
    /// Whether it states this number.
    pub fn says(&self, n: words::Num) -> bool {
        let mut t = crate::honest::Traced::default();
        self.trace(&mut t);
        let hours = matches!(self.value, Some(Value::Hours { a_week }) if words::whole(a_week.into()) == n);
        t.has(n) || hours && !self.guess()
    }
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Fact> {
    Ok(Fact {
        id: r.get("id")?,
        kind: enum_col(r, "kind")?,
        text: r.get("text")?,
        value: r.get::<_, Option<String>>("value")?.and_then(|v| serde_json::from_str(&v).ok()),
        origin: json_col(r, "origin")?,
        settled_at: r.get("settled_at")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn all(c: &Connection, ws: &str) -> Result<Vec<Fact>> {
    let mut q =
        c.prepare_cached("SELECT * FROM profile_facts WHERE workspace_id=? ORDER BY created_at, id")?;
    Ok(q.query_map([ws], load)?.collect::<rusqlite::Result<_>>()?)
}
pub fn get(c: &Connection, ws: &str, id: &str) -> Result<Fact> {
    c.query_row("SELECT * FROM profile_facts WHERE workspace_id=? AND id=?", [ws, id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("fact", id))
}

/// What the sums are held against: only what the person said or agreed to.
pub fn wants(facts: &[Fact]) -> Wants {
    let mut w = Wants::default();
    for f in facts.iter().filter(|f| !f.guess()) {
        match (f.kind, &f.value) {
            (Kind::IncomeGoal, Some(Value::Money { money, every })) => {
                let a_month = match every {
                    Every::Month => Some(money.minor),
                    Every::Week => Some(money.minor.saturating_mul(52) / 12),
                    Every::Year => Some(money.minor / 12),
                    _ => None,
                };
                w.income = a_month.and_then(|m| Money::new(m, &money.currency).ok()).or(w.income);
            }
            (Kind::Time, Some(Value::Hours { a_week })) => w.hours = Some(*a_week),
            _ => {}
        }
    }
    w
}
