//! Preferences are local to one Slack connection. A channel is the part before
//! the thread timestamp. Only a separate, thread-specific review grant can draft.
use super::*;
use chausar_kernel::{DONE, Done, Effect, NewEvent, Op, base};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SlackListen {
    #[default]
    Inherit,
    All,
    Mentions,
    Off,
}

impl SlackListen {
    fn effective(self, c: &Account) -> Self {
        match (c.config["group_mode"].as_str(), self) {
            (Some("off"), _) => Self::Off,
            (Some("all"), Self::Inherit) => Self::All,
            (_, Self::Inherit) => Self::Mentions,
            (_, mode) => mode,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SlackChannelPolicy {
    /// None follows the account default, even when a pinned bot would have the same id.
    pub agent_id: Option<String>,
    pub listen: SlackListen,
    pub guidance: String,
}

#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SlackChannel {
    pub channel_id: String,
    pub configured: bool,
    pub default_agent_id: Option<String>,
    pub default_listen: SlackListen,
    pub policy: SlackChannelPolicy,
    pub revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SlackChannelSave {
    thread_id: String,
    reply_revision: String,
    revision: String,
    // A channel-only edit must not clear an account setting. An explicit null clears it.
    #[serde(default, deserialize_with = "default_change")]
    #[schemars(with = "Option<String>")]
    default_agent_id: Option<Option<String>>,
    policy: SlackChannelPolicy,
}

fn default_change<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}

#[derive(Serialize, Deserialize)]
struct Channel {
    revision: String,
    policy: SlackChannelPolicy,
}

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    account: String,
    default_agent_id: Option<String>,
    channels: BTreeMap<String, Channel>,
}

// Private settings cannot be read or written through settings.get/set. Changing
// connections.config itself would revoke every review, including unrelated DMs.
fn key(c: &Account) -> String {
    format!("account:slack_channels:{}:{}", c.workspace_id, c.id)
}

fn load(db: &Db, c: &Account) -> Result<Saved> {
    let account = crate::content_hash(&json!([c.workspace_id, c.id, c.account, c.belongs_to]));
    let saved: Option<Saved> = base::setting(db, &key(c))?.map(serde_json::from_value).transpose()?;
    Ok(saved.filter(|s| s.account == account).unwrap_or_else(|| Saved { account, ..Default::default() }))
}

fn channel_id(thread: &str) -> &str {
    thread.split(':').next().unwrap_or_default()
}

fn account(db: &Db, t: &Thread) -> Result<Option<Account>> {
    if t.channel != "slack" || !t.group_chat || channel_id(&t.external_thread).is_empty() {
        return Ok(None);
    }
    let Some(id) = &t.connection_id else { return Ok(None) };
    match connection::get(db, &t.workspace_id, id) {
        Ok(c) => Ok(ready(&c).then_some(c)),
        Err(e) if e.code == Code::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn revision(c: &Account, saved: &Saved, id: &str) -> String {
    crate::content_hash(&json!([binding(c), id, saved]))
}

pub(in crate::inbox) fn view(db: &Db, t: &Thread) -> Result<Option<SlackChannel>> {
    let Some(c) = account(db, t)? else { return Ok(None) };
    let saved = load(db, &c)?;
    let id = channel_id(&t.external_thread);
    let policy = saved
        .channels
        .get(id)
        .map(|r| r.policy.clone())
        .unwrap_or_else(|| SlackChannelPolicy { agent_id: t.assigned_agent.clone(), ..Default::default() });
    Ok(Some(SlackChannel {
        channel_id: id.into(),
        configured: saved.channels.contains_key(id),
        revision: revision(&c, &saved, id),
        default_agent_id: saved.default_agent_id,
        default_listen: SlackListen::Inherit.effective(&c),
        policy,
    }))
}

pub(in crate::inbox) fn stamp(db: &Db, c: &Account, t: &Thread) -> Result<Option<String>> {
    if t.channel != "slack" || !t.group_chat {
        return Ok(None);
    }
    Ok(load(db, c)?.channels.remove(channel_id(&t.external_thread)).map(|r| r.revision))
}

/// None means this bot cannot review the thread. DMs never use channel settings.
pub(in crate::inbox) fn guidance(db: &Db, t: &Thread) -> Result<Option<(String, SlackListen)>> {
    let Some(c) = account(db, t)? else {
        return Ok((!t.group_chat).then(|| (String::new(), SlackListen::All)));
    };
    let mut saved = load(db, &c)?;
    let policy = match saved.channels.remove(channel_id(&t.external_thread)) {
        Some(row) => {
            if row.policy.agent_id.as_ref().or(saved.default_agent_id.as_ref()) != t.assigned_agent.as_ref() {
                return Ok(None);
            }
            row.policy
        }
        None => SlackChannelPolicy::default(),
    };
    let listen = policy.listen.effective(&c);
    Ok((listen != SlackListen::Off).then_some((policy.guidance, listen)))
}

/// Only verified Slack polls consult channel settings. Never give a new
/// conversation a review grant, even when the channel has a bot.
pub(in crate::inbox) fn arriving(
    tx: &Tx,
    c: &Account,
    external_thread: &str,
    thread_id: &str,
    mentioned: bool,
    addressed: bool,
) -> Result<bool> {
    if !ready(c) {
        return Ok(false);
    }
    let saved = load(tx, c)?;
    let Some(row) = saved.channels.get(channel_id(external_thread)) else { return Ok(addressed) };
    let mode = row.policy.listen.effective(c);
    let Some(agent) = row.policy.agent_id.as_ref().or(saved.default_agent_id.as_ref()) else {
        return Ok(false);
    };
    if !active_agent(tx, &c.workspace_id, agent)? {
        return Ok(false);
    }
    tx.execute(
        "UPDATE inbox_threads SET assigned_agent=? WHERE workspace_id=? AND connection_id=? AND id=?
         AND channel='slack' AND group_chat AND assigned_agent IS NULL
         AND NOT EXISTS(SELECT 1 FROM inbox_messages WHERE thread_id=?)",
        params![agent, c.workspace_id, c.id, thread_id, thread_id],
    )?;
    match mode {
        SlackListen::All if !addressed => {
            // A wider listening choice is only for this thread's private drafts.
            // Do not announce any extra messages before the owner opts in.
            let t = thread(tx, &c.workspace_id, thread_id)?;
            Ok(t.group_chat && t.assigned_agent.as_ref() == Some(agent) && grant(tx, &t)?.is_some())
        }
        SlackListen::All => Ok(true),
        SlackListen::Mentions => Ok(mentioned),
        _ => Ok(false),
    }
}

fn save(ctx: &Ctx, mut i: SlackChannelSave) -> Result<Done> {
    if !ctx.is_host_owner() || ctx.approval().is_some() {
        return Err(assist::changed());
    }
    let ws = ctx.workspace()?;
    if i.policy.guidance.encode_utf16().count() > 4000 {
        return Err(Error::invalid("Keep Slack channel guidance to 4,000 characters or fewer."));
    }
    pairing::leave_out(&i.policy.guidance)?;
    i.policy.guidance = i.policy.guidance.trim().to_owned();
    ctx.write(|tx| {
        let t = thread(tx, ws, &i.thread_id)?;
        let c = account(tx, &t)?.ok_or_else(assist::changed)?;
        assist::check(tx, &t, &i.reply_revision)?;
        let mut saved = load(tx, &c)?;
        let id = channel_id(&t.external_thread);
        if chausar_kernel::hold::is_held(tx, ws)? || revision(&c, &saved, id) != i.revision {
            return Err(assist::changed());
        }
        let previous_default = saved.default_agent_id;
        saved.default_agent_id = i.default_agent_id.unwrap_or_else(|| previous_default.clone());
        let changed_default = previous_default != saved.default_agent_id;
        for agent in [&saved.default_agent_id, &i.policy.agent_id].into_iter().flatten() {
            if !active_agent(tx, ws, agent)? {
                return Err(Error::invalid("Choose an active agent in this workspace."));
            }
        }
        // A change of bot never transfers the previous bot's permission. The
        // assignment trigger revokes it. Changing listening also requires a new yes.
        let old = saved.channels.get(id);
        let listen_changed = old.map(|r| r.policy.listen).unwrap_or_default() != i.policy.listen;
        let bot_changed = old.is_none_or(|r| r.policy.agent_id != i.policy.agent_id);
        let changed = old.is_none_or(|r| r.policy != i.policy);
        if changed {
            saved.channels.insert(id.into(), Channel { revision: new_id("slc"), policy: i.policy });
        }
        for (name, row) in &mut saved.channels {
            let inherits = row.policy.agent_id.is_none() && changed_default;
            if !(inherits || name == id && (bot_changed || listen_changed)) {
                continue;
            }
            if inherits {
                row.revision = new_id("slc");
            }
            let agent = row.policy.agent_id.as_ref().or(saved.default_agent_id.as_ref());
            if name == id && listen_changed {
                tx.execute(
                    "DELETE FROM inbox_slack_reviews WHERE thread_id IN
                     (SELECT id FROM inbox_threads WHERE workspace_id=?1 AND connection_id=?2
                      AND channel='slack' AND group_chat AND (external_thread=?3 OR instr(external_thread,?3||':')=1))",
                    params![ws,c.id,name],
                )?;
            }
            if !inherits && !bot_changed {
                continue;
            }
            // Picking a channel bot explicitly covers that channel. An account
            // change alone must leave separately assigned threads alone.
            let explicit = name == id && bot_changed;
            tx.execute(
                "UPDATE inbox_threads SET assigned_agent=?4, updated_at=?5
                 WHERE workspace_id=?1 AND connection_id=?2 AND channel='slack' AND group_chat
                  AND (external_thread=?3 OR instr(external_thread,?3||':')=1) AND assigned_agent IS NOT ?4
                  AND (?6 OR assigned_agent IS ?7)",
                params![ws,c.id,name,agent,tx.now,explicit,previous_default],
            )?;
        }
        tx.execute("INSERT INTO settings(key,value,updated_at) VALUES(?,?,?)
            ON CONFLICT(key) DO UPDATE SET value=excluded.value,updated_at=excluded.updated_at",
            params![key(&c), serde_json::to_string(&saved)?, tx.now])?;
        tx.emit(NewEvent::new(ws, "inbox", "slack_channel_changed", &t.id, json!({})))?;
        Ok(DONE)
    })
}

pub(super) fn register(s: &mut Setup) {
    s.ops.add(
        Op::new(Effect::Admin, "inbox.slack_channel_save", "Change Slack channel settings")
            .ui_only()
            .owner_only(),
        |ctx: Ctx, i: SlackChannelSave| async move { save(&ctx, i) },
    );
}
