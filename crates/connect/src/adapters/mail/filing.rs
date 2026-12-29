//! An owner grants one narrowly scoped recurring MOVE. A review does no writing.
//! Enrollment takes a fresh server checkpoint, independent of any local polling backlog.
use super::*;
use crate::{
    connection::{self, Connection},
    content_hash,
};
use chausar_kernel::{
    Ctx, NewEvent, Op, Setup, Tx, address, new_id,
    rusqlite::{Connection as Db, OptionalExtension, params},
};
use serde::Serialize;

mod incoming;
pub(super) use incoming::Pending;
pub(crate) use incoming::enqueue;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FilingMailbox {
    connection_id: String,
    account_id: String,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FilingChange {
    connection_id: String,
    account_id: String,
    revision: String,
    /// An exact email address or @domain including subdomains.
    sender: String,
    /// Leave out to stop an existing rule.
    destination: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct FilingApply {
    change: FilingChange,
    review: String,
}

#[derive(Serialize, JsonSchema)]
struct FilingReview {
    sender: String,
    previous: Option<String>,
    destination: Option<String>,
    review: String,
}

#[derive(Serialize, JsonSchema)]
struct FilingRules {
    revision: String,
    rules: Vec<FilingRule>,
}

#[derive(Serialize, JsonSchema)]
struct FilingRule {
    sender: String,
    destination: String,
    needs_review: bool,
}

#[derive(Serialize, Deserialize)]
struct Rule {
    id: String,
    sender: String,
    destination: String,
    credential: String,
    inbox: u32,
    first: u32,
    folder: u32,
}

fn stale() -> Error {
    Error::conflict("The mailbox, folder or filing rule changed. Review the rule again.")
}

fn sender(raw: &str) -> Result<String> {
    let value = raw.trim().to_lowercase();
    if let Some(domain) = value.strip_prefix('@') {
        if !address::domain(domain).is_ok_and(|host| host == domain) {
            return Err(Error::invalid("That is not a usable domain."));
        }
    } else {
        email::mailbox(&value)?;
    }
    Ok(value)
}

fn credential(ctx: &Ctx, db: &Db, id: &str) -> Result<String> {
    let key = connection::secret_name(id, "password");
    ctx.k.vault().revision_in(db, &key)?.ok_or_else(organize::changed)
}

fn saved(db: &Db, row: &Connection) -> Result<(String, Vec<Rule>)> {
    let data: Option<(String, String)> = db.query_row(
        "SELECT revision,rules FROM mail_filing_rules WHERE workspace_id=? AND connection_id=? AND binding=?",
        params![row.workspace_id,row.id,email::binding(row)], |r| Ok((r.get(0)?,r.get(1)?)),
    ).optional()?;
    match data {
        None => Ok(Default::default()),
        Some((revision, rules)) => Ok((revision, serde_json::from_str(&rules)?)),
    }
}

struct Current {
    revision: String,
    rules: Vec<Rule>,
    credential: String,
}

fn current(db: &Db, c: &Conn) -> Result<Current> {
    let row = connection::get(db, &c.row.workspace_id, &c.row.id)?;
    if !connection::works(&row)
        || row.orphaned
        || row.updated_at != c.row.updated_at
        || email::binding(&row) != email::binding(&c.row)
        || c.ctx.cancel.is_cancelled()
        || c.ctx.k.stopping().is_cancelled()
    {
        return Err(stale());
    }
    let (token, rules) = saved(db, &row)?;
    let credential = credential(&c.ctx, db, &row.id)?;
    let revision =
        content_hash(&json!([row.workspace_id, email::binding(&row), row.updated_at, credential, token]));
    Ok(Current { revision, rules, credential })
}

fn list(db: &Db, c: &Conn) -> Result<FilingRules> {
    let state = current(db, c)?;
    let cursor = connection::cursor(db, &c.row.id)?;
    let inbox = cursor.as_ref().and_then(|v| v["validity"].as_u64());
    let rules = state
        .rules
        .into_iter()
        .map(|r| FilingRule {
            needs_review: r.credential != state.credential || inbox.is_some_and(|v| v != u64::from(r.inbox)),
            sender: r.sender,
            destination: r.destination,
        })
        .collect();
    Ok(FilingRules { revision: state.revision, rules })
}

fn check(db: &Db, c: &Conn, change: &FilingChange) -> Result<Current> {
    let state = current(db, c)?;
    if state.revision != change.revision {
        return Err(stale());
    }
    if let Some(folder) = &change.destination {
        folder_management::check_folder_change(db, c, folder)?;
    }
    Ok(state)
}

async fn prepare(ctx: &Ctx, change: &FilingChange) -> Result<(Conn, FilingReview, Option<Rule>)> {
    let c = folder_management::account(ctx, &change.connection_id, &change.account_id)?;
    let sender = sender(&change.sender)?;
    let state = ctx.read(|db| check(db, &c, change))?;
    let previous = state.rules.iter().find(|r| r.sender == sender).map(|r| r.destination.clone());
    let rule = if let Some(folder) = &change.destination {
        let k = cfg(&c)?;
        ctx.read(|db| check(db, &c, change))?;
        let mut m = Imap::connect(&k.imap.0, k.imap.1, k.plain, &k.user, &k.pass).await?;
        let caps = move_inbox::capabilities(&mut m).await?;
        destination(&c, &mut m, folder, &caps).await?;
        let (rows, status) = inbound::control(&mut m, &format!("EXAMINE {}", quote(folder))).await?;
        let validity = folders::examined(&rows, &status, "UIDVALIDITY")?;
        let (rows, status) = inbound::control(&mut m, "EXAMINE INBOX").await?;
        Some(Rule {
            id: new_id("rule"),
            sender: sender.clone(),
            destination: folder.clone(),
            credential: state.credential,
            inbox: folders::examined(&rows, &status, "UIDVALIDITY")?,
            first: folders::examined(&rows, &status, "UIDNEXT")?,
            folder: validity,
        })
    } else {
        // A missing folder must never prevent stopping its rule.
        if previous.is_none() {
            return Err(stale());
        }
        None
    };
    ctx.read(|db| check(db, &c, change))?;
    // New mail between review and confirmation is excluded by the later UIDNEXT.
    let review = content_hash(&json!([change, previous, rule.as_ref().map(|r| (r.inbox, r.folder))]));
    Ok((c, FilingReview { sender, previous, destination: change.destination.clone(), review }, rule))
}

async fn apply(ctx: &Ctx, input: FilingApply) -> Result<FilingRules> {
    let (c, shown, rule) = prepare(ctx, &input.change).await?;
    if shown.review != input.review {
        return Err(stale());
    }
    ctx.write(|tx| {
        let mut rules = check(tx, &c, &input.change)?.rules;
        rules.retain(|r| r.sender != shown.sender);
        if let Some(rule) = rule {
            rules.push(rule);
            rules.sort_by(|a, b| a.sender.cmp(&b.sender));
        }
        save(tx, &c.row.id, &c.row.workspace_id, &email::binding(&c.row), &rules)?;
        list(tx, &c)
    })
}

fn save(tx: &Tx, id: &str, ws: &str, binding: &str, rules: &[Rule]) -> Result<()> {
    tx.execute(
        "INSERT INTO mail_filing_rules(connection_id,workspace_id,binding,revision,rules) VALUES(?,?,?,?,?)
         ON CONFLICT(connection_id) DO UPDATE SET binding=excluded.binding,revision=excluded.revision,rules=excluded.rules",
        params![id,ws,binding,new_id("rev"),serde_json::to_string(rules)?],
    )?;
    tx.emit(NewEvent::new(ws, "connections", "mail_rules_changed", id, json!({})))?;
    Ok(())
}

pub(crate) fn forget(tx: &Tx, ws: &str, who: &chausar_kernel::forget::Who) -> Result<()> {
    let mut q =
        tx.prepare("SELECT connection_id,binding,rules FROM mail_filing_rules WHERE workspace_id=?")?;
    let rows = q
        .query_map([ws], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
        .collect::<chausar_kernel::rusqlite::Result<Vec<_>>>()?;
    for (id, binding, data) in rows {
        let mut rules: Vec<Rule> = serde_json::from_str(&data)?;
        let count = rules.len();
        rules.retain(|r| !who.is_in(&r.sender) && !who.is_in(&r.destination));
        if rules.len() != count {
            save(tx, &id, ws, &binding, &rules)?;
        }
    }
    Ok(())
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("connections.mail_rules", "List email filing rules").ui_only().owner_only(),
        |ctx: Ctx, i: FilingMailbox| async move {
            let c = folder_management::account(&ctx, &i.connection_id, &i.account_id)?;
            ctx.read(|db| list(db, &c))
        },
    );
    s.ops.add(
        Op::new(Effect::Fetch, "connections.mail_rule_review", "Review an email filing rule")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: FilingChange| async move { Ok(prepare(&ctx, &i).await?.1) },
    );
    s.ops.add(
        Op::new(Effect::Admin, "connections.mail_rule_apply", "Apply a reviewed email filing rule")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: FilingApply| async move { apply(&ctx, i).await },
    );
    s.job(incoming::JOB, incoming::File);
}

// Automatic moves must never become a way to discard messages. Recheck special-use
// roles on the MOVE session as well as when the owner selects a folder.
pub(super) async fn destination(c: &Conn, m: &mut Imap, id: &str, caps: &Lines) -> Result<()> {
    let invalid = || Error::invalid("Choose a regular folder for new email.");
    if !folders::valid_id(id) || id.contains(['*', '%']) {
        return Err(invalid());
    }
    let mut entries = inbound::list(m, id)
        .await?
        .into_iter()
        .filter_map(|(line, lit)| folders::entry(&line, lit))
        .filter(|f| f.id == id);
    let folder = entries.next().ok_or_else(stale)?;
    let sent = c.config_str("sent_folder");
    if entries.next().is_some()
        || !folders::eligible_for_poll(&folder, sent.as_deref())
        || ["\\FLAGGED", "\\IMPORTANT", "\\SPAM", "\\ALLMAIL"].iter().any(|flag| folder.has(flag))
        || folder.folder().path.iter().any(|p| {
            matches!(
                p.to_ascii_lowercase().as_str(),
                "trash" | "bin" | "deleted" | "deleted items" | "deleted messages" | "spam" | "junk"
            )
        })
    {
        return Err(invalid());
    }
    if caps
        .iter()
        .any(|(line, _)| line.split_ascii_whitespace().any(|s| s.eq_ignore_ascii_case("SPECIAL-USE")))
    {
        let cmd = format!("LIST (SPECIAL-USE) \"\" {}", quote(id));
        for (line, lit) in inbound::list_command(m, &cmd).await? {
            if line.to_ascii_uppercase().starts_with("* LIST ") {
                let role = folders::entry(&line, lit).ok_or_else(stale)?;
                if role.id == id
                    && (!role.has("\\ARCHIVE") || !folders::eligible_for_poll(&role, sent.as_deref()))
                {
                    return Err(invalid());
                }
            }
        }
    }
    Ok(())
}
