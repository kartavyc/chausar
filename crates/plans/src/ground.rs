//! What advice stands on: claims with a page or file that was really opened and says so, figures that
//! name where each number comes from, and sentences that state nothing else. Options and plans go
//! through the same checks.

use crate::figures::{Basis, Figures, Sums, Wants};
use crate::honest::{self, Traced};
use crate::profile::Fact;
use crate::said::{self, Opened};
use crate::words;
use chausar_kernel::{Ctx, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Something said about the world, and where it stands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
#[schemars(rename = "PlanClaim")]
pub struct Claim {
    /// What it says, in one sentence of your own.
    pub text: String,
    /// The page's address, or a file's id or path. It counts only if it was opened in this conversation.
    pub source: String,
    /// The words on it that say so, copied exactly.
    pub quote: String,
    /// The page's or file's name. Filled in by Chausar.
    pub title: String,
    /// The words were found on it. False: it was opened, and what it says could not be checked.
    /// Filled in by Chausar.
    pub checked: bool,
}

/// Check claims against what the conversation opened. What was checked before stays checked.
pub async fn claims(
    c: &Ctx,
    conv: Option<&str>,
    given: &[Claim],
    before: &[Claim],
    problems: &mut Vec<String>,
) -> Result<Vec<Claim>> {
    let mut out: Vec<Claim> = vec![];
    let mut opened: Option<Vec<Opened>> = None;
    if given.len() > 20 {
        problems.push("Claims: twenty are enough. Keep those that matter.".into());
        return Ok(out);
    }
    for g in given {
        let (text, quote) = (g.text.trim(), g.quote.trim());
        let name = format!("The claim \"{}\"", short(text));
        if text.is_empty() || g.source.trim().is_empty() {
            problems.push(format!("{name}: give what it says and the page or file it stands on."));
            continue;
        }
        let same = |b: &&Claim| b.text == text && b.source == g.source && b.quote == quote;
        if let Some(b) = before.iter().find(same) {
            out.push(b.clone());
            continue;
        }
        if opened.is_none() {
            opened = Some(match conv {
                Some(id) => said::opened(c, id).await?,
                None => vec![],
            });
        }
        let Some(o) = said::which(opened.as_deref().unwrap_or_default(), g.source.trim()) else {
            problems.push(format!("{name}: nobody opened {} in this conversation. Open it and read it first, or leave the claim out.", g.source.trim()));
            continue;
        };
        let stated = words::numbers(text);
        let checked = match &o.text {
            Some(t) if words::find(t, quote).is_some() => true,
            Some(_) => {
                problems.push(format!(
                    "{name}: \"{}\" does not stand on that page. Copy the words exactly.",
                    short(quote)
                ));
                continue;
            }
            None if stated.is_empty() => false,
            None => {
                problems.push(format!("{name}: it gives a number, and Chausar has not read that page itself. Read it with web.fetch or browser.read, then give it again."));
                continue;
            }
        };
        if checked && !stated.is_subset(&words::said_numbers(quote)) {
            problems.push(format!("{name}: it gives a number the quoted words do not."));
            continue;
        }
        out.push(Claim {
            text: text.into(),
            source: o
                .url
                .clone()
                .or_else(|| o.file_id.clone())
                .or_else(|| o.path.clone())
                .unwrap_or_else(|| g.source.clone()),
            quote: quote.into(),
            title: o.title.clone(),
            checked,
        });
    }
    Ok(out)
}

/// Check what each assumption names as its ground. One that does not hold is an estimate, and said so.
/// What the person types into the figures is their word and needs no fact (`by_hand`); it stays theirs
/// until that number changes (`before`).
pub fn figures(
    f: &mut Figures,
    claims: &[Claim],
    facts: &[Fact],
    before: Option<&Figures>,
    by_hand: bool,
) -> Result<Vec<String>> {
    let mut notes = vec![];
    let was = before.map(Figures::grounds).transpose()?.unwrap_or_default();
    let held: Vec<(String, Option<String>)> = f
        .grounds()?
        .into_iter()
        .map(|(name, n, g)| {
            let wrong = match g.basis {
                Basis::Estimate => None,
                Basis::Source => {
                    let c = g.claim.and_then(|i| claims.get((i as usize).checked_sub(1)?));
                    match c {
                        None => Some("it names none of the claims"),
                        Some(c) if !c.checked || !crate::figures::says(&c.quote, n) => {
                            Some("the words of that claim do not give this number")
                        }
                        Some(_) => None,
                    }
                }
                Basis::Person if g.fact.is_none() && (by_hand || was.contains(&(name.clone(), n, g))) => None,
                Basis::Person => match g.fact.as_ref().and_then(|id| facts.iter().find(|x| x.id == *id)) {
                    None => Some("it names no fact about the person"),
                    Some(x) if !x.says(n) => Some("the person has not said this number"),
                    Some(_) => None,
                },
            };
            let note = wrong.map(|w| format!("Figures: {name} is shown as an estimate, because {w}."));
            (name, note)
        })
        .collect();
    for (g, (_, note)) in f.grounds_mut().into_iter().zip(held) {
        if let Some(n) = note {
            g.basis = Basis::Estimate;
            notes.push(n);
        }
        match g.basis {
            Basis::Estimate => (g.claim, g.fact) = (None, None),
            Basis::Source => g.fact = None,
            Basis::Person => g.claim = None,
        }
    }
    Ok(notes)
}

/// Everything the sentences may state a figure from.
pub fn traced(
    claims: &[Claim],
    facts: &[Fact],
    figures: Option<&Figures>,
    sums: Option<&Sums>,
) -> Result<Traced> {
    let mut t = Traced::default();
    claims.iter().filter(|c| c.checked).for_each(|c| t.text(&c.quote));
    facts.iter().for_each(|f| f.trace(&mut t));
    if let Some(f) = figures {
        t.money(&f.money(&f.price.amount)?);
        for c in f.costs_each.iter().chain(&f.costs_monthly).chain(&f.costs_start) {
            t.money(&f.money(&c.amount)?);
        }
    }
    if let Some(s) = sums {
        s.trace(&mut t);
    }
    Ok(t)
}

/// The words that stand beside the numbers.
pub fn beside(f: &Figures) -> Vec<&str> {
    let costs = || f.costs_each.iter().chain(&f.costs_monthly).chain(&f.costs_start);
    let whys = [&f.price.on, &f.customers.on, &f.hours_each.on]
        .into_iter()
        .chain(f.hours_other.as_ref().map(|h| &h.on));
    let whys = whys.chain(costs().map(|c| &c.on)).filter_map(|g| g.why.as_deref());
    costs().map(|c| c.what.as_str()).chain(whys).collect()
}

/// Sentences by the part they stand in.
pub type Sentences<'a> = Vec<(String, &'a str)>;

/// Checks every kept sentence: no promise, no praise, no figure from nowhere, no address outside the
/// claims, and none so long that nobody reads it.
pub fn sentences(texts: &Sentences, claims: &[Claim], traced: &Traced, problems: &mut Vec<String>) {
    problems.extend(honest::problems(texts.iter().cloned(), traced));
    problems.extend(honest::problems(
        claims.iter().map(|c| (format!("The claim \"{}\"", short(&c.text)), c.text.as_str())),
        traced,
    ));
    for (part, t) in texts {
        let n = t.chars().count();
        if n > 900 {
            problems.push(format!("{part}: {n} characters. Say it in a few short sentences."));
        }
        let low = t.to_lowercase();
        if low.contains("http://") || low.contains("https://") || low.contains("www.") {
            problems.push(format!("{part}: addresses belong in the claims, where they are checked."));
        }
    }
}

/// The facts named, which must be there and not all be guesses.
pub fn reasons(ids: &[String], facts: &[Fact], problems: &mut Vec<String>) -> Vec<String> {
    let ids: Vec<String> = ids.iter().collect::<BTreeSet<_>>().into_iter().cloned().collect();
    let known: Vec<&Fact> = ids.iter().filter_map(|i| facts.iter().find(|f| f.id == *i)).collect();
    if let Some(no) = ids.iter().find(|i| !facts.iter().any(|f| f.id == **i)) {
        problems.push(format!("Why this person: there is no fact {no}. Take the ids from profile.get."));
    } else if known.is_empty() {
        problems
            .push("Why this person: name at least one fact about them (`facts`), from profile.get.".into());
    } else if known.iter().all(|f| f.guess()) {
        problems.push("Why this person: it rests only on guesses about them. Ask them first.".into());
    }
    known.into_iter().map(|f| f.id.clone()).collect()
}

/// The sums with what they are held against.
pub fn sums(f: &Figures, w: &Wants, problems: &mut Vec<String>) -> Option<Sums> {
    f.work_out(w).map_err(|e| problems.push(format!("Figures: {}", e.message))).ok()
}

pub fn short(t: &str) -> String {
    if t.chars().count() <= 60 { t.into() } else { format!("{}...", t.chars().take(57).collect::<String>()) }
}
