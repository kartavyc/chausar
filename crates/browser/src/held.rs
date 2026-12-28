//! What a browser held back, and the owner's answer to it (docs/design/money-in-the-browser.md, rule 3).
//! A held request is let go by nothing but a yes to the press that caused it, or by the owner answering
//! "Let it go" here. That holds when the owner has the tab too: they see "An agent started this, and
//! Chausar held it". Only a line in words is kept, never what the request carried, so letting it go
//! lets the page's next try of it go, once; nothing is sent from here.

use crate::gate::HeldState;
use crate::hub::Hub;
use chausar_kernel::{Ctx, Effect, Error, Facts, Ms, NewEvent, Op, Setup};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct HeldIn {
    /// Only this profile's.
    pub profile: Option<String>,
    /// Also what was answered already.
    pub all: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct HeldOut {
    pub id: String,
    pub profile_id: String,
    pub tab_id: Option<String>,
    pub site: String,
    /// What it was, such as `POST shop.example`.
    pub what: String,
    /// What caused it, such as `Pressed "Milk every morning"`; empty for what the page sent by itself.
    pub press: String,
    pub agent_id: Option<String>,
    pub state: HeldState,
    /// How often the page tried it.
    pub tries: i64,
    pub updated_at: Ms,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeldAnswer {
    /// The page's next try goes, once.
    LetGo,
    /// It stays held whenever it is tried.
    Drop,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnswerIn {
    pub id: String,
    pub answer: HeldAnswer,
}

pub fn register(s: &mut Setup) {
    let o = &mut s.ops;
    o.add(
        Op::read("browser.held", "What the browser held back").describe(
            "What pages tried to send and Chausar held, with what caused it. Only the owner can let one go.",
        ),
        |c: Ctx, i: HeldIn| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let mut q = db.prepare(
                    "SELECT id, profile_id, tab_id, site, what, coalesce(pressed,''), agent_id, state, tries, updated_at
                     FROM browser_held WHERE workspace_id=?1 AND (?2 IS NULL OR profile_id=?2) AND (?3 OR state='held')
                     AND (?4 IS NULL OR tab_id IN (SELECT value FROM json_each(?4)))
                     AND (?5 IS NULL OR profile_id IN (SELECT value FROM json_each(?5)))
                     ORDER BY updated_at DESC LIMIT 200",
                )?;
                let rows = q.query_map(params![ws, i.profile, i.all, crate::chat::visible_json(&c, db)?, crate::profiles::visible_json(&c, db)?], |r| {
                    Ok(HeldOut {
                        id: r.get(0)?,
                        profile_id: r.get(1)?,
                        tab_id: r.get(2)?,
                        site: r.get(3)?,
                        what: r.get(4)?,
                        press: r.get(5)?,
                        agent_id: r.get(6)?,
                        state: HeldState::parse(&r.get::<_, String>(7)?),
                        tries: r.get(8)?,
                        updated_at: r.get(9)?,
                    })
                })?;
                Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
            })
        },
    );
    o.add(
        Op::new(Effect::Admin, "browser.held_answer", "Let a held request go, or drop it")
            .ui_only()
            .describe("The owner's answer to something a page tried to send and Chausar held: let its next try go once, or keep holding it.")
            .facts(|v: &Value| Facts {
                summary: Some(match v["answer"].as_str() {
                    Some("let_go") => "Let a held request go, once".into(),
                    _ => "Keep holding a request".into(),
                }),
                ..Default::default()
            }),
        |c: Ctx, i: AnswerIn| async move {
            let ws = c.workspace()?.to_string();
            let state = match i.answer {
                HeldAnswer::LetGo => HeldState::LetGo,
                HeldAnswer::Drop => HeldState::Dropped,
            };
            let row: Option<(String, String)> = c.read(|db| {
                Ok(db
                    .query_row(
                        "SELECT profile_id, shape FROM browser_held WHERE id=? AND workspace_id=?",
                        params![i.id, ws],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?)
            })?;
            let (profile, shape) = row.ok_or_else(|| Error::not_found("held request", &i.id))?;
            c.write(|tx| {
                tx.execute(
                    "UPDATE browser_held SET state=?, updated_at=? WHERE id=?",
                    params![state.as_str(), tx.now, i.id],
                )?;
                tx.emit(NewEvent::new(&ws, "browser_held", "answered", &i.id, json!({"state": state.as_str()})))?;
                Ok(())
            })?;
            Hub::of(&c.k)?.gate(&c.k, &ws, &profile)?.answered(&shape, state);
            Ok(json!({"id": i.id, "state": state}))
        },
    );
}
