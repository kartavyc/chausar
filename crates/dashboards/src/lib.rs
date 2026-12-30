//! Dashboards: documents of pages and widgets over `objects.query` and whitelisted read operations.
//! Drafted from a prompt with strict checks and one repair, versioned, owner takeover, scheduled
//! snapshots, alerts that raise insights, comments, templates, standalone export, and publication
//! as a static snapshot behind an unguessable, revocable link. Nothing is published by default.

mod chat;
mod desktop_page;
mod discussion;
pub mod doc;
pub mod draft;
mod history;
mod link_update;
pub mod measures;
mod page_routine;
mod question;
mod reader_state;
mod records;
pub mod render;
mod report_calendar;
mod report_html;
mod report_research;
mod report_run;
mod reports;
mod request;
mod reviewers;
mod revision;
pub mod says;
mod sharing;
pub use sharing::LinkProtection;
pub mod store;
mod suggest;
pub mod templates;
pub mod waking;
mod watch;
pub mod yes;

use chausar_kernel::{
    Ctx, Effect, Error, JobCtx, JobHandler, Kernel, Migration, Module, NewJob, Op, Outcome, Result, Setup,
};
use doc::Doc;
use render::ReportLanguage;
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use store::{Alert, Dashboard};

pub const MIGRATIONS: &[Migration] = &[
    Migration { module: "dashboards", version: 1, sql: include_str!("schema.sql") },
    Migration { module: "dashboards", version: 2, sql: include_str!("sharing.sql") },
    Migration { module: "dashboards", version: 3, sql: include_str!("reader_state.sql") },
    Migration { module: "dashboards", version: 4, sql: include_str!("discussion.sql") },
    Migration { module: "dashboards", version: 5, sql: include_str!("page_routine.sql") },
    Migration { module: "dashboards", version: 6, sql: include_str!("revision_request.sql") },
    Migration { module: "dashboards", version: 7, sql: include_str!("reviewers.sql") },
    Migration { module: "dashboards", version: 8, sql: include_str!("reviewers/edits.sql") },
    Migration { module: "dashboards", version: 9, sql: include_str!("reviewers/fields.sql") },
    Migration { module: "dashboards", version: 10, sql: include_str!("link_follow.sql") },
];
const SNAPSHOT_JOB: &str = "dashboards.snapshot";

pub struct Dashboards;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Save {
    #[serde(default)]
    pub id: Option<String>,
    pub title: String,
    pub pages: Vec<doc::Page>,
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub note: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Id {
    pub id: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DataIn {
    pub id: String,
    #[serde(default)]
    pub page: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Restore {
    pub id: String,
    pub version: u32,
    /// Version on screen when the user picked the older one.
    #[serde(default)]
    pub current: Option<u32>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Hold {
    pub id: String,
    /// True to take over, false to hand back to agents.
    pub take: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Schedule {
    pub id: String,
    /// `daily`, `weekly`, or leave out to stop.
    #[serde(default)]
    pub every: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AlertIn {
    pub id: String,
    pub alert: Alert,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FromTemplate {
    pub template: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DashboardExport {
    pub id: String,
    /// Language for the report labels. Defaults to English.
    #[serde(default)]
    pub language: ReportLanguage,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Html {
    pub html: String,
    pub filename: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Published {
    /// Path on this engine; shown once, only its hash is kept.
    pub path: String,
    pub token: String,
    /// Shown once to the owner. Neither credential goes into the receipt.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passcode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<chausar_kernel::Ms>,
    /// Who can see it, in words.
    pub audience: String,
}
/// What publishing would put out, fixed by `content`: a yes to publish is a yes to exactly this.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PublishPreview {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protection: Option<LinkProtection>,
    pub content: String,
    pub title: String,
    pub audience: String,
    /// The page that would be published.
    pub html: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PreviewRequest {
    pub id: String,
    /// Use the same report language for preview and publication. Defaults to English.
    #[serde(default)]
    pub language: ReportLanguage,
    #[serde(default)]
    pub protection: Option<LinkProtection>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Publish {
    pub id: String,
    /// Use the same report language for preview and publication. Defaults to English.
    #[serde(default)]
    pub language: ReportLanguage,
    /// Omit only for anyone-with-the-link access. Match the preview exactly.
    #[serde(default)]
    pub protection: Option<LinkProtection>,
    /// `content` from `dashboards.publish_preview`. Publishing is refused if the page has changed.
    pub content: String,
}
pub const AUDIENCE: &str = "Anyone who has the link can see this page, without signing in, until you close the link. It keeps these numbers and does not update.";

/// Run every widget (of one page) as the caller. Failures are reported per widget.
pub async fn data(c: &Ctx, d: &Dashboard, page: Option<&str>) -> Result<Map<String, Value>> {
    let mut out = Map::new();
    for p in d.pages.iter().filter(|p| page.is_none_or(|x| x == p.id)) {
        for w in &p.widgets {
            let v = match doc::run(c, w).await {
                Ok(mut v) if w.kind == "report" => {
                    v["version"] = json!(d.version);
                    v
                }
                Ok(v) => v,
                Err(e) => json!({"error": e.message}),
            };
            out.insert(w.id.clone(), v);
        }
    }
    Ok(out)
}

/// Check a document: shape, then every widget must run. Returns it normalised.
pub async fn check(c: &Ctx, d: Doc) -> Result<Doc> {
    check_changes(c, d, &[]).await
}

async fn check_changes(c: &Ctx, mut d: Doc, prior: &[doc::Page]) -> Result<Doc> {
    let p = doc::changes(c, &mut d, prior).await;
    if !p.is_empty() {
        return Err(Error::invalid("Some widgets do not work yet, so nothing was saved.")
            .detail(p.join("\n"))
            .data(json!({"problems": p})));
    }
    Ok(d)
}

fn when(k: &Kernel, ws: &str, language: ReportLanguage) -> String {
    let format = match language {
        ReportLanguage::En => "%-d %b %Y, %H:%M",
        ReportLanguage::Hi => "%d/%m/%Y, %H:%M",
    };
    let tz = k.db().read(|c| Ok(chausar_kernel::base::workspace(c, ws)?.timezone)).unwrap_or_default();
    let tz: chrono_tz::Tz = tz.parse().unwrap_or(chrono_tz::UTC);
    chrono::DateTime::from_timestamp_millis(k.now())
        .map(|t| t.with_timezone(&tz).format(format).to_string())
        .unwrap_or_default()
}

pub async fn report(c: &Ctx, d: &Dashboard) -> Result<String> {
    Ok(page(c, d).await?.0)
}

/// A preview cannot reopen access after its owner closed every link. Revoked rows stay in place.
fn closed(db: &rusqlite::Connection, id: &str, now: i64) -> Result<i64> {
    Ok(db.query_row(
        "SELECT count(*) FROM dashboard_shares WHERE dashboard_id=? AND (revoked_at IS NOT NULL OR expires_at<=?)",
        params![id, now],
        |r| r.get(0),
    )?)
}

pub async fn page(c: &Ctx, d: &Dashboard) -> Result<(String, String)> {
    let Rendered { html, content, .. } = preview(c, d, None, ReportLanguage::En, Stamp::Include).await?;
    Ok((html, content))
}

// The time of sharing is printed on the finished page, but it must not invalidate
// an approval when the owner takes more than a minute to decide.
enum Stamp {
    Include,
    Omit,
    Update,
}

struct Rendered {
    html: String,
    content: String,
    generation: i64,
    snapshot: String,
    scope: Option<String>,
}

async fn preview(
    c: &Ctx,
    d: &Dashboard,
    protection: Option<LinkProtection>,
    language: ReportLanguage,
    stamp: Stamp,
) -> Result<Rendered> {
    let ws = c.workspace()?.to_string();
    let generation = c.read(|db| closed(db, &d.id, c.k.now()))?;
    // Never read or render live record tables for an exported or public page.
    let mut printable = d.clone();
    for p in &mut printable.pages {
        p.widgets.retain(|w| w.kind != "records");
    }
    if printable.pages.iter().all(|p| p.widgets.is_empty()) && d.pages.iter().any(|p| !p.widgets.is_empty()) {
        return Err(Error::invalid(
            "Live tables stay in the workspace. Add another widget to share a report.",
        ));
    }
    let data = data(c, &printable, None).await?;
    // Keep a working copy in place if any source is unavailable.
    if matches!(stamp, Stamp::Update) && data.values().any(|v| v.get("error").is_some()) {
        return Err(Error::invalid("Some widgets do not work yet, so nothing was saved."));
    }
    let name = c.read(|db| Ok(chausar_kernel::base::workspace(db, &ws)?.name))?;
    let doc = Doc { title: d.title.clone(), pages: printable.pages };
    let mut stable = render::report_in(language, &doc, &data, &name, "");
    let html_len = stable.len();
    let snapshot = hash(&stable);
    let scope = if matches!(stamp, Stamp::Update) {
        Some(link_update::scope(d, &data, &name, language)?)
    } else {
        None
    };
    // Preserve the original key for dashboards whose access has never been revoked.
    if generation != 0 {
        stable.push_str(&format!(":closed:{generation}"));
    }
    if let Some(protection) = protection {
        stable.push_str(&format!(":passcode:{}", protection.duration()));
    }
    let mut content = hash(&stable);
    if !matches!(stamp, Stamp::Update) {
        content.truncate(16);
    }
    let html = match stamp {
        Stamp::Include | Stamp::Update => {
            render::report_in(language, &doc, &data, &name, &when(&c.k, &ws, language))
        }
        Stamp::Omit => {
            stable.truncate(html_len);
            stable
        }
    };
    Ok(Rendered { html, content, generation, snapshot, scope })
}

/// Take a snapshot, keep it, and raise an insight for every alert whose condition now holds.
pub async fn snapshot(c: &Ctx, id: &str) -> Result<store::Snapshot> {
    take(c, id, None).await?.ok_or_else(|| Error::not_found("dashboard", id))
}
async fn take(c: &Ctx, id: &str, timer: Option<(&str, i64)>) -> Result<Option<store::Snapshot>> {
    let ws = c.workspace()?.to_string();
    let mut d = c.read(|db| {
        if timer.is_some() { store::get(db, c.k.now(), &ws, id) } else { reviewers::read(c, db, id) }
    })?;
    // Number history does not retain fixed charts, replies or live record tables.
    for p in &mut d.pages {
        p.widgets.retain(|w| !chat::pinned(w) && !matches!(w.kind.as_str(), "records" | "chart"));
    }
    let data = data(c, &d, None).await?;
    let alerts = c.read(|db| store::alerts(db, &ws, id))?;
    // A timer can be turned off or replaced while its reads are in flight.
    // Save the result and advance its due date together, exactly once.
    let Some(snap) = c.write(|tx| {
        if let Some((job, at)) = timer {
            let changed = tx.execute(
                "UPDATE dashboards SET next_snapshot_at=?1 WHERE id=?2 AND workspace_id=?3
              AND archived_at IS NULL AND schedule IS NOT NULL AND next_snapshot_at<=?4
              AND EXISTS(SELECT 1 FROM jobs WHERE id=?5 AND workspace_id=?3 AND state='running')",
                params![at, id, ws, tx.now, job],
            )?;
            if changed == 0 {
                return Ok(None);
            }
        }
        if timer.is_none() {
            reviewers::edit(tx, &ws, id)?;
        }
        store::snapshot_save(tx, &ws, &d, &Value::Object(data.clone())).map(Some)
    })?
    else {
        return Ok(None);
    };
    for a in alerts.into_iter().filter(|a| a.enabled) {
        let Some(got) = data.get(&a.widget_id).and_then(|v| watch::reading(v, &a)) else {
            continue;
        };
        if c.k.ops().get("insights.raise").is_some() && c.write(|tx| watch::crossed(tx, &ws, &d, &a, got))? {
            let title = d
                .pages
                .iter()
                .flat_map(|p| &p.widgets)
                .find(|w| w.id == a.widget_id)
                .map(|w| w.title.clone())
                .unwrap_or_else(|| a.title.clone());
            let finding = json!({
                "kind": "dashboard_alert", "key": format!("alert:{}", a.id), "fingerprint": snap.id,
                "title": a.title, "body": format!("{} is now {}. The threshold on {} is {}.", watch::label(&a,title), watch::display(&a,got), d.title, watch::display(&a,a.value)),
                "severity": "medium", "evidence": [d.id, snap.id],
                "suggestion": {"title": "Open the dashboard", "op": "dashboards.get", "input": {"id": d.id}},
            });
            // Restriction can race the handoff to the workspace-wide insight.
            let (board, room, version) = (d.id.clone(), ws.clone(), d.version);
            let delivery = c.clone().with_write_check(move |db| {
                let open: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM dashboards WHERE id=? AND workspace_id=? AND version=?
                     AND archived_at IS NULL AND reviewer_revision IS NULL)",
                    params![board, room, version],
                    |r| r.get(0),
                )?;
                open.then_some(()).ok_or_else(chausar_kernel::people::nothing_here)
            });
            if let Err(e) = Box::pin(delivery.call("insights.raise", finding)).await {
                c.write(|tx| watch::retry(tx, &ws, &a, got))?;
                return Err(e);
            }
        }
    }
    Ok(Some(snap))
}

fn next_at(k: &Kernel, every: &str) -> chausar_kernel::Ms {
    k.now() + if every == "weekly" { 7 } else { 1 } * 86_400_000
}

fn token() -> String {
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}
pub fn hash(t: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(t.as_bytes()))
}

#[async_trait::async_trait]
impl Module for Dashboards {
    fn name(&self) -> &'static str {
        "dashboards"
    }
    fn migrations(&self) -> Vec<Migration> {
        MIGRATIONS.to_vec()
    }
    fn forget(
        &self,
        tx: &chausar_kernel::Tx,
        f: &chausar_kernel::Forget,
    ) -> Result<Option<Vec<chausar_kernel::Kept>>> {
        use chausar_kernel::forget::{Who, scrub_table_with};
        // Snapshots and shared pages list records whole: their rows go with the person's ids.
        let (ws, who) = (Some(f.workspace_id.as_str()), Who::new(f)?);
        scrub_table_with(tx, "dashboards", "id", &["title", "doc"], ws, &who)?;
        scrub_table_with(tx, "dashboard_versions", "rowid", &["doc", "note"], None, &who)?;
        scrub_table_with(tx, "dashboard_snapshots", "id", &["data"], ws, &who)?;
        scrub_table_with(tx, "dashboard_comments", "id", &["text"], ws, &who)?;
        scrub_table_with(tx, "dashboard_revisions", "id", &["doc"], ws, &who)?;
        scrub_table_with(tx, "dashboard_revision_requests", "id", &["scope", "problem"], ws, &who)?;
        scrub_table_with(tx, "dashboard_alerts", "id", &["title", "measure"], ws, &who)?;
        scrub_table_with(tx, "dashboard_shares", "token_hash", &["html"], ws, &who)?;
        reader_state::forget(tx, f, &who)?;
        Ok(Some(vec![]))
    }
    fn waking(
        &self,
        c: &rusqlite::Connection,
        ws: &str,
    ) -> Result<Option<Vec<chausar_kernel::hold::Waking>>> {
        waking::waking(c, ws).map(Some)
    }
    fn wake(&self, tx: &chausar_kernel::Tx, ws: &str, keep: &chausar_kernel::hold::Keep) -> Result<()> {
        waking::wake(tx, ws, keep)
    }
    fn register(&self, s: &mut Setup) {
        s.provide(std::sync::Arc::new(chausar_kernel::kernel::SharedPage(store::shareable)));
        s.provide(std::sync::Arc::new(chausar_server::devices::page_reader::EraseAccountReader(
            reader_state::erase_account,
        )));
        s.job(SNAPSHOT_JOB, SnapshotJob);
        s.machine::<discussion::CommentMachine>();
        s.machine::<revision::RevisionMachine>();
        desktop_page::register(s);
        page_routine::register(s);
        request::register(s);
        let o = &mut s.ops;
        measures::register(o);
        chat::register(o);
        question::register(o);
        reports::register(o);
        reviewers::register(o);
        reader_state::register(o);
        link_update::register(o);
        discussion::register(o);
        revision::register(o);
        o.add(
            Op::read("dashboards.list", "Dashboards").facts_in(says::of("dashboards.list")),
            |c: Ctx, _: chausar_kernel::Empty| async move {
                let mut rows = reviewers::list(&c)?;
                for row in &mut rows {
                    reports::strip_sources(row);
                }
                Ok(rows)
            },
        );
        o.add(
            Op::read("dashboards.get", "Open a dashboard").facts_in(says::of("dashboards.get")),
            |c: Ctx, i: Id| async move { reviewers::get(&c, &i.id) },
        );
        o.add(
            Op::write("dashboards.save", "Save a dashboard").facts_in(says::of("dashboards.save"))
                .describe("Creates or changes a dashboard. Widgets read with objects.query or a whitelisted read operation. Every widget must run, or nothing is saved and each problem is listed."),
            |c: Ctx, i: Save| async move {
                let ws = c.workspace()?.to_string();
                let prior = match (i.id.as_deref(),i.version) {
                    (Some(id),Some(version)) if i.pages.iter().flat_map(|p| &p.widgets).any(|w|chat::pinned(w) || matches!(w.kind.as_str(), "records" | "report" | "chart")) => {
                        let saved = c.read(|db|reviewers::read(&c,db,id))?;
                        if saved.version!=version {
                            return Err(Error::conflict("Someone changed this dashboard since you opened it.")
                                .data(json!({"version":saved.version})));
                        }
                        saved.pages
                    }
                    _=>vec![],
                };
                let mut pages=i.pages;
                if pages.iter().any(reports::is_report) {
                    reports::preserve(&mut pages, &prior, i.version.is_some())?;
                }
                let d = check_changes(&c, Doc { title: i.title, pages },&prior).await?;
                let (saved, follow) = c.write(|tx| {
                    let saved = store::save(tx, &ws, i.id.as_deref(), &d, i.version, i.note.as_deref())?;
                    let follow = link_update::prior(&c, tx, &ws, &saved, i.version);
                    Ok((page_routine::made(&c, tx, &ws, saved)?, follow))
                })?;
                // A private save is durable even if the separate publication is interrupted.
                // A gap in the sequence always requires a new review.
                if let Some(prior) = follow {
                    link_update::follow(&c, &saved, prior).await;
                }
                Ok(saved)
            },
        );
        o.add(
            Op::read("dashboards.data", "Numbers for a dashboard").facts_in(says::of("dashboards.data")),
            |c: Ctx, i: DataIn| async move {
                let d = reviewers::get(&c, &i.id)?;
                if d.restricted && i.page.as_ref().is_some_and(|page| !d.pages.iter().any(|p| p.id == *page))
                {
                    return Err(chausar_kernel::people::nothing_here());
                }
                let values = data(&c, &d, i.page.as_deref()).await?;
                // A live widget can finish after a grant is changed or withdrawn.
                if !matches!(c.actor, chausar_kernel::Actor::Owner) {
                    let now = reviewers::get(&c, &i.id)?;
                    if now.version != d.version
                        || now.pages != d.pages
                        || now.reviewer_revision != d.reviewer_revision
                    {
                        return Err(chausar_kernel::people::nothing_here());
                    }
                }
                Ok(values)
            },
        );
        o.add(
            Op::write("dashboards.draft", "Draft a dashboard from a request").facts_in(says::of("dashboards.draft"))
                .describe("Asks an agent for a dashboard, checks every widget, asks once more to fix what failed, and saves only widgets that run."),
            |c: Ctx, i: draft::DraftIn| async move { draft::draft(&c, i).await },
        );
        o.add(
            Op::read("dashboards.versions", "Earlier versions").facts_in(says::of("dashboards.versions")),
            |c: Ctx, i: Id| async move {
                let ws = c.workspace()?.to_string();
                c.read(|db| {
                    let db = db.unchecked_transaction()?;
                    reviewers::read(&c, &db, &i.id)?;
                    store::versions(&db, c.k.now(), &ws, &i.id)
                })
            },
        );
        o.add(
            Op::write("dashboards.restore", "Restore an earlier dashboard version")
                .facts_in(says::of("dashboards.restore")),
            |c: Ctx, i: Restore| async move {
                let ws = c.workspace()?.to_string();
                let (d, current) = c.read(|db| {
                    let db = db.unchecked_transaction()?;
                    let current = reviewers::read(&c, &db, &i.id)?.version;
                    Ok((store::version_doc(&db, &ws, &i.id, i.version)?, current))
                })?;
                if i.current.is_some_and(|v| v != current) {
                    return Err(Error::conflict("Someone changed this dashboard since you opened it.")
                        .data(json!({"version":current})));
                }
                let d = check(&c, d).await?;
                c.write(|tx| {
                    // The source is a saved version from this workspace, never caller-supplied pages.
                    if matches!(c.actor, chausar_kernel::Actor::Owner) {
                        // Restoring an older document must not deliver pre-grant content as a new edit.
                        tx.execute(
                            "DELETE FROM dashboard_page_reviewers WHERE dashboard_id=? AND first_version>?",
                            params![i.id, i.version],
                        )?;
                        return store::save_report(
                            tx,
                            &ws,
                            &i.id,
                            &d,
                            current,
                            &format!("Restored version {}", i.version),
                        );
                    }
                    store::save(
                        tx,
                        &ws,
                        Some(&i.id),
                        &d,
                        Some(current),
                        Some(&format!("Restored version {}", i.version)),
                    )
                })
            },
        );
        o.add(
            Op::write("dashboards.hold", "Take over or hand back a dashboard")
                .facts_in(says::of("dashboards.hold"))
                .describe("When the owner takes over, agents can no longer change it."),
            |c: Ctx, i: Hold| async move {
                let ws = c.workspace()?.to_string();
                c.write(|tx| store::hold(tx, &ws, &i.id, i.take))
            },
        );
        o.add(
            Op::write("dashboards.archive", "Remove a dashboard")
                .facts_in(says::of("dashboards.archive"))
                .describe("Archives it and closes any published link."),
            |c: Ctx, i: Id| async move {
                let ws = c.workspace()?.to_string();
                c.write(|tx| {
                    store::archive(tx, &ws, &i.id)?;
                    history::cancel_timer(tx, &ws, &i.id)
                })?;
                Ok(chausar_kernel::DONE)
            },
        );
        o.add(
            Op::write("dashboards.snapshot", "Keep today's numbers")
                .facts_in(says::of("dashboards.snapshot"))
                .describe("Saves the numbers as they are now and checks alerts."),
            |c: Ctx, i: Id| async move { snapshot(&c, &i.id).await },
        );
        o.add(
            Op::read("dashboards.snapshots", "Snapshot history").facts_in(says::of("dashboards.snapshots")),
            |c: Ctx, i: history::SnapshotList| async move {
                let ws = c.workspace()?.to_string();
                c.read(|db| {
                    let db = db.unchecked_transaction()?;
                    reviewers::read(&c, &db, &i.id)?;
                    history::load(&db, &ws, i, c.k.now())
                })
            },
        );
        o.add(
            Op::write("dashboards.schedule", "Take snapshots on a schedule")
                .facts_in(says::of("dashboards.schedule"))
                .shows_or(yes::schedule),
            |c: Ctx, i: Schedule| async move {
                let ws = c.workspace()?.to_string();
                let next = i.every.as_deref().map(|e| next_at(&c.k, e));
                c.write(|tx| {
                    store::set_schedule(tx, &ws, &i.id, i.every.as_deref(), next)?;
                    history::cancel_timer(tx, &ws, &i.id)?;
                    if let Some(at) = next {
                        tx.enqueue(
                            NewJob::new(&ws, SNAPSHOT_JOB, json!({"id": i.id}))
                                .dedupe(format!("{SNAPSHOT_JOB}:{}", i.id))
                                .at(at),
                        )?;
                    }
                    store::get(tx, tx.now, &ws, &i.id)
                })
            },
        );
        o.add(
            Op::write("dashboards.alert_save", "Watch a number")
                .facts_in(says::of("dashboards.alert_save"))
                .shows_or(yes::alert_save)
                .describe("Raises an insight when a widget's number crosses a line at a snapshot."),
            |c: Ctx, i: AlertIn| async move {
                let ws = c.workspace()?.to_string();
                c.write(|tx| store::alert_save(tx, &ws, &i.id, i.alert))
            },
        );
        o.add(
            Op::read("dashboards.alerts", "Watched numbers").facts_in(says::of("dashboards.alerts")),
            |c: Ctx, i: Id| async move {
                let ws = c.workspace()?.to_string();
                c.read(|db| {
                    let db = db.unchecked_transaction()?;
                    reviewers::read(&c, &db, &i.id)?;
                    store::alerts(&db, &ws, &i.id)
                })
            },
        );
        o.add(
            Op::read("dashboards.templates", "Dashboard templates")
                .facts_in(says::of("dashboards.templates")),
            |_: Ctx, _: chausar_kernel::Empty| async move { Ok(templates::all()) },
        );
        o.add(
            Op::write("dashboards.from_template", "Start from a template")
                .facts_in(says::of("dashboards.from_template")),
            |c: Ctx, i: FromTemplate| async move {
                let ws = c.workspace()?.to_string();
                let t = templates::all()
                    .into_iter()
                    .find(|t| t.id == i.template)
                    .ok_or_else(|| Error::not_found("template", &i.template))?;
                let d = check(&c, t.doc).await?;
                c.write(|tx| {
                    let saved = store::save(tx, &ws, None, &d, None, Some("From a template"))?;
                    page_routine::made(&c, tx, &ws, saved)
                })
            },
        );
        o.add(
            Op::read("dashboards.export", "Export as a report")
                .facts_in(says::of("dashboards.export"))
                .describe("One self-contained HTML page with the numbers as they are now."),
            |c: Ctx, i: DashboardExport| async move {
                let d = c.read(|db| reviewers::read(&c, db, &i.id))?;
                let Rendered { html, .. } = preview(&c, &d, None, i.language, Stamp::Include).await?;
                c.read(|db| reviewers::read(&c, db, &i.id))?;
                Ok(Html {
                    filename: format!(
                        "{}.html",
                        d.title.to_lowercase().replace(|ch: char| !ch.is_ascii_alphanumeric(), "-")
                    ),
                    html,
                })
            },
        );
        o.add(
            Op::read("dashboards.publish_preview", "See what publishing would share").facts_in(says::of("dashboards.publish_preview"))
                .describe("The page as it would be published, who could see it, and `content`, which dashboards.publish needs so the page shared is the page that was approved."),
            |c: Ctx, i: PreviewRequest| async move {
                sharing::check(&c, i.protection)?;
                let d = c.read(|db| reviewers::read(&c,db,&i.id))?;
                reviewers::publishable(&d)?;
                let Rendered { html, content, .. } = preview(&c, &d, i.protection, i.language, Stamp::Include).await?;
                c.read(|db| reviewers::publishable(&reviewers::read(&c,db,&i.id)?))?;
                let html = sharing::with_reader(html, &reader_state::targets(&d.pages)?, None);
                Ok(PublishPreview { protection: i.protection, content, title: d.title, audience: i.protection.map_or(AUDIENCE, LinkProtection::audience).into(), html })
            },
        );
        o.add(
            Op::new(Effect::Publish, "dashboards.publish", "Publish a snapshot").facts_in(|c: Ctx, v: Value| async move {
                // The page as it is now: after a yes, it is published only if this is still the same.
                let mut f = says::of("dashboards.publish")(c.clone(), v.clone()).await;
                if let Ok(i) = serde_json::from_value::<Publish>(v)
                    && let Ok(d) = c.read(|db| reviewers::read(&c,db,&i.id))
                    && !d.restricted
                    && let Ok(Rendered { content, .. }) = preview(&c, &d, i.protection, i.language, Stamp::Omit).await
                {
                    f.content = Some(content);
                }
                f
            })
                .shows_or(yes::publish)
                .describe("Publishes the page from dashboards.publish_preview, named by its `content`, as a read-only page behind a long random link. By default anyone with the link can see it until you unpublish. Owners can choose a passcode and expiry in the preview. It does not update by itself. Refused if the numbers or the layout changed since the preview."),
            |c: Ctx, i: Publish| async move {
                sharing::check(&c, i.protection)?;
                let ws = c.workspace()?.to_string();
                let d = c.read(|db| reviewers::read(&c,db,&i.id))?;
                reviewers::publishable(&d)?;
                let Rendered { html, content, generation, snapshot, .. } = preview(&c, &d, i.protection, i.language, Stamp::Include).await?;
                if content != i.content {
                    return Err(Error::conflict("This dashboard changed since it was shown for sharing, so it was not published.")
                        .recovery("Look at it again, then share what you see.")
                        .data(json!({"content": content})));
                }
                let t = token();
                let h = hash(&t);
                let passcode = i.protection.map(|_| sharing::new_code());
                let digest = passcode.as_ref().map(|code| sharing::digest(&t, code));
                let expires_at = i.protection.map(|p| c.k.now() + p.duration());
                let reader_pages = reader_state::targets(&d.pages)?;
                let snapshot = hash(&format!("{snapshot}:{reader_pages}"));
                let description = match i.protection {
                    Some(protection) => format!("Share \"{}\". {}", d.title, protection.audience()),
                    None => format!("Publish \"{}\" to anyone with the link", d.title),
                };
                let key = format!("dashboards.publish:{}:{}", d.id, content);
                let k = c.k.clone();
                let (ws2, id2, h2) = (ws.clone(), d.id.clone(), h.clone());
                let receipt = c.external("dashboards.publish", &key, &description, json!({"dashboard": d.id, "version": d.version, "content": content}), || async move {
                    let r = k.db().write(|tx| {
                        let current = store::get(tx, tx.now, &ws2, &id2)?;
                        reviewers::publishable(&current)?;
                        if closed(tx, &id2, tx.now)? != generation || current.version != d.version {
                            return Err(Error::conflict("This dashboard changed since it was shown for sharing, so it was not published."));
                        }
                        // A protected page must never coexist with another grant, including
                        // when two different previews race to publish the same page.
                        if current.protected_until.is_some() || (current.published && digest.is_some()) {
                            return Err(Error::conflict("This page already has a link. Stop sharing before making another one."));
                        }
                        tx.execute("INSERT INTO dashboard_shares(token_hash, dashboard_id, workspace_id, html, created_at, code_hash, expires_at, reader_pages, published_version, published_at, snapshot_mark) VALUES(?,?,?,?,?,?,?,?,?,?,?)", params![h2, id2, ws2, html, tx.now, digest, expires_at, reader_pages, d.version, tx.now, snapshot])?;
                        tx.emit(chausar_kernel::NewEvent::new(&ws2, "dashboards", "published", &id2, json!({})))?;
                        Ok(())
                    });
                    match r {
                        Ok(()) => chausar_kernel::Dispatch::Confirmed(json!({"share": &h2[..16]})),
                        Err(e) => chausar_kernel::Dispatch::Rejected(e),
                    }
                })
                .await?;
                // A repeat returns the earlier receipt without inserting a new link. The original
                // token was shown only once, so this call has no usable address to return.
                if receipt.response.as_ref().and_then(|v| v["share"].as_str()) != Some(&h[..16]) {
                    return Err(Error::conflict("This page already has a link. Stop sharing before making another one."));
                }
                Ok(Published { path: format!("/p/{t}"), token: t, passcode, expires_at, audience: i.protection.map_or(AUDIENCE, LinkProtection::audience).into() })
            },
        );
        o.add(Op::write("dashboards.unpublish", "Close every published link").facts_in(says::of("dashboards.unpublish")).describe("The links stop working at once."), |c: Ctx, i: Id| async move {
            let ws = c.workspace()?.to_string();
            let n = c.write(|tx| {
                reviewers::edit(tx, &ws, &i.id)?;
                let n = tx.execute("UPDATE dashboard_shares SET revoked_at=? WHERE dashboard_id=? AND revoked_at IS NULL", params![tx.now, i.id])?;
                tx.emit(chausar_kernel::NewEvent::new(&ws, "dashboards", "unpublished", &i.id, json!({})))?;
                Ok(n)
            })?;
            Ok(json!({"closed": n}))
        });
    }
}

struct SnapshotJob;
#[async_trait::async_trait]
impl JobHandler for SnapshotJob {
    async fn run(&self, j: JobCtx) -> Result<Outcome> {
        let id = j.job.payload.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let ws = j.workspace()?.to_string();
        let timer:Option<(String,i64)> = j.read(|c| {
            Ok(c.query_row(
                "SELECT schedule, next_snapshot_at FROM dashboards WHERE id=? AND workspace_id=? AND archived_at IS NULL
                 AND schedule IS NOT NULL AND next_snapshot_at IS NOT NULL",
                params![id, ws],
                |r| Ok((r.get(0)?,r.get(1)?)),
            ).optional()?)
        })?;
        let Some((every, due)) = timer else { return Outcome::done() };
        if due > j.k.now() {
            return Ok(Outcome::Again { at: due });
        }
        let c = j.k.ctx(chausar_kernel::Actor::system("dashboards"), Some(&ws));
        let at = next_at(&j.k, &every);
        if take(&c, &id, Some((&j.job.id, at))).await?.is_none() {
            return Outcome::done();
        }
        Ok(Outcome::Again { at })
    }
}
