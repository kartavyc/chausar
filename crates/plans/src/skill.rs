//! "Finding your work": how a good adviser behaves here, given to every workspace as a skill of the
//! lead agent. It is the person's from then on: what they changed, switched off or took away stays so.

use chausar_kernel::event::Event;
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Actor, Ctx, Kernel, Result, Setup, Subscriber};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const NAME: &str = "finding-your-work";
const TEXT: &str = include_str!("skill.md");
/// Agents choose by this, so it also says when not to.
const ABOUT: &str = "How to advise somebody who wants to earn more, find work, or start or grow something: listen, look things up, offer honest ways, make a plan. Not for a request to make an agent, a routine, a document or any other single piece of work.";
/// The one actor whose skills are in use without a yes: their text is part of this program.
const GIVER: &str = "chausar.skills";

fn print_of(about: &str, body: &str) -> String {
    hex::encode(Sha256::digest(format!("{}\n{}", about.trim(), body.trim())))
}

/// Give the skill to a workspace, or the newer text if the person has left the older one as it was.
async fn give(c: &Ctx) -> Result<()> {
    if c.k.ops().get("skills.save").is_none() {
        return Ok(());
    }
    let ws = c.workspace()?.to_string();
    let now = print_of(ABOUT, TEXT);
    let given: Option<String> = c.read(|db| {
        Ok(db
            .query_row("SELECT print FROM plan_skill WHERE workspace_id=?", [&ws], |r| r.get(0))
            .optional()?)
    })?;
    if given.as_deref() == Some(now.as_str()) {
        return Ok(());
    }
    let all = c.call("skills.list", json!({})).await?;
    let here = all.as_array().into_iter().flatten().find(|s| s["name"] == NAME);
    let text = |s: &Value, k: &str| s["current"][k].as_str().unwrap_or_default().to_string();
    let mine = match (&given, here) {
        // Never given, and nobody has one of that name.
        (None, None) => true,
        // Still exactly what we gave, and in use.
        (Some(g), Some(s)) => {
            s["state"] == "active" && *g == print_of(&text(s, "description"), &text(s, "body"))
        }
        // Taken away, or their own.
        _ => false,
    };
    if mine {
        let why = "How Chausar helps you find work that pays. Change it as you like.";
        let i = json!({"name": NAME, "description": ABOUT, "body": TEXT, "why": why, "origin": "chausar"});
        c.call("skills.save", i).await?;
    }
    c.write(|tx| {
        tx.execute(
            "INSERT INTO plan_skill(workspace_id,print,at) VALUES(?1,?2,?3) ON CONFLICT(workspace_id) DO UPDATE SET print=?2, at=?3",
            params![ws, now, tx.now],
        )?;
        Ok(())
    })
}

struct Arrives;
#[async_trait::async_trait]
impl Subscriber for Arrives {
    async fn on_event(&self, k: &Kernel, e: &Event) -> Result<()> {
        if e.kind == "created" { to(k, &e.entity_id).await } else { Ok(()) }
    }
}
async fn to(k: &Kernel, ws: &str) -> Result<()> {
    give(&k.ctx(Actor::system(GIVER), Some(ws))).await
}
/// Every workspace that is there when the engine starts.
pub async fn all(k: &Kernel) -> Result<()> {
    let ids: Vec<String> = k.db().read(|c| {
        let mut q = c.prepare("SELECT id FROM workspaces")?;
        Ok(q.query_map([], |r| r.get(0))?.collect::<chausar_kernel::rusqlite::Result<_>>()?)
    })?;
    for ws in ids {
        // One workspace that is held or full does not keep the engine from starting.
        if let Err(e) = to(k, &ws).await {
            tracing::warn!(workspace = ws, error = %e.message, "the adviser's skill was not given");
        }
    }
    Ok(())
}
pub fn register(s: &mut Setup) {
    s.subscribe("plans.skill", &["workspaces"], Arrives);
}
