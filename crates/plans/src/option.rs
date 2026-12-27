//! Ways to earn, honest about money, time and what speaks against each. A model proposes; code checks
//! the claims, works out the sum and keeps every version; the person doubts, chooses or puts aside.

mod ops;

use crate::figures::{Figures, Sums};
use crate::ground::{self, Claim};
use crate::playbook;
use crate::profile::{self, Fact};
use chausar_kernel::rusqlite::{self, Connection, OptionalExtension, params};
use chausar_kernel::{Ctx, Error, Ms, Result, enum_col, json_col};
pub(crate) use ops::{patched, register};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

chausar_kernel::machine! {
    /// A way to earn.
    OptionMachine: "way to earn" on "plan_options";
    states OptionState {
        Proposed = "proposed" ("A way to earn, to look at together."),
        Challenged = "challenged" ("You doubt something about it."),
        Revised = "revised" ("Changed after what you said."),
        Chosen = "chosen" ("You chose this one."),
        PutAside = "put_aside" ("Not for now."),
    }
    events OptionEvent {
        Challenge = "challenge", Revise = "revise", Choose = "choose", PutAside = "put_aside", Reconsider = "reconsider",
    }
    Proposed: Challenge => Challenged, Revise => Revised, Choose => Chosen, PutAside => PutAside;
    Challenged: Challenge => Challenged, Revise => Revised, Choose => Chosen, PutAside => PutAside;
    Revised: Challenge => Challenged, Revise => Revised, Choose => Chosen, PutAside => PutAside;
    Chosen: Challenge => Challenged, Revise => Revised, PutAside => PutAside, Reconsider => Proposed;
    PutAside: Reconsider => Proposed, Choose => Chosen;
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "PlanFirstMoney")]
pub struct FirstMoney {
    /// What is paid for first, and by whom.
    pub what: String,
    /// Weeks from starting until it could come in, counted honestly.
    pub weeks: u32,
}

/// One way to earn. Amounts of money belong in `figures` and `claims`; the sentences may repeat them
/// and may state no others.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanOptionBody")]
pub struct Body {
    /// A few plain words, such as "Evening physics for class 10".
    pub title: String,
    /// Who has the problem, and what it costs them.
    pub problem: String,
    /// What would be offered to them.
    pub offer: String,
    /// Why this person and not just anybody.
    pub why_you: String,
    /// The facts about them it rests on, by id from `profile.get`.
    pub facts: Vec<String>,
    /// How the very first customer is found.
    pub first_customer: String,
    pub first_money: FirstMoney,
    /// What it takes: the hours, the money and what has to be learnt.
    pub takes: String,
    /// What speaks against it. At least one thing, and the real one.
    pub against: Vec<String>,
    /// What would have to be true for it to work, so that it can be checked first.
    pub must_be_true: Vec<String>,
    pub figures: Figures,
    /// What is said about the market, each with the page or file it stands on.
    #[serde(default)]
    pub claims: Vec<Claim>,
    /// A ready-made way of working it can start from, by id from `market.search`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playbook: Option<String>,
}

/// Words the person said about one.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanOptionWords")]
pub struct Words {
    pub kind: WordsKind,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    /// The version it was said about.
    pub version: u32,
    pub at: Ms,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "PlanOptionWordsKind")]
pub enum WordsKind {
    Doubt,
    Choice,
    PutAside,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanOption")]
pub struct Way {
    pub id: String,
    pub state: OptionState,
    pub version: u32,
    pub body: Body,
    /// Worked out now, from the assumptions and what the person said they want.
    pub sums: Sums,
    /// The facts it names that still stand.
    pub facts: Vec<Fact>,
    /// What the playbook it names needs. Left out when it names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<playbook::Fit>,
    pub said: Vec<Words>,
    pub conversation_id: Option<String>,
    /// Why the latest version was made.
    pub why: String,
    pub created_at: Ms,
    pub updated_at: Ms,
}
/// One row with its current version.
pub struct Row {
    pub id: String,
    pub state: OptionState,
    pub version: u32,
    pub body: Body,
    pub why: String,
    /// When the current version was written.
    pub written_at: Ms,
    pub conversation_id: Option<String>,
    pub created_at: Ms,
    pub updated_at: Ms,
}
const ROW: &str = "SELECT o.*, v.body, v.why, v.at AS written_at FROM plan_options o JOIN plan_option_versions v ON v.option_id=o.id AND v.version=o.version";
fn load(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(Row {
        id: r.get("id")?,
        state: enum_col(r, "state")?,
        version: r.get("version")?,
        body: json_col(r, "body")?,
        why: r.get("why")?,
        written_at: r.get("written_at")?,
        conversation_id: r.get("conversation_id")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn row(c: &Connection, ws: &str, id: &str) -> Result<Row> {
    c.query_row(&format!("{ROW} WHERE o.workspace_id=? AND o.id=?"), [ws, id], load)
        .optional()?
        .ok_or_else(|| Error::not_found("way to earn", id))
}
fn rows(c: &Connection, ws: &str, conv: Option<&str>) -> Result<Vec<Row>> {
    let mut q = c.prepare_cached(&format!(
        "{ROW} WHERE o.workspace_id=?1 AND (?2 IS NULL OR o.conversation_id=?2) ORDER BY o.created_at, o.rowid"
    ))?;
    Ok(q.query_map(params![ws, conv], load)?.collect::<rusqlite::Result<_>>()?)
}
fn words_of(c: &Connection, id: &str) -> Result<Vec<Words>> {
    let mut q = c.prepare_cached("SELECT * FROM plan_option_words WHERE option_id=? ORDER BY at, id")?;
    Ok(q.query_map([id], |r| {
        Ok(Words {
            kind: enum_col(r, "kind")?,
            text: r.get("text")?,
            message_id: r.get("message_id")?,
            version: r.get("version")?,
            at: r.get("at")?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

async fn view(c: &Ctx, r: Row) -> Result<Way> {
    let ws = c.workspace()?.to_string();
    let (facts, said) = c.read(|db| Ok((profile::all(db, &ws)?, words_of(db, &r.id)?)))?;
    let sums = r.body.figures.work_out(&profile::wants(&facts))?;
    let fit = match &r.body.playbook {
        Some(id) => playbook::fit(c, id).await?,
        None => None,
    };
    Ok(Way {
        facts: facts.into_iter().filter(|f| r.body.facts.contains(&f.id)).collect(),
        id: r.id,
        state: r.state,
        version: r.version,
        body: r.body,
        sums,
        fit,
        said,
        conversation_id: r.conversation_id,
        why: r.why,
        created_at: r.created_at,
        updated_at: r.updated_at,
    })
}
pub async fn open(c: &Ctx, id: &str) -> Result<Way> {
    let ws = c.workspace()?.to_string();
    let r = c.read(|db| row(db, &ws, id))?;
    view(c, r).await
}

fn sentences(b: &Body) -> ground::Sentences<'_> {
    let mut t: ground::Sentences = vec![
        ("The title".into(), &b.title),
        ("The problem".into(), &b.problem),
        ("The offer".into(), &b.offer),
        ("Why this person".into(), &b.why_you),
        ("The first customer".into(), &b.first_customer),
        ("The first money".into(), &b.first_money.what),
        ("What it takes".into(), &b.takes),
    ];
    t.extend(b.against.iter().map(|s| ("Against it".into(), s.as_str())));
    t.extend(b.must_be_true.iter().map(|s| ("What must be true".into(), s.as_str())));
    t.extend(ground::beside(&b.figures).into_iter().map(|s| ("The figures".into(), s)));
    t
}

/// Check one way to earn. What comes back is what may be kept, with notes; or everything wrong at once.
async fn check(
    c: &Ctx,
    conv: Option<&str>,
    mut b: Body,
    before: &[Claim],
) -> Result<std::result::Result<(Body, Vec<String>), Vec<String>>> {
    let ws = c.workspace()?.to_string();
    let facts = c.read(|db| profile::all(db, &ws))?;
    let mut wrong = vec![];
    b.claims = ground::claims(c, conv, &b.claims, before, &mut wrong).await?;
    b.facts = ground::reasons(&b.facts, &facts, &mut wrong);
    let notes = ground::figures(&mut b.figures, &b.claims, &facts, None, false).unwrap_or_else(|e| {
        wrong.push(format!("Figures: {}", e.message));
        vec![]
    });
    let sums = ground::sums(&b.figures, &profile::wants(&facts), &mut wrong);
    for (part, text) in sentences(&b).iter().take(7) {
        if text.trim().is_empty() {
            wrong.push(format!("{part} is empty."));
        }
    }
    if b.title.chars().count() > 80 {
        wrong.push("The title: keep it to a few words.".into());
    }
    let enough = |l: &[String]| {
        l.iter().any(|s| s.split_whitespace().count() >= 3) && l.iter().all(|s| !s.trim().is_empty())
    };
    if !enough(&b.against) {
        wrong.push(
            "Against it: every way to earn has something that speaks against it. Say the real thing.".into(),
        );
    }
    if !enough(&b.must_be_true) {
        wrong.push("What must be true: name what would have to be so for this to work.".into());
    }
    if b.against.len() + b.must_be_true.len() > 16 {
        wrong.push("Against it and what must be true: keep those that matter.".into());
    }
    if b.first_money.weeks == 0 || b.first_money.weeks > 104 {
        wrong.push("The first money: say after how many weeks, from 1 to 104.".into());
    }
    if let Some(p) = &b.playbook
        && playbook::fit(c, p).await?.is_none()
    {
        wrong.push(format!(
            "The playbook: there is none called {p}. Take the id from market.search, or leave it out."
        ));
    }
    let traced = ground::traced(&b.claims, &facts, Some(&b.figures), sums.as_ref()).unwrap_or_default();
    ground::sentences(&sentences(&b), &b.claims, &traced, &mut wrong);
    Ok(if wrong.is_empty() { Ok((b, notes)) } else { Err(wrong) })
}
