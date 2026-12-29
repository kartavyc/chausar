//! Private, manually entered observations. Never alter the post or a platform measurement.
use crate::PostState;
use crate::ops::{self, PostView};
use crate::post::{self, Post};
use chausar_connect::connection::{self, ConnectionState};
use chausar_kernel::rusqlite::{Connection, OptionalExtension, params};
use chausar_kernel::{Code, Ctx, Effect, Empty, Error, Ms, Op, Result, Setup, Tx, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct PostCounts {
    enquiries: Option<u64>,
    visits: Option<u64>,
    saves: Option<u64>,
    shares: Option<u64>,
    replies: Option<u64>,
    reach: Option<u64>,
    views: Option<u64>,
    impressions: Option<u64>,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum PostDistribution {
    Organic,
    Paid,
    Mixed,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum PostReport {
    Analytics,
    Records,
    Both,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(rename_all = "snake_case")]
enum PostPlacement {
    FeedPhoto,
    FeedVideo,
    Reel,
    Story,
    Carousel,
    Text,
    Short,
    Video,
}

#[derive(Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
struct PostReading {
    published: Ms,
    days: u8,
    /// Exact connection id, or a short business code for a post made by hand.
    account: String,
    offer: String,
    format: PostPlacement,
    delivery: PostDistribution,
    source: PostReport,
    tag: String,
    counts: PostCounts,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostResultsIn {
    /// Choose one exact post, or the month shown in the posting calendar.
    id: Option<String>,
    month: Option<String>,
    days: u8,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PostResultKey {
    id: String,
    days: u8,
    revision: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SavePostResult {
    key: PostResultKey,
    reading: PostReading,
}

#[derive(Serialize, JsonSchema)]
struct PostResult {
    post: PostView,
    revision: String,
    /// An unavailable account or a broken record must never enter a comparison.
    blocked: bool,
    /// Manually entered, even when copied from analytics. Never verified by a provider.
    owner_entered: bool,
    ambiguous_tag: bool,
    saved_at: Option<Ms>,
    reading: Option<PostReading>,
}

fn owner(c: &Ctx) -> Result<&str> {
    if !c.is_host_owner() || c.is_local_script() || c.approval().is_some() || c.model_request().is_some() {
        return Err(Error::new(Code::Denied, "Only the owner can use this."));
    }
    c.workspace()
}

fn invalid() -> Error {
    Error::invalid("These post results are incomplete or invalid.")
        .recovery("Check the account, publication time, report and counts for the full period.")
}
fn stale() -> Error {
    Error::new(Code::Conflict, "The post, account or saved results changed.")
        .recovery("Reopen the results and check the account and figures before trying again.")
}

fn code(s: &str) -> bool {
    // Codes, never URLs, customer contact fields or arbitrary report notes.
    (1..=32).contains(&s.chars().count())
        && s.starts_with(|c: char| {
            c.is_ascii_lowercase() || matches!(c, 'ऄ'..='ह' | 'ऽ' | 'ॐ' | 'क़'..='ॡ' | 'ॱ'..='ॿ')
        })
        && s.bytes().filter(u8::is_ascii_digit).count() <= 4
        && s.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | 'ऀ'..='ॣ' | 'ॱ'..='ॿ')
        })
}

impl PostReading {
    fn valid(&self, p: &Post, days: u8, now: Ms) -> bool {
        let c = &self.counts;
        let values = [c.enquiries, c.visits, c.saves, c.shares, c.replies, c.reach, c.views, c.impressions];
        let publication = match p.state {
            PostState::Done => p.said_posted_at == Some(self.published),
            PostState::Posted if p.done_how.as_deref() == Some("the platform accepted it") => {
                p.done_at == Some(self.published)
            }
            // A lookup establishes an upper bound, never a publication time.
            PostState::Posted if p.done_how.as_deref() == Some("found on the account") => {
                p.done_at.is_some_and(|at| self.published <= at)
            }
            _ => false,
        };
        publication
            && self.published > 0
            && self.days == days
            && matches!(days, 1 | 7)
            && self.published <= now.saturating_sub(i64::from(days) * 86_400_000)
            && match &p.connection_id {
                Some(id) => self.account == *id,
                None => code(&self.account),
            }
            && code(&self.offer)
            && (code(&self.tag) || (self.tag.is_empty() && c.visits.is_none() && c.enquiries.is_none()))
            && values.iter().any(Option::is_some)
            && values.into_iter().flatten().all(|v| v <= 9_007_199_254_740_991)
    }
}

fn digest(value: serde_json::Value) -> String {
    hex::encode(Sha256::digest(value.to_string()))
}

struct Target {
    binding: String,
    available: bool,
}

fn identity(k: &connection::Connection) -> serde_json::Value {
    json!([k.connector, k.account.as_ref().map(|a| &a.id), k.belongs_to.as_ref().map(|b| (&b.type_, &b.id))])
}

fn target(c: &Connection, p: &Post, now: Ms) -> Result<Target> {
    let mut available = true;
    let mut account = None;
    if let Some(id) = &p.connection_id {
        match connection::get(c, &p.workspace_id, id) {
            Ok(k) => {
                available = k.connector == p.channel
                    && !k.orphaned
                    && k.state == ConnectionState::Ready
                    && k.expires_at.is_none_or(|until| until > now)
                    && k.account.as_ref().is_some_and(|a| !matches!(a.id.trim(), "" | "null" | ":"))
                    && (k.belongs_to.is_none() || p.about_id.is_some());
                account = Some(identity(&k));
            }
            Err(e) if e.code == Code::NotFound => available = false,
            Err(e) => return Err(e),
        }
    }
    Ok(Target { binding: binding(p, account), available })
}

fn binding(p: &Post, identity: Option<serde_json::Value>) -> String {
    digest(json!([
        p.workspace_id,
        p.id,
        p.seen,
        p.state,
        p.done_how,
        p.done_at,
        p.said_posted_at,
        p.link,
        p.platform_id,
        identity
    ]))
}

// Bind connected posts at completion, before even the first review. Older posts bind on first entry.
pub(crate) fn remember_account(
    tx: &Tx,
    ws: &str,
    id: &str,
    sent_from: Option<&connection::Connection>,
) -> Result<()> {
    let p = post::get(tx, ws, id)?;
    if p.connection_id.is_some() {
        // The connector may have changed while the platform was answering.
        let bound = match sent_from {
            Some(k) => binding(&p, Some(identity(k))),
            None => target(tx, &p, tx.now)?.binding,
        };
        for days in [1, 7] {
            tx.execute(
                "INSERT INTO social_results(post_id,days,binding,generation) VALUES(?,?,?,?)",
                params![id, days, bound, new_id("obs")],
            )?;
        }
    }
    Ok(())
}

#[derive(Default)]
struct Stored {
    binding: Option<String>,
    generation: Option<String>,
    previous: Option<String>,
    reading: Option<String>,
    saved_at: Option<Ms>,
}

fn load(c: &Connection, id: &str, days: u8) -> Result<Stored> {
    Ok(c.query_row(
        "SELECT binding,generation,previous,reading,saved_at FROM social_results WHERE post_id=? AND days=?",
        params![id, days],
        |r| {
            Ok(Stored {
                binding: r.get(0)?,
                generation: r.get(1)?,
                previous: r.get(2)?,
                reading: r.get(3)?,
                saved_at: r.get(4)?,
            })
        },
    )
    .optional()?
    .unwrap_or_default())
}

fn review(c: &Connection, p: Post, days: u8, now: Ms) -> Result<(PostResult, Stored, Target)> {
    if !matches!(p.state, PostState::Done | PostState::Posted) || !matches!(days, 1 | 7) {
        return Err(invalid());
    }
    let target = target(c, &p, now)?;
    let stored = load(c, &p.id, days)?;
    let ws = p.workspace_id.clone();
    let post = ops::view(c, &ws, p)?;
    let revision =
        digest(json!([target.binding, target.available, post.account, post.client, days, stored.generation]));
    let owner_entered = stored.reading.is_some();
    let mut reading = stored
        .reading
        .as_deref()
        .and_then(|s| serde_json::from_str::<PostReading>(s).ok())
        .filter(|r| stored.saved_at.is_some_and(|at| at <= now && r.valid(&post.post, days, at)));
    let blocked = !target.available
        || stored.binding.as_ref().is_some_and(|b| *b != target.binding)
        || (owner_entered && reading.is_none());
    if blocked {
        reading = None;
    }
    let mut ambiguous_tag = false;
    if let Some(r) = &reading
        && !r.tag.is_empty()
    {
        ambiguous_tag = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM social_results r JOIN social_posts p ON p.id=r.post_id
             WHERE r.reading IS NOT NULL AND json_extract(r.reading,'$.tag')=? AND p.workspace_id=? AND p.id<>?)",
            params![r.tag,post.post.workspace_id,post.post.id], |r| r.get(0))?;
    }
    Ok((
        PostResult {
            post,
            revision,
            blocked,
            owner_entered,
            ambiguous_tag,
            saved_at: stored.saved_at,
            reading,
        },
        stored,
        target,
    ))
}

fn list(ctx: &Ctx, i: PostResultsIn) -> Result<Vec<PostResult>> {
    let ws = owner(ctx)?;
    let now = ctx.k.now();
    if !matches!(i.days, 1 | 7) {
        return Err(invalid());
    }
    ctx.read(|c| {
        if let (Some(id), None) = (&i.id, &i.month) {
            return Ok(vec![review(c, post::get(c, ws, id)?, i.days, now)?.0]);
        }
        let (None, Some(month)) = (&i.id, &i.month) else { return Err(invalid()) };
        let (_, from, to) = ops::month_range(ops::tz(c, ws), Some(month), now)?;
        let mut q = c.prepare(
            "SELECT * FROM social_posts WHERE workspace_id=? AND due_at>=? AND due_at<?
             AND state IN ('done','posted') ORDER BY due_at DESC,id DESC",
        )?;
        q.query_map(params![ws, from, to], post::load)?
            .map(|row| review(c, row?, i.days, now).map(|r| r.0))
            .collect()
    })
}

fn change(ctx: &Ctx, key: PostResultKey, reading: Option<PostReading>) -> Result<Empty> {
    let ws = owner(ctx)?;
    ctx.write(|tx| {
        let p = post::get(tx, ws, &key.id)?;
        let (current, old, target) = review(tx, p, key.days, tx.now)?;
        if let Some(r) = &reading {
            if current.blocked {
                return Err(stale());
            }
            if !r.valid(&current.post.post, key.days, tx.now) {
                return Err(invalid());
            }
            let other_days = if key.days == 1 { 7 } else { 1 };
            let other = load(tx, &key.id, other_days)?;
            if other.binding.is_some_and(|b| b != target.binding) {
                return Err(stale());
            }
            if let Some(value) = other.reading {
                let other: PostReading = serde_json::from_str(&value).map_err(|_| stale())?;
                if other.account != r.account || other.published != r.published {
                    return Err(Error::invalid(
                        "Both periods must use the same account and publication time.",
                    )
                    .recovery("Check the other period and remove incorrect results first."));
                }
            }
        }
        let same = if reading.is_none() { !current.owner_entered } else { current.reading == reading };
        if same && (key.revision == current.revision || Some(&key.revision) == old.previous.as_ref()) {
            return Ok(Empty {});
        }
        if key.revision != current.revision {
            return Err(stale());
        }
        let value = reading.as_ref().map(serde_json::to_string).transpose()?;
        tx.execute(
            "INSERT INTO social_results(post_id,days,binding,generation,previous,reading,saved_at)
            VALUES(?,?,?,?,?,?,?) ON CONFLICT(post_id,days) DO UPDATE SET generation=excluded.generation,
            previous=excluded.previous,reading=excluded.reading,saved_at=excluded.saved_at",
            params![
                key.id,
                key.days,
                target.binding,
                new_id("obs"),
                key.revision,
                value,
                value.as_ref().map(|_| tx.now)
            ],
        )?;
        // Invalidate reads without leaking counts, tags or sources into the shared feed.
        post::changed(tx, &key.id)?;
        Ok(Empty {})
    })
}

pub(crate) fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("social.results", "Review private post results").ui_only().owner_only(),
        |c: Ctx, i: PostResultsIn| async move { list(&c, i) },
    );
    s.ops.add(
        Op::write("social.save_result", "Save private post results").ui_only().owner_only(),
        |c: Ctx, i: SavePostResult| async move { change(&c, i.key, Some(i.reading)) },
    );
    s.ops.add(
        Op::new(Effect::Delete, "social.remove_result", "Remove private post results").ui_only().owner_only(),
        |c: Ctx, i: PostResultKey| async move { change(&c, i, None) },
    );
}
