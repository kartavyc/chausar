//! What may be done with ways to earn.

use super::{Body, OptionEvent, OptionMachine, OptionState, Way, WordsKind, check, open, row, rows, view};
use crate::diff::{self, Change};
use crate::figures::Sums;
use crate::{profile, said};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{Actor, ById, Ctx, Error, NewEvent, Op, Result, Setup, Tx, json_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OptionsPropose {
    pub options: Vec<Body>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OptionsProposed {
    pub options: Vec<Way>,
    /// What was kept differently from how it was given.
    pub notes: Vec<String>,
    /// Those that were not kept, each with everything that is wrong with it.
    pub refused: Vec<Refused>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "PlanOptionRefused")]
pub struct Refused {
    pub title: String,
    pub problems: Vec<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct OptionsList {
    /// Only those of one conversation.
    pub conversation_id: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OptionRevise {
    pub id: String,
    /// The parts that change, each whole, with the names `options.propose` uses. `figures` may name
    /// only the assumptions that change.
    pub changes: serde_json::Map<String, Value>,
    /// What they said or what was found that changed it.
    pub why: String,
}
/// What the person said about one of the ways to earn.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct OptionSay {
    pub id: String,
    /// Their words. From an agent they must be words the person really wrote here, copied exactly.
    pub words: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OptionChangesAsk {
    pub id: String,
    /// The version before the current one when left out.
    #[serde(default)]
    pub from: Option<u32>,
    #[serde(default)]
    pub to: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct OptionChanges {
    pub from: u32,
    pub to: u32,
    pub why: String,
    pub changes: Vec<Change>,
    pub before: Sums,
    pub after: Sums,
}

fn news(tx: &Tx, ws: &str, id: &str, conv: Option<&str>, what: &str) -> Result<()> {
    tx.emit(NewEvent::new(ws, "plans", "option", id, json!({ "what": what, "conversation_id": conv })))?;
    Ok(())
}
fn version(tx: &Tx, ws: &str, id: &str, n: u32, b: &Body, why: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO plan_option_versions(option_id,version,workspace_id,body,why,actor,at) VALUES(?,?,?,?,?,?,?)",
        params![id, n, ws, serde_json::to_string(b)?, why, tx.actor().to_string(), tx.now],
    )?;
    Ok(())
}

async fn propose(c: &Ctx, i: OptionsPropose) -> Result<OptionsProposed> {
    let ws = c.workspace()?.to_string();
    if i.options.is_empty() || i.options.len() > 5 {
        return Err(Error::invalid(
            "Propose one to five ways to earn at a time. Two or three are usually right.",
        ));
    }
    let conv = said::conversation(c).await;
    let (mut kept, mut notes, mut refused) = (vec![], vec![], vec![]);
    for b in i.options {
        let title = b.title.trim().to_string();
        let twin = c.read(|db| {
            let all = rows(db, &ws, conv.as_deref())?;
            Ok(all.into_iter().find(|r| r.body.title.eq_ignore_ascii_case(&title)).map(|r| r.id))
        })?;
        if let Some(id) = twin {
            let problems = vec![format!("It is there already, as {id}. Change it with options.revise.")];
            refused.push(Refused { title, problems });
            continue;
        }
        match check(c, conv.as_deref(), b, &[]).await? {
            Ok((b, n)) => {
                notes.extend(n.into_iter().map(|n| format!("{title}: {n}")));
                let id = new_id("way");
                c.write(|tx| {
                    tx.execute(
                        "INSERT INTO plan_options(id,workspace_id,state,version,title,conversation_id,created_at,updated_at) VALUES(?1,?2,'proposed',1,?3,?4,?5,?5)",
                        params![id, ws, b.title, conv, tx.now],
                    )?;
                    version(tx, &ws, &id, 1, &b, "")?;
                    news(tx, &ws, &id, conv.as_deref(), "proposed")
                })?;
                kept.push(open(c, &id).await?);
            }
            Err(problems) => refused.push(Refused { title, problems }),
        }
    }
    if kept.is_empty() {
        let all =
            refused.iter().map(|r| format!("\"{}\": {}", r.title, r.problems.join(" "))).collect::<Vec<_>>();
        return Err(Error::invalid(format!("None of these can be shown yet. {}", all.join("\n"))));
    }
    Ok(OptionsProposed { options: kept, notes, refused })
}

/// The body with some parts changed. An unknown part is a mistake and said so.
pub fn patched<T: Serialize + serde::de::DeserializeOwned>(
    old: &T,
    changes: &serde_json::Map<String, Value>,
) -> Result<T> {
    let mut v = serde_json::to_value(old)?;
    let parts = v.as_object_mut().ok_or_else(|| Error::internal("a body is not an object"))?;
    for (k, new) in changes {
        match (parts.get_mut(k), new) {
            // One assumption, or one list of things to create, may be named by itself.
            (Some(Value::Object(f)), Value::Object(n)) if matches!(k.as_str(), "figures" | "parts") => {
                f.extend(n.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            _ => _ = parts.insert(k.clone(), new.clone()),
        }
    }
    let out: T = chausar_kernel::op::parse(v)?;
    let names = serde_json::to_value(&out)?;
    if let Some(k) = changes.iter().find(|(k, v)| names.get(*k).is_none() && !v.is_null()).map(|(k, _)| k) {
        return Err(Error::invalid(format!("There is no part called \"{k}\".")));
    }
    Ok(out)
}

async fn revise(c: &Ctx, i: OptionRevise) -> Result<OptionsProposed> {
    let ws = c.workspace()?.to_string();
    let conv = said::conversation(c).await;
    let old = c.read(|db| row(db, &ws, &i.id))?;
    if i.why.trim().is_empty() {
        return Err(Error::invalid("Say why it changes."));
    }
    let b: Body = patched(&old.body, &i.changes)?;
    let (b, notes) = match check(c, conv.as_deref(), b, &old.body.claims).await? {
        Ok(x) => x,
        Err(problems) => return Err(Error::invalid(format!("Not changed. {}", problems.join(" ")))),
    };
    if b == old.body {
        return Err(Error::invalid("Nothing in it would change."));
    }
    c.write(|tx| {
        let now = row(tx, &ws, &i.id)?;
        if now.version != old.version {
            return Err(Error::conflict("It changed while you were working on it. Look at it again."));
        }
        let n = old.version + 1;
        version(tx, &ws, &i.id, n, &b, i.why.trim())?;
        tx.execute(
            "UPDATE plan_options SET version=?, title=?, updated_at=? WHERE id=?",
            params![n, b.title, tx.now, i.id],
        )?;
        if now.state == OptionState::PutAside {
            tx.advance::<OptionMachine>(&i.id, OptionEvent::Reconsider, None)?;
        }
        tx.advance::<OptionMachine>(&i.id, OptionEvent::Revise, Some(i.why.trim()))?;
        news(tx, &ws, &i.id, old.conversation_id.as_deref(), "revised")
    })?;
    Ok(OptionsProposed { options: vec![open(c, &i.id).await?], notes, refused: vec![] })
}

/// Keep what the person said and move the option. An agent has to quote them, from after the version
/// they are talking about.
async fn say(c: &Ctx, i: OptionSay, kind: WordsKind, event: OptionEvent) -> Result<Way> {
    let ws = c.workspace()?.to_string();
    let r = c.read(|db| row(db, &ws, &i.id))?;
    let words = i.words.as_deref().map(str::trim).filter(|w| !w.is_empty());
    let mut message = None;
    if !matches!(c.actor, Actor::Owner) {
        let quote = words.ok_or_else(|| Error::invalid("Give the person's own words."))?;
        let conv = said::conversation(c).await;
        let s = said::by_owner(c, conv.as_deref(), None, quote).await?.ok_or_else(|| {
            Error::invalid("The person has not said that in those words here.")
                .recovery("Ask them, and quote what they answer.")
        })?;
        if s.at <= r.written_at {
            return Err(Error::invalid("They said that before this version was there.")
                .recovery("Show them what it says now and ask."));
        }
        message = Some(s.message_id);
    }
    if kind == WordsKind::Doubt && words.is_none() {
        return Err(Error::invalid("Say what you doubt about it."));
    }
    c.write(|tx| {
        if kind == WordsKind::Choice {
            let others: Vec<String> = {
                let mut q = tx.prepare("SELECT id FROM plan_options WHERE workspace_id=? AND state='chosen' AND id<>?")?;
                q.query_map([&ws, &r.id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?
            };
            for o in others {
                tx.advance::<OptionMachine>(&o, OptionEvent::Reconsider, Some("Another one was chosen."))?;
                news(tx, &ws, &o, r.conversation_id.as_deref(), "proposed")?;
            }
            if r.state == OptionState::Chosen {
                return Ok(());
            }
        }
        if let Some(w) = words {
            tx.execute(
                "INSERT INTO plan_option_words(id,option_id,workspace_id,kind,text,message_id,version,at) VALUES(?,?,?,?,?,?,?,?)",
                params![new_id("word"), r.id, ws, chausar_kernel::enum_str(&kind)?, w.chars().take(1000).collect::<String>(), message, r.version, tx.now],
            )?;
        }
        tx.advance::<OptionMachine>(&r.id, event, words)?;
        tx.execute("UPDATE plan_options SET updated_at=? WHERE id=?", params![tx.now, r.id])?;
        news(tx, &ws, &r.id, r.conversation_id.as_deref(), event_word(event))
    })?;
    open(c, &i.id).await
}
fn event_word(e: OptionEvent) -> &'static str {
    match e {
        OptionEvent::Challenge => "challenged",
        OptionEvent::Choose => "chosen",
        OptionEvent::PutAside => "put_aside",
        _ => "changed",
    }
}

pub(crate) fn register(s: &mut Setup) {
    s.machine::<OptionMachine>();
    s.ops.export::<Body>();
    let o = &mut s.ops;
    o.add(
        Op::write("options.propose", "Propose ways to earn")
            .describe("For someone exploring ways to earn, respect their current job, time, location and preferences. Ask about missing constraints before researching openings. Compare two or three offers, who needs each, fit, first customer, costs and risks. Use opened sources for claims. Label assumptions, never invent customer terms or promise income. Chausar calculates the estimates from `figures` in their stated currency.")
            .timeout(120),
        |c: Ctx, i: OptionsPropose| async move { propose(&c, i).await },
    );
    o.add(
        Op::write("options.revise", "Change a way to earn")
            .describe("Change a way to earn after what the person said or what you found. Give only the parts that change. The earlier version is kept and the person is shown the difference.")
            .timeout(120),
        |c: Ctx, i: OptionRevise| async move { revise(&c, i).await },
    );
    o.add(
        Op::write("options.challenge", "Doubt a way to earn")
            .describe("Note what the person doubts about a way to earn, in their own words. Then answer it: look it up, and revise if they are right."),
        |c: Ctx, i: OptionSay| async move { say(&c, i, WordsKind::Doubt, OptionEvent::Challenge).await },
    );
    o.add(
        Op::write("options.choose", "Choose a way to earn")
            .describe("Note that the person chose this way to earn, with the words they said it in. Never choose for them."),
        |c: Ctx, i: OptionSay| async move { say(&c, i, WordsKind::Choice, OptionEvent::Choose).await },
    );
    o.add(
        Op::write("options.put_aside", "Put a way to earn aside")
            .describe("Note that the person does not want this way to earn, with the words they said it in."),
        |c: Ctx, i: OptionSay| async move { say(&c, i, WordsKind::PutAside, OptionEvent::PutAside).await },
    );
    o.add(
        Op::read("options.list", "Ways to earn")
            .describe("The ways to earn that were proposed to the person, with their sums, what they said about each and where each stands."),
        |c: Ctx, i: OptionsList| async move {
            let ws = c.workspace()?.to_string();
            let mut out = vec![];
            for r in c.read(|db| rows(db, &ws, i.conversation_id.as_deref()))? {
                out.push(view(&c, r).await?);
            }
            Ok(out)
        },
    );
    o.add(Op::read("options.get", "Look at a way to earn"), |c: Ctx, i: ById| async move {
        open(&c, &i.id).await
    });
    o.add(
        Op::read("options.changes", "What changed in a way to earn").describe(
            "The difference between two versions of a way to earn, with the sums before and after.",
        ),
        |c: Ctx, i: OptionChangesAsk| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let r = row(db, &ws, &i.id)?;
                let to = i.to.unwrap_or(r.version);
                let from = i.from.unwrap_or(to.saturating_sub(1).max(1));
                let at = |n: u32| -> Result<(Body, String)> {
                    db.query_row(
                        "SELECT body, why FROM plan_option_versions WHERE option_id=? AND version=?",
                        params![r.id, n],
                        |r| Ok((json_col(r, "body")?, r.get("why")?)),
                    )
                    .optional()?
                    .ok_or_else(|| Error::not_found("version", &n.to_string()))
                };
                let ((a, _), (b, why)) = (at(from)?, at(to)?);
                let wants = profile::wants(&profile::all(db, &ws)?);
                Ok(OptionChanges {
                    from,
                    to,
                    why,
                    changes: diff::changes(&serde_json::to_value(&a)?, &serde_json::to_value(&b)?),
                    before: a.figures.work_out(&wants)?,
                    after: b.figures.work_out(&wants)?,
                })
            })
        },
    );
}
