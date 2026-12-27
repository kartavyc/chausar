//! Going back to the old service. The door here closes first, whatever is on its way is stopped,
//! and then everything that happened is written out for the old databases. The move counts as
//! undone only when a copy of those databases has all of it.

use super::gates::Gate;
use super::old_sql::{Mailbox, Piece, pieces};
use super::{Cutover, Decide, get, note};
use crate::db::{all, count, need, opt, strings};
use crate::machines::*;
use crate::{heard, out};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, Op, Result, Setup, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const WHY: &str = "You are going back to the old service.";

/// Stop everything of ours that could still go out. Safe to run again after a crash.
async fn quieten(c: &Ctx) -> Result<()> {
    let ws = c.workspace()?.to_string();
    out::settle_down(c, WHY).await?;
    let sys = c.clone().with_actor(Actor::system("careers"));
    for id in c.read(|db| {
        strings(
            db,
            "SELECT sequence_id FROM careers_outreach WHERE workspace_id=? AND ended_at IS NULL",
            [&ws],
        )
    })? {
        match need(&sys, "outreach.stop", "Outreach", json!({"id": id, "reason": WHY})).await {
            // Over already, and the news has not reached us yet.
            Err(e) if matches!(e.code, Code::NotAllowedNow | Code::Conflict | Code::NotFound) => {}
            r => drop(r?),
        }
    }
    Ok(())
}

/// What outreach and the mailbox know about our emails. Ones that may have left are counted as sent
/// from here on, and the second answer says what is still being handed over at this moment.
async fn gather(c: &Ctx) -> Result<(Mailbox, Vec<String>)> {
    let ws = c.workspace()?.to_string();
    let sys = c.clone().with_actor(Actor::system("careers"));
    let mut mail = Mailbox::default();
    let mut busy = vec![];
    let ours = c.read(|db| {
        all(db, "SELECT x.sequence_id, x.candidate_id, x.opportunity_id, x.recipient FROM careers_outreach x JOIN careers_candidates c ON c.id=x.candidate_id WHERE x.workspace_id=? AND c.name!='Erased' ORDER BY x.created_at, x.sequence_id", [&ws], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })
    })?;
    for (seq, candidate, opportunity, to) in ours {
        let v = need(&sys, "outreach.get", "Outreach", json!({ "id": seq })).await?;
        let mut subject = String::new();
        for s in v["steps"].as_array().into_iter().flatten() {
            let n = s["n"].as_i64().unwrap_or(1);
            // A later email without a subject of its own answers under the first one's.
            if let Some(own) = s["subject"].as_str() {
                subject = own.into();
            }
            let text = s["text"].as_str().unwrap_or_default();
            mail.words.insert((seq.clone(), n), (subject.clone(), text.into()));
            match s["state"].as_str().unwrap_or_default() {
                "sending" => busy.push(format!("email {n} of {seq}")),
                "sent" | "uncertain" | "bounced" => c.write(|tx| {
                    if opt(tx, "SELECT 1 FROM careers_sends WHERE sequence_id=? AND step=?", params![seq, n], |_| Ok(()))?.is_none() {
                        tx.execute(
                            "INSERT INTO careers_sends(id,workspace_id,candidate_id,opportunity_id,recipient,kind,step,origin,sequence_id,provider_id,sent_at) VALUES(?,?,?,?,?,?,?,'chausar',?,?,?)",
                            params![new_id("send"), ws, candidate, opportunity, to, if n <= 1 { "first" } else { "follow_up" }, n, seq, s["message_id"].as_str(), s["sent_at"].as_i64().unwrap_or(tx.now)],
                        )?;
                    }
                    Ok(())
                })?,
                _ => {}
            }
        }
        let Some(thread) = v["thread_id"].as_str() else { continue };
        let t = match need(&sys, "inbox.thread", "Reading messages", json!({ "id": thread })).await {
            Err(e) if e.code == Code::NotFound => continue,
            t => t?,
        };
        let talk = t["thread"]["external_thread"].as_str().unwrap_or_default().to_string();
        for m in t["messages"].as_array().into_iter().flatten() {
            let Some(id) = m["external_id"].as_str() else { continue };
            if m["direction"] == "in" {
                mail.answers.entry(seq.clone()).or_default().push((id.into(), talk.clone()));
            } else if let Some(here) = m["id"].as_str() {
                mail.out.insert(
                    here.into(),
                    (id.into(), talk.clone(), m["meta"]["message_id"].as_str().map(Into::into)),
                );
            }
        }
    }
    let applying = c.read(|db| {
        count(
            db,
            "SELECT count(*) FROM careers_applications WHERE workspace_id=? AND state='submitting'",
            [&ws],
        )
    })?;
    if applying > 0 {
        busy.push(format!("{applying} applications"));
    }
    Ok((mail, busy))
}
/// The whole do-not-contact list, page by page.
async fn blocks(c: &Ctx) -> Result<Vec<(String, String, Ms)>> {
    let mut out: Vec<(String, String, Ms)> = vec![];
    loop {
        let v = need(
            c,
            "suppression.list",
            "The do-not-contact list",
            json!({"limit": 500, "offset": out.len()}),
        )
        .await?;
        let page = v["entries"].as_array().cloned().unwrap_or_default();
        out.extend(page.iter().filter_map(|e| {
            Some((
                e["value"].as_str()?.to_string(),
                e["reason"].as_str().unwrap_or("asked not to be contacted").to_string(),
                e["created_at"].as_i64()?,
            ))
        }));
        if page.is_empty() || out.len() as u64 >= v["total"].as_u64().unwrap_or(0) {
            return Ok(out);
        }
    }
}
async fn everything(c: &Ctx) -> Result<(Vec<Piece>, Vec<String>)> {
    let ws = c.workspace()?.to_string();
    let (mail, busy) = gather(c).await?;
    let blocked = blocks(c).await?;
    let now = c.k.now();
    Ok((c.read(|db| pieces(db, &ws, &mail, &blocked, now))?, busy))
}

/// For the last step: whether a copy of the old databases has everything.
pub(super) async fn loaded(c: &Ctx, x: &Cutover, i: &Decide, _: &str, g: &mut Gate) -> Result<()> {
    g.check("the files for the old service were written", x.export_path.is_some(), None);
    let what = "copies of the old databases, made after loading the files";
    let Some(old) = g.open(what, i.folder.as_deref()) else { return Ok(()) };
    g.check(what, true, None);
    let (all, busy) = everything(c).await?;
    g.none("nothing is still being sent", &busy);
    let mut gone = vec![];
    for p in &all {
        if !old.holds(p.file, &p.probe)? {
            gone.push(p.what.clone());
        }
    }
    g.none("the old service knows everything that happened here", &gone);
    g.ask(
        "not_started",
        "The old service has not run since the move, and I made these copies after loading the files.",
    );
    g.ask("receivers_back", "Incoming messages and emails no longer reach Chausar. I point them at the old service before I start it.");
    Ok(())
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RollBack {
    pub id: String,
    pub reason: String,
}
async fn roll_back(c: &Ctx, i: RollBack) -> Result<Cutover> {
    let ws = c.workspace()?.to_string();
    if i.reason.trim().is_empty() {
        return Err(Error::invalid("Say why you are going back."));
    }
    c.write(|tx| {
        let x = get(tx, &ws, &i.id)?;
        // From this moment nothing new can leave.
        tx.advance::<CutoverMachine>(&x.id, CutoverEvent::RollBack, Some(&i.reason))?;
        note(tx, &x, &ws, "roll_back", true, Some(&i.reason), &json!({"from": x.state}))
    })?;
    quieten(c).await?;
    c.read(|db| get(db, &ws, &i.id))
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Export {
    pub id: String,
    /// Full path of an empty folder.
    pub folder: String,
}
#[derive(Debug, Serialize, JsonSchema)]
pub struct Exported {
    /// One file for each old database it changes. Load each into the database of the same name.
    pub files: Vec<String>,
    /// How many of each kind of thing they hold.
    pub holds: BTreeMap<String, u64>,
    /// What changed here and has no place there.
    pub stays: Vec<String>,
}
async fn export(c: &Ctx, i: Export) -> Result<Exported> {
    let ws = c.workspace()?.to_string();
    let x = c.read(|db| get(db, &ws, &i.id))?;
    if x.state != CutoverState::RollingBack {
        return Err(Error::conflict("You are not going back."));
    }
    quieten(c).await?;
    let (all, busy) = everything(c).await?;
    if let Some(b) = busy.first() {
        return Err(Error::conflict(format!("Something is still being sent: {b}.")).recovery(
            "Wait a minute, then try again. Without it the old service would send it a second time.",
        ));
    }
    let dir = Path::new(&i.folder);
    if !dir.is_absolute() || !dir.is_dir() || dir.read_dir()?.next().is_some() {
        return Err(Error::invalid("That is not an empty folder.")
            .recovery("Give the full path of a new, empty folder."));
    }
    let mut files = vec![];
    let mut holds: BTreeMap<String, u64> = BTreeMap::new();
    for name in all.iter().map(|p| p.file).collect::<BTreeSet<_>>() {
        let mut sql = String::from("BEGIN IMMEDIATE;\n");
        for p in all.iter().filter(|p| p.file == name) {
            sql += &p.load;
            sql.push('\n');
            *holds.entry(name.into()).or_default() += 1;
        }
        sql += "COMMIT;\n";
        let path = dir.join(format!("{name}.sql"));
        private(&path, &sql)?;
        files.push(path.to_string_lossy().into_owned());
    }
    c.write(|tx| {
        tx.execute(
            "UPDATE careers_cutovers SET export_path=?, updated_at=? WHERE id=?",
            params![i.folder, tx.now, x.id],
        )?;
        Ok(())
    })?;
    Ok(Exported {
        files,
        holds,
        stays: [
            "Changed preferences and what people told us: read them in Chausar.",
            "CVs, letters and application packs.",
            "The WhatsApp conversations that took place here.",
            "Interviews: the old service keeps no record of them.",
        ]
        .map(String::from)
        .to_vec(),
    })
}
/// The files name people, so nobody else on this computer may read them.
fn private(path: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(path)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    Ok(())
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::write("careers.cutover_roll_back", "Go back to the old service")
            .describe("Stops everything here at once and for good. Afterwards, write the files for the old service and load them before you start it.")
            .ui_only()
            .timeout(600),
        |c: Ctx, i: RollBack| async move {
            heard::owner_only(&c, "go back")?;
            roll_back(&c, i).await
        },
    );
    s.ops.add(
        Op::write("careers.cutover_export", "Write what the old service has to know")
            .describe("Emails, answers, blocks and where everybody is, as files to load into the old databases. Loading one twice changes nothing.")
            .ui_only()
            .timeout(600),
        |c: Ctx, i: Export| async move {
            heard::owner_only(&c, "take these records out")?;
            export(&c, i).await
        },
    );
}
