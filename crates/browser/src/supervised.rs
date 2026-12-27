//! The host reviews one visible excerpt for one agent. Profile folders and
//! assignments are independent of all existing browser grants and tool paths.
mod admin;
mod window;

use chausar_kernel::base::{WorkspaceState, workspace};
use chausar_kernel::browser_excerpt::{Conversations, Delivery, Recipient, Source};
use chausar_kernel::{Code, Ctx, Error, Op, Result, Setup, new_id};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use window::{Document, Window};

const LIFETIME: Duration = Duration::from_secs(90);
const MAX_REVIEWS: usize = 24;

#[derive(Default)]
struct Sessions {
    windows: tokio::sync::Mutex<HashMap<String, Arc<Window>>>,
    reviews: Mutex<HashMap<String, Review>>,
}

struct Review {
    workspace: String,
    profile: String,
    profile_name: String,
    window: String,
    grant: Assignment,
    recipient: Recipient,
    audience: i64,
    document: Document,
    choices: HashSet<String>,
    expires: Instant,
    approved: Option<(String, String)>, // exact run and excerpt stamp
}

#[derive(Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "SupervisedSiteAssignment")]
struct Assignment {
    id: String,
    origin: String,
    agent_id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GrantId {
    profile: String,
    assignment: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SupervisedSiteReviewIn")]
struct ReviewIn {
    profile: String,
    assignment: String,
    conversation: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SupervisedSiteExcerpt")]
struct Candidate {
    stamp: String,
    text: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SupervisedSiteReview")]
struct Preview {
    review: String,
    origin: String,
    profile_name: String,
    recipient: Recipient,
    excerpts: Vec<Candidate>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(rename = "SupervisedSiteShare")]
struct Share {
    review: String,
    stamp: String,
    question: String,
}

#[derive(Serialize, JsonSchema)]
#[schemars(rename = "SupervisedSiteReply")]
struct Started {
    run_id: String,
}

pub(super) fn stale() -> Error {
    Error::conflict("The site share expired or changed. Review it again on this computer.")
}

fn conversations(c: &Ctx) -> Result<Arc<Conversations>> {
    c.k.ext::<Conversations>().ok_or_else(stale)
}

fn origin(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    (url.scheme() == "https" && url.host().is_some() && url.username().is_empty() && url.password().is_none())
        .then(|| url.origin().ascii_serialization())
}

fn exact(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let normalized = origin(raw);
    let valid = raw.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        && !raw[8..].trim_end_matches('/').contains('/')
        && !raw.ends_with("//")
        && !raw.chars().any(char::is_whitespace)
        && !raw.contains(['@', '\\', '*', '?', '#']);
    normalized
        .filter(|_| valid && raw.len() <= 512)
        .ok_or_else(|| Error::invalid("Enter an exact HTTPS origin, including the port if needed."))
}

fn active(c: &Ctx, db: &Connection) -> Result<()> {
    let ws = c.workspace()?;
    if c.k.stopping().is_cancelled()
        || c.cancel.is_cancelled()
        || workspace(db, ws)?.state != WorkspaceState::Active
        || chausar_kernel::hold::is_held(db, ws)?
    {
        return Err(stale());
    }
    Ok(())
}

fn private(c: &Ctx, db: &Connection) -> Result<i64> {
    active(c, db)?;
    let ws = c.workspace()?;
    let check = c.k.ext::<chausar_kernel::browser_excerpt::Audience>().ok_or_else(stale)?;
    (check.0)(db, ws, c.k.now())
}

fn host(c: &Ctx) -> Result<&str> {
    if !cfg!(unix) {
        return Err(Error::unavailable(
            "Supervised site sharing needs a browser with a private connection on this computer.",
        ));
    }
    if !c.is_host_owner() {
        return Err(Error::new(Code::Denied, "Only the owner on this computer can manage supervised sites."));
    }
    c.read(|db| active(c, db))?;
    c.workspace()
}

fn profile_name(db: &Connection, ws: &str, id: &str) -> Result<String> {
    db.query_row(
        "SELECT name FROM browser_supervised_profiles WHERE id=? AND workspace_id=?",
        params![id, ws],
        |r| r.get(0),
    )
    .optional()?
    .ok_or_else(stale)
}

fn grant(db: &Connection, ws: &str, profile: &str, id: &str) -> Result<Assignment> {
    db.query_row(
        "SELECT id,origin,agent_id FROM browser_supervised_assignments WHERE workspace_id=? AND profile_id=? AND id=?",
        params![ws, profile, id],
        |r| Ok(Assignment { id: r.get(0)?, origin: r.get(1)?, agent_id: r.get(2)? }),
    ).optional()?.ok_or_else(stale)
}

impl Sessions {
    fn reviews(&self) -> std::sync::MutexGuard<'_, HashMap<String, Review>> {
        let mut reviews = self.reviews.lock().unwrap_or_else(|e| e.into_inner());
        reviews.retain(|_, review| review.expires > Instant::now());
        reviews
    }

    async fn window(&self, id: &str, ws: &str) -> Result<Arc<Window>> {
        self.windows
            .lock()
            .await
            .get(id)
            .filter(|w| w.workspace == ws && !w.closed())
            .cloned()
            .ok_or_else(stale)
    }
}

impl Review {
    fn check(&self, c: &Ctx, db: &Connection, run: Option<&str>) -> Result<()> {
        let ws = c.workspace()?;
        if self.workspace != ws
            || self.expires <= Instant::now()
            || self.audience != private(c, db)?
            || profile_name(db, ws, &self.profile)? != self.profile_name
            || grant(db, ws, &self.profile, &self.grant.id)? != self.grant
            || (conversations(c)?.recipient)(
                db,
                ws,
                &self.recipient.conversation_id,
                &self.grant.agent_id,
                run,
            )? != self.recipient
        {
            return Err(stale());
        }
        Ok(())
    }

    async fn excerpt(&self, win: &Window, stamp: &str) -> Result<String> {
        if self.window != win.id || !self.choices.contains(stamp) {
            return Err(stale());
        }
        let (doc, excerpts) = win.excerpts(&self.grant.origin).await?;
        if doc != self.document {
            return Err(stale());
        }
        excerpts.into_iter().find_map(|(id, text)| (id == stamp).then_some(text)).ok_or_else(stale)
    }
}

#[async_trait::async_trait]
impl Source for Arc<Sessions> {
    async fn take(&self, c: &Ctx, run: &str, key: &str) -> Result<String> {
        let review = {
            let mut reviews = self.reviews();
            let review = reviews.get(key).ok_or_else(stale)?;
            if !review.approved.as_ref().is_some_and(|(expected, _)| expected == run)
                || c.actor.run_id() != Some(run)
                || c.actor.agent_id() != Some(review.grant.agent_id.as_str())
                || c.workspace()? != review.workspace
            {
                return Err(stale());
            }
            reviews.remove(key).ok_or_else(stale)?
        };
        c.read(|db| review.check(c, db, Some(run)))?;
        let win = self.window(&review.profile, &review.workspace).await?;
        let (_, stamp) = review.approved.as_ref().ok_or_else(stale)?;
        let text = tokio::time::timeout(Duration::from_secs(12), review.excerpt(&win, stamp))
            .await
            .map_err(|_| stale())??;
        let windows = self.windows.lock().await;
        if !windows.get(&review.profile).is_some_and(|w| Arc::ptr_eq(w, &win)) {
            return Err(stale());
        }
        c.write(|db| {
            review.check(c, db, Some(run))?;
            win.still_current(&review.document)?;
            Ok(text)
        })
    }
}

pub(super) fn start(k: &chausar_kernel::Kernel) -> Result<()> {
    let state = k.ext::<Sessions>().ok_or_else(stale)?;
    let stop = k.stopping();
    tokio::spawn(async move {
        stop.cancelled().await;
        state.reviews().clear();
        state.windows.lock().await.clear();
    });
    Ok(())
}

pub(super) fn register(s: &mut Setup) {
    let state = Arc::new(Sessions::default());
    s.provide(state.clone());
    s.provide(Arc::new(Delivery(Box::new(state))));
    admin::register(s);
    let o = &mut s.ops;

    o.add(
        Op::read("browser.supervised_review", "Review visible text for one agent")
            .owner_only()
            .ui_only()
            .timeout(15),
        |c: Ctx, i: ReviewIn| async move {
            let ws = host(&c)?;
            let chat = conversations(&c)?;
            let (grant, profile_name, recipient, audience) = c.read(|db| {
                let audience = private(&c, db)?;
                let a = grant(db, ws, &i.profile, &i.assignment)?;
                let name = profile_name(db, ws, &i.profile)?;
                let to = (chat.recipient)(db, ws, &i.conversation, &a.agent_id, None)?;
                Ok((a, name, to, audience))
            })?;
            let state = c.k.ext::<Sessions>().ok_or_else(stale)?;
            let win = state.window(&i.profile, ws).await?;
            let (document, found) = win.excerpts(&grant.origin).await?;
            let expires = Instant::now() + LIFETIME;
            let review = Review {
                workspace: ws.into(),
                profile: i.profile,
                profile_name: profile_name.clone(),
                window: win.id.clone(),
                grant: grant.clone(),
                recipient: recipient.clone(),
                audience,
                document,
                choices: found.iter().map(|(stamp, _)| stamp.clone()).collect(),
                expires,
                approved: None,
            };
            let windows = state.windows.lock().await;
            if !windows.get(&review.profile).is_some_and(|w| Arc::ptr_eq(w, &win)) {
                return Err(stale());
            }
            c.read(|db| review.check(&c, db, None))?;
            win.still_current(&review.document)?;
            let mut reviews = state.reviews();
            if reviews.len() >= MAX_REVIEWS {
                return Err(stale());
            }
            let id = new_id("excerpt");
            if !found.is_empty() {
                reviews.insert(id.clone(), review);
            }
            let excerpts = found.into_iter().map(|(stamp, text)| Candidate { stamp, text }).collect();
            Ok(Preview { review: id, origin: grant.origin, profile_name, recipient, excerpts })
        },
    );
    o.add(
        Op::write("browser.supervised_share", "Share a reviewed excerpt with one agent")
            .owner_only()
            .ui_only()
            .timeout(15),
        |c: Ctx, i: Share| async move {
            let ws = host(&c)?;
            let question = i.question.trim();
            if question.is_empty() || question.chars().count() > 1000 {
                return Err(Error::invalid("Write a question for the agent, up to 1,000 characters."));
            }
            let state = c.k.ext::<Sessions>().ok_or_else(stale)?;
            let mut review = {
                let mut reviews = state.reviews();
                let review = reviews.get(&i.review).ok_or_else(stale)?;
                if review.workspace != ws || review.approved.is_some() || !review.choices.contains(&i.stamp) {
                    return Err(stale());
                }
                reviews.remove(&i.review).ok_or_else(stale)?
            };
            c.read(|db| review.check(&c, db, None))?;
            let win = state.window(&review.profile, ws).await?;
            review.excerpt(&win, &i.stamp).await?;
            let windows = state.windows.lock().await;
            if !windows.get(&review.profile).is_some_and(|w| Arc::ptr_eq(w, &win)) {
                return Err(stale());
            }
            // The worker may start as soon as the run commits. It cannot read a
            // half-published approval or receive a preview the owner didn't submit.
            let mut reviews = state.reviews();
            if reviews.len() >= MAX_REVIEWS {
                return Err(stale());
            }
            let run_id = c.write(|tx| {
                review.check(&c, tx, None)?;
                win.still_current(&review.document)?;
                (conversations(&c)?.start)(tx, ws, &review.recipient, &i.review, question)
            })?;
            review.approved = Some((run_id.clone(), i.stamp));
            reviews.insert(i.review, review);
            Ok(Started { run_id })
        },
    );
}

#[cfg(all(test, unix))]
mod tests;
