//! What the computer may say by itself, for one workspace, as the caller sees it: what waits for a
//! yes, the daily briefing, a flood of enquiries, a watched thing that changed. One notice per thing,
//! tagged with it so a second look replaces it rather than adds one; several requests at once are
//! one notice; a thing that is settled is no longer listed, and the screens take its notice away.
//! In the workspace's language (or the one asked for), because a notice from the system has no
//! screen to translate it. An opted-in reader can include a plain title from a finished reply.

use super::{quiet_until, settings, waiting, workspace_words};
use crate::util;
use crate::watch::STOCK_RETURNED;
use chausar_kernel::check_in::ModelSignInNotices;
use chausar_kernel::{Actor, Ctx, Ms, Result};
use rusqlite::params;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

const DAY: Ms = 86_400_000;
/// More requests than this at once are one notice.
const ONE_BY_ONE: usize = 2;

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct NoticesAsk {
    /// `en` or `hi`. The workspace's language when left out.
    #[serde(default)]
    pub language: Option<String>,
    /// The device permits notification previews. Off when omitted.
    #[serde(default)]
    pub reply_titles: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NoticeLine {
    /// What it is about, stable while it is open: the notice is tagged with it.
    pub key: String,
    /// `needs_you`, `assigned`, `briefing`, `enquiries`, `watch`, `agent_help`, `agent_done`, `routine_failed` or `ai_sign_in`.
    pub kind: String,
    pub title: String,
    pub body: String,
    /// Where it opens.
    pub path: String,
    /// The ids it covers. A notice is news when one of them was not told before.
    pub things: Vec<String>,
    pub at: Ms,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct NoticesNow {
    pub workspace_id: String,
    /// Its name, so a notice from one of several says whose it is.
    pub workspace: String,
    /// In the quiet hours: nothing pops up now; what is still open is told when they end.
    pub quiet: bool,
    pub list: Vec<NoticeLine>,
}

fn hi(language: &str) -> bool {
    language == "hi"
}

pub async fn now(c: &Ctx, ask: NoticesAsk) -> Result<NoticesNow> {
    let ws = c.workspace()?.to_string();
    let now = c.k.now();
    // Agent-scoped readers can receive work notices under the same grants as runs.notices.
    // The other notice sources include workspace-wide records outside those grants.
    if c.k.agent_scope(&c.actor, Some(&ws))?.is_some() {
        let (name, lang, quiet) = c.read(|db| {
            let (name, lang) = workspace_words(db, &ws)?;
            let quiet = quiet_until(&util::place(db, &ws)?, &settings(db, &ws)?, now).is_some();
            Ok((name, lang, quiet))
        })?;
        let lang = ask.language.filter(|l| l == "en" || l == "hi").unwrap_or(lang);
        let mut list = Vec::new();
        add_work_updates(c, &mut list, hi(&lang), ask.reply_titles && !quiet).await;
        return Ok(NoticesNow { workspace_id: ws, workspace: name, quiet, list });
    }
    let (name, lang, quiet, briefings, floods, watches) = c.read(|db| {
        let (name, lang) = workspace_words(db, &ws)?;
        let quiet = quiet_until(&util::place(db, &ws)?, &settings(db, &ws)?, now).is_some();
        let briefings = waiting(db, &ws, now)?;
        let mut q = db.prepare(
            "SELECT seq, kind, data, at FROM events WHERE workspace_id=? AND topic='sites' AND kind IN ('busy','full') AND at>? ORDER BY seq DESC",
        )?;
        let floods = q
            .query_map(params![ws, now - DAY], |r| {
                Ok((r.get::<_, i64>(0)?.to_string(), r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Ms>(3)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut q = db.prepare(
            "SELECT id, kind, title, body, updated_at FROM insights WHERE workspace_id=? AND kind IN ('watch_change', ?) AND state='open' AND updated_at>? ORDER BY updated_at",
        )?;
        let watches = q
            .query_map(params![ws, STOCK_RETURNED, now - DAY], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, Ms>(4)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((name, lang, quiet, briefings, floods, watches))
    })?;
    let lang = ask.language.filter(|l| l == "en" || l == "hi").unwrap_or(lang);
    let hi = hi(&lang);
    let mut list = Vec::new();

    // What waits for a yes, as the caller may see it: the kernel decides that, not this list.
    let pending =
        Box::pin(c.call("approvals.list", json!({"state": "pending"}))).await.unwrap_or(Value::Null);
    // An agent set to tell nothing does not disturb; with several in a request, one that may is enough.
    let agents = Box::pin(c.call("agents.list", json!({}))).await.unwrap_or(Value::Null);
    let silent: Vec<&str> = agents
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| a["notify"] == "nothing")
        .filter_map(|a| a["id"].as_str())
        .collect();
    let pending: Vec<&Value> = pending
        .as_array()
        .into_iter()
        .flatten()
        .filter(|a| {
            let who: Vec<&str> =
                a["agents"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            who.is_empty() || who.iter().any(|w| !silent.contains(w))
        })
        .collect();
    let summary = |a: &Value| a["summary"].as_str().unwrap_or_default().to_string();
    let id = |a: &Value| a["id"].as_str().unwrap_or_default().to_string();
    let at = |a: &Value| a["created_at"].as_i64().unwrap_or(now);
    if pending.len() <= ONE_BY_ONE {
        for a in &pending {
            list.push(NoticeLine {
                key: format!("approval:{}", id(a)),
                kind: "needs_you".into(),
                title: if hi {
                    "यह आपकी हाँ का इंतज़ार कर रहा है"
                } else {
                    "This needs you"
                }
                .into(),
                body: summary(a),
                path: format!("/approvals/{}", id(a)),
                things: vec![id(a)],
                at: at(a),
            });
        }
    } else {
        let n = pending.len();
        let mut body: Vec<String> = pending.iter().take(3).map(|a| summary(a)).collect();
        if n > 3 {
            body.push(if hi { format!("और {} और", n - 3) } else { format!("and {} more", n - 3) });
        }
        list.push(NoticeLine {
            key: "needs_you".into(),
            kind: "needs_you".into(),
            title: if hi {
                format!("{n} चीज़ें आपकी हाँ का इंतज़ार कर रही हैं")
            } else {
                format!("{n} things need you")
            },
            body: body.join("\n"),
            path: "/".into(),
            things: pending.iter().map(|a| id(a)).collect(),
            at: pending.iter().map(|a| at(a)).max().unwrap_or(now),
        });
    }

    // Let the task module resolve this actor's current grants. Neither the
    // title of the task nor a person's name belongs in a desktop notification.
    if c.k.ops().get("tasks.assigned").is_some()
        && let Ok(Value::Array(alerts)) = Box::pin(c.call("tasks.assigned", json!({}))).await
        && let Some(first) = alerts.first()
    {
        list.push(NoticeLine {
            key: "assigned".into(),
            kind: "assigned".into(),
            title: if hi {
                "आपको काम सौंपा गया है"
            } else {
                "Work assigned to you"
            }
            .into(),
            body: if hi {
                "काम में अपनी सूची देखें।"
            } else {
                "Open Work to see your tasks."
            }
            .into(),
            path: format!("/work?focus=mine&assigned_space={ws}"),
            things: alerts.iter().filter_map(|v| v["revision"].as_str().map(str::to_owned)).collect(),
            at: first["at"].as_i64().unwrap_or(now),
        });
    }

    add_work_updates(c, &mut list, hi, ask.reply_titles && !quiet).await;

    for b in briefings {
        list.push(NoticeLine {
            key: b.id.clone(),
            kind: "briefing".into(),
            title: super::briefing_text::notice_title(&b.kind, &lang).into(),
            body: b.summary,
            path: "/".into(),
            things: vec![b.id],
            at: b.at,
        });
    }

    // A flood of enquiries, said once by the site and kept a day. Only to someone who may see sites.
    if !floods.is_empty() && Box::pin(c.call("sites.list", json!({}))).await.is_ok() {
        // Newest first, so a site that said it twice is one notice, the latest.
        let mut said = std::collections::HashSet::new();
        for (id, kind, payload, at) in floods {
            let site = serde_json::from_str::<Value>(&payload)
                .ok()
                .and_then(|p| p["site_id"].as_str().map(str::to_string))
                .unwrap_or_default();
            if !said.insert(format!("{site}:{kind}")) {
                continue;
            }
            let full = kind == "full";
            let (title, body) = match (full, hi) {
                (false, false) => ("Many enquiries came at once", "They are kept aside for you to look at."),
                (true, false) => (
                    "Your enquiry form is full",
                    "What was put aside has reached its limit, and new visitors are asked to call or WhatsApp you.",
                ),
                (false, true) => ("एक साथ बहुत सी पूछताछ आईं", "उन्हें आपके देखने के लिए अलग रखा गया है।"),
                (true, true) => (
                    "आपका पूछताछ फ़ॉर्म भर गया है",
                    "अलग रखी पूछताछ की सीमा पूरी हो गई है, और नए लोगों से आपको फ़ोन या WhatsApp करने को कहा जा रहा है।",
                ),
            };
            list.push(NoticeLine {
                key: format!("enquiries:{site}:{kind}"),
                kind: "enquiries".into(),
                title: title.into(),
                body: body.into(),
                path: format!("/?enquiries={site}"),
                things: vec![format!("event:{id}")],
                at,
            });
        }
    }

    // A watched thing that changed, while its insight is open.
    for (id, kind, title, body, at) in watches {
        let stock = kind == STOCK_RETURNED;
        list.push(NoticeLine {
            key: id.clone(),
            kind: "watch".into(),
            title: if stock && hi {
                "उत्पाद का चुना गया विकल्प फिर स्टॉक में है".into()
            } else {
                title
            },
            body,
            path: if stock { "/settings/watching" } else { "/" }.into(),
            things: vec![id],
            at,
        });
    }
    if matches!(c.actor, Actor::Owner) {
        list.extend(reported_routine_failures(c, &ws, now - DAY, hi)?);
    }
    if matches!(c.actor, Actor::Owner)
        && let Some(source) = c.k.ext::<ModelSignInNotices>()
    {
        let now = c.k.now();
        for n in c.read(|db| (source.list)(&c.k, db, &ws, now))? {
            let name = n.provider_name;
            let (title, body) = if hi {
                (
                    "AI का साइन-इन जल्द खत्म होगा",
                    format!("अपने तय काम जारी रखने के लिए AI सेटिंग में {name} में फिर से साइन इन करें।"),
                )
            } else {
                (
                    "AI sign-in expires soon",
                    format!("Sign in to {name} again in AI settings to keep your routines running."),
                )
            };
            list.push(NoticeLine {
                key: format!("ai-sign-in:{}", n.provider_id),
                kind: "ai_sign_in".into(),
                title: title.into(),
                body,
                path: format!("/settings/ai?provider={}", n.provider_id),
                things: vec![n.revision],
                at: n.from,
            });
        }
    }
    Ok(NoticesNow { workspace_id: ws, workspace: name, quiet, list })
}

fn reported_routine_failures(c: &Ctx, ws: &str, since: Ms, hi: bool) -> Result<Vec<NoticeLine>> {
    c.read(|db| {
        let mut q = db.prepare_cached(
            "SELECT e.data->>'$.reported_run', e.at FROM events e
             WHERE e.workspace_id=?1 AND e.topic='routines' AND e.kind='trouble' AND e.at>?2
               AND e.data->>'$.reported_run' IS NOT NULL
               AND NOT EXISTS(SELECT 1 FROM events gone WHERE gone.entity_id=e.entity_id AND gone.seq>e.seq
                 AND gone.workspace_id=e.workspace_id AND gone.topic=e.topic
                 AND (gone.kind IN ('trouble','finished') OR (gone.kind='state'
                   AND gone.data->>'$.event' IN ('pause','remove','resume','recover'))))
             ORDER BY e.seq DESC LIMIT 20",
        )?;
        let rows = q.query_map(params![ws, since], |r| {
            let id: String = r.get(0)?;
            let (title, body) = if hi {
                ("नियमित काम पूरा नहीं हुआ", "कारण देखने के लिए इस बार का काम खोलें।")
            } else {
                ("A routine could not finish", "Open the run to see why.")
            };
            Ok(NoticeLine {
                key: format!("routine-failure:{id}"),
                kind: "routine_failed".into(),
                title: title.into(),
                body: body.into(),
                path: format!("/workflows/runs/{id}"),
                things: vec![id],
                at: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    })
}

pub(super) fn claim(c: &Ctx, revision: &str) -> Result<Option<bool>> {
    let ws = c.workspace()?;
    if !matches!(c.actor, Actor::Owner) {
        return Ok(None);
    }
    let Some(source) = c.k.ext::<ModelSignInNotices>() else { return Ok(None) };
    c.write(|tx| {
        if quiet_until(&util::place(tx, ws)?, &settings(tx, ws)?, tx.now).is_some() {
            return Ok(None);
        }
        (source.claim)(&c.k, tx, ws, revision)
    })
}

async fn add_work_updates(c: &Ctx, list: &mut Vec<NoticeLine>, hi: bool, reply_titles: bool) {
    if c.k.ops().get("runs.notices").is_some() {
        let input = if reply_titles { json!({"reply_titles": true}) } else { json!({}) };
        if let Ok(Value::Array(work)) = Box::pin(c.call("runs.notices", input)).await {
            work_updates(list, &work, hi, reply_titles);
        }
    }
}

// Keep a burst to two notices at most, one for work which needs help and
// one for finished work. Only a single finished reply can have a visual title.
fn work_updates(list: &mut Vec<NoticeLine>, work: &[Value], hi: bool, reply_titles: bool) {
    for done in [false, true] {
        let mut rows = work.iter().filter(|row| (row["kind"] == "finished") == done).peekable();
        let Some(first) = rows.peek().copied() else { continue };
        let things: Vec<_> =
            rows.filter_map(|row| row["revision"].as_str().map(|s| format!("work:{s}"))).collect();
        if things.is_empty() {
            continue;
        }
        let single = things.len() == 1;
        let single_review = single && first["kind"] == "review";
        let title = match (done, hi) {
            (false, true) if single_review => "जवाब जाँचें",
            (false, false) if single_review => "Review the reply",
            (true, true) => "काम पूरा हुआ",
            (true, false) => "Work finished",
            (false, true) => "काम में आपकी मदद चाहिए",
            (false, false) => "Work needs your help",
        };
        let kind = if done { "agent_done" } else { "agent_help" };
        let (body, path) = match (single, first["kind"].as_str(), first["conversation_id"].as_str()) {
            (true, Some("stuck"), _) => (
                if hi {
                    "रुका काम देखें।"
                } else {
                    "Open Work to see the stuck task."
                },
                "/work".into(),
            ),
            (true, reason, Some(id)) => {
                let words = match (reason, hi) {
                    (Some("question"), false) => "Open the chat to answer a question.",
                    (Some("question"), true) => "सवाल का जवाब देने के लिए चैट खोलें।",
                    (Some("connection"), false) => "Open the chat to check a connection.",
                    (Some("connection"), true) => "कनेक्शन जाँचने के लिए चैट खोलें।",
                    (Some("review"), false) => "Open the chat to check the result.",
                    (Some("review"), true) => "नतीजा जाँचने के लिए चैट खोलें।",
                    (Some("stopped"), false) => "Open the chat to see why work stopped.",
                    (Some("stopped"), true) => "काम क्यों रुका, यह देखने के लिए चैट खोलें।",
                    (_, false) => "Open the chat to see the result.",
                    (_, true) => "नतीजा देखने के लिए चैट खोलें।",
                };
                let words =
                    if done && reply_titles { first["reply_title"].as_str().unwrap_or(words) } else { words };
                (words, format!("/chat/{id}"))
            }
            _ => (
                if hi {
                    "अपडेट देखने के लिए होम खोलें।"
                } else {
                    "Open Home to see the updates."
                },
                "/".into(),
            ),
        };
        list.push(NoticeLine {
            key: kind.into(),
            kind: kind.into(),
            title: title.into(),
            body: body.into(),
            path,
            things,
            at: first["at"].as_i64().unwrap_or_default(),
        });
    }
}
