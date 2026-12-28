//! A draft made from one open comment. The dashboard stays as it is until its owner publishes the
//! draft in a step of its own. Until then nobody else can read it or learn that it exists. This is
//! about the dashboard in the workspace: public links are `dashboards.publish`.
use crate::{
    check_changes,
    discussion::{self, CommentEvent, CommentState, Subject},
    doc::{Doc, Page, Widget, page_ids},
    reports,
    request::{self, RevisionRequest},
    says,
    store::{self, Dashboard},
};
use chausar_kernel::{Code, Ctx, Error, Ms, Op, Result, Tx, enum_col, new_id, op::Registry};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

chausar_kernel::machine! {
    /// A draft made from a comment.
    RevisionMachine: "dashboard draft" on "dashboard_revisions";
    states RevisionState {
        Ready = "ready" ("The draft waits for the owner."),
        Published = "published" final ("The draft became the dashboard."),
        Discarded = "discarded" final ("The draft was put aside."),
    }
    events RevisionEvent { Publish = "publish", Discard = "discard" }
    Ready: Publish => Published, Discard => Discarded;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionDraft {
    pub id: String,
    /// The open comment it answers.
    pub comment: String,
    /// `stamp` of that comment as it was on screen.
    pub stamp: u32,
    /// The version the pages were made from.
    pub version: u32,
    pub pages: Vec<Page>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RevisionRef {
    pub id: String,
    pub revision: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RevisionField {
    Title,
    Chart,
    Width,
    Height,
    /// Column and row, counted from one.
    Place,
    Note,
    AddNote,
}
/// One difference between the dashboard and the draft, worked out from the two documents.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct RevisionChange {
    pub widget_id: String,
    /// The card's title before the draft, or the title of the note it adds.
    pub card: String,
    pub field: RevisionField,
    pub before: String,
    pub after: String,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DashboardRevision {
    pub id: String,
    pub comment_id: String,
    pub base_version: u32,
    pub state: RevisionState,
    pub at: Ms,
    /// Everything publishing would change.
    pub changes: Vec<RevisionChange>,
    /// It can still be published: the dashboard and the comment are as they were.
    pub current: bool,
    /// The request it came from, when the agent that made the page wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<RevisionRequest>,
}

pub(crate) const CHARTS: &[&str] = &["bar", "line", "area", "pie", "funnel"];

fn too_much() -> Error {
    Error::invalid(
        "A draft can change a card's title, size, place, chart type or note text, and add notes. Nothing else.",
    )
    .recovery("Make other changes on the dashboard itself.")
}
fn text(w: &Widget) -> &str {
    w.options.get("text").and_then(serde_json::Value::as_str).unwrap_or_default()
}

/// Every difference in words the owner can check. A draft with one that cannot be shown is refused,
/// so publishing never does more than the screen says.
pub(crate) fn changes(before: &[Page], after: &[Page]) -> Result<Vec<RevisionChange>> {
    if before.len() != after.len() {
        return Err(too_much());
    }
    let mut out = Vec::new();
    for (old, new) in before.iter().zip(after) {
        if old.id != new.id || old.title != new.title || new.widgets.len() < old.widgets.len() {
            return Err(too_much());
        }
        for (a, b) in old.widgets.iter().zip(&new.widgets) {
            let mut add = |field, before: String, after: String| {
                if before != after {
                    out.push(RevisionChange {
                        widget_id: a.id.clone(),
                        card: a.title.clone(),
                        field,
                        before,
                        after,
                    });
                }
            };
            let chart = CHARTS.contains(&a.kind.as_str()) && CHARTS.contains(&b.kind.as_str());
            let mut options = b.options.clone();
            if a.kind == "text" && b.options.get("text").is_some_and(serde_json::Value::is_string) {
                match a.options.get("text") {
                    Some(t) => options.insert("text".into(), t.clone()),
                    None => options.remove("text"),
                };
            }
            if a.id != b.id || a.query != b.query || options != a.options || (a.kind != b.kind && !chart) {
                return Err(too_much());
            }
            add(RevisionField::Title, a.title.clone(), b.title.clone());
            add(RevisionField::Chart, a.kind.clone(), b.kind.clone());
            if a.kind == "text" {
                add(RevisionField::Note, text(a).into(), text(b).into());
            }
            let (from, to) = (a.layout, b.layout);
            add(RevisionField::Width, from.w.to_string(), to.w.to_string());
            add(RevisionField::Height, from.h.to_string(), to.h.to_string());
            // Not checked for size yet, so the largest number a caller can send must not overflow.
            let place = |x: u32, y: u32| format!("{}, {}", u64::from(x) + 1, u64::from(y) + 1);
            add(RevisionField::Place, place(from.x, from.y), place(to.x, to.y));
        }
        for w in &new.widgets[old.widgets.len()..] {
            if w.kind != "text" || w.query.is_some() || w.options.len() != 1 || text(w).trim().is_empty() {
                return Err(too_much());
            }
            out.push(RevisionChange {
                widget_id: w.id.clone(),
                card: w.title.clone(),
                field: RevisionField::AddNote,
                before: String::new(),
                after: text(w).into(),
            });
        }
    }
    Ok(out)
}

/// A comment and the version it was read with, as they were on screen.
pub(crate) struct Seen<'a> {
    pub id: &'a str,
    pub comment: &'a str,
    pub stamp: u32,
    pub version: u32,
}
impl RevisionDraft {
    fn seen(&self) -> Seen<'_> {
        Seen { id: &self.id, comment: &self.comment, stamp: self.stamp, version: self.version }
    }
}

/// The dashboard, if it, the comment and the card it speaks of are all as they were on screen.
pub(crate) fn basis(c: &Connection, now: Ms, ws: &str, i: Seen) -> Result<(Dashboard, Subject)> {
    let board = store::get(c, now, ws, i.id)?;
    if board.version != i.version {
        return Err(discussion::outdated(board.version));
    }
    let subject = discussion::find(c, ws, i.id, i.comment)?;
    if subject.state != CommentState::Open {
        return Err(Error::new(Code::NotAllowedNow, "This comment is resolved.")
            .recovery("Open it again to draft a revision from it."));
    }
    if subject.stamp != i.stamp {
        return Err(discussion::moved_on());
    }
    if !discussion::is_current(c, ws, &board, &subject)? {
        return Err(Error::conflict("What this comment speaks of has changed since it was written.")
            .recovery("Write a new comment on the dashboard as it is now."));
    }
    Ok((board, subject))
}

/// The draft of a comment that waits to be published.
pub(crate) fn waiting(c: &Connection, comment: &str) -> Result<Option<String>> {
    Ok(c.query_row(
        "SELECT id FROM dashboard_revisions WHERE comment_id=? AND state='ready'",
        [comment],
        |r| r.get(0),
    )
    .optional()?)
}
pub(crate) fn drop_draft(tx: &Tx, id: &str) -> Result<()> {
    tx.advance::<RevisionMachine>(id, RevisionEvent::Discard, None)?;
    Ok(())
}

struct Stored {
    id: String,
    comment: String,
    base: u32,
    doc: Doc,
    state: RevisionState,
    at: Ms,
}
fn find(c: &Connection, ws: &str, dashboard: &str, id: &str) -> Result<Stored> {
    let (comment, base, doc, state, at): (_, _, String, _, _) = c
        .query_row(
            "SELECT comment_id, base_version, doc, state, created_at FROM dashboard_revisions
             WHERE workspace_id=? AND dashboard_id=? AND id=?",
            params![ws, dashboard, id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, enum_col(r, "state")?, r.get(4)?)),
        )
        .optional()?
        .ok_or_else(|| Error::not_found("dashboard draft", id))?;
    Ok(Stored { id: id.into(), comment, base, doc: serde_json::from_str(&doc)?, state, at })
}

fn view(c: &Connection, now: Ms, ws: &str, i: &RevisionRef) -> Result<DashboardRevision> {
    let board = store::get(c, now, ws, &i.id)?;
    let s = find(c, ws, &i.id, &i.revision)?;
    let subject = discussion::find(c, ws, &i.id, &s.comment)?;
    let mut base = store::version_doc(c, ws, &i.id, s.base)?;
    page_ids(&mut base.pages);
    Ok(DashboardRevision {
        changes: changes(&base.pages, &s.doc.pages)?,
        current: s.state == RevisionState::Ready
            && board.version == s.base
            && subject.state == CommentState::Open,
        request: request::behind(c, &s.id)?,
        id: s.id,
        comment_id: s.comment,
        base_version: s.base,
        state: s.state,
        at: s.at,
    })
}

/// Keep a checked document as the draft that waits for the owner.
pub(crate) fn keep(tx: &Tx, ws: &str, i: Seen, doc: &Doc) -> Result<String> {
    let id = new_id("rvs");
    tx.execute(
        "INSERT INTO dashboard_revisions(id, workspace_id, dashboard_id, comment_id, base_version, doc, state, actor, created_at, updated_at)
         VALUES(?,?,?,?,?,?,'ready',?,?,?)",
        params![id, ws, i.id, i.comment, i.version, serde_json::to_string(doc)?, tx.actor(), tx.now, tx.now],
    )?;
    // No event: everyone in the workspace would hear it.
    Ok(id)
}

async fn draft(c: &Ctx, i: RevisionDraft) -> Result<DashboardRevision> {
    let ws = c.workspace()?.to_string();
    let (board, _) = c.read(|db| basis(db, c.k.now(), &ws, i.seen()))?;
    let mut pages = i.pages.clone();
    reports::preserve(&mut pages, &board.pages, true)?;
    // Looked at before any card runs: a draft with another question in it is never asked.
    if changes(&board.pages, &pages)?.is_empty() {
        return Err(Error::invalid("This draft changes nothing yet."));
    }
    let doc = check_changes(c, Doc { title: board.title, pages }, &board.pages).await?;
    c.write(|tx| {
        // The cards took time to run, so everything is looked at again with the save.
        let (board, _) = basis(tx, tx.now, &ws, i.seen())?;
        changes(&board.pages, &doc.pages)?;
        // Its answer would otherwise come to a comment that has a draft already.
        if request::working(tx, &i.comment)? {
            return Err(request::busy());
        }
        if let Some(old) = waiting(tx, &i.comment)? {
            drop_draft(tx, &old)?;
        }
        let id = keep(tx, &ws, i.seen(), &doc)?;
        view(tx, tx.now, &ws, &RevisionRef { id: i.id.clone(), revision: id })
    })
}

fn publish(tx: &Tx, ws: &str, i: &RevisionRef) -> Result<Dashboard> {
    let board = store::get(tx, tx.now, ws, &i.id)?;
    let s = find(tx, ws, &i.id, &i.revision)?;
    match s.state {
        // The first answer was lost. What it made is still there, so this is not a second time.
        RevisionState::Published => return Ok(board),
        RevisionState::Discarded => return Err(gone()),
        RevisionState::Ready => {}
    }
    if board.version != s.base {
        return Err(discussion::outdated(board.version));
    }
    if discussion::find(tx, ws, &i.id, &s.comment)?.state != CommentState::Open {
        return Err(discussion::moved_on());
    }
    let saved = store::save(
        tx,
        ws,
        Some(&i.id),
        &s.doc,
        Some(s.base),
        Some("Published a draft made from a comment"),
    )?;
    tx.advance::<RevisionMachine>(&s.id, RevisionEvent::Publish, None)?;
    tx.execute("UPDATE dashboard_revisions SET result_version=? WHERE id=?", params![saved.version, s.id])?;
    discussion::step(tx, &s.comment, CommentEvent::Resolve)?;
    Ok(saved)
}
fn gone() -> Error {
    Error::new(Code::NotAllowedNow, "This draft was already put aside.")
        .recovery("Draft a new revision from the comment.")
}

fn discard(tx: &Tx, ws: &str, i: &RevisionRef) -> Result<()> {
    store::get(tx, tx.now, ws, &i.id)?;
    match find(tx, ws, &i.id, &i.revision)?.state {
        RevisionState::Ready => drop_draft(tx, &i.revision),
        RevisionState::Discarded => Ok(()),
        RevisionState::Published => {
            Err(Error::new(Code::NotAllowedNow, "This draft is already part of the dashboard.")
                .recovery("Go back to an earlier version to undo it."))
        }
    }
}

/// All four are the owner's alone (`owner_only`, also for the read) and off the agents' list.
pub fn register(o: &mut Registry) {
    o.add(
        Op::write("dashboards.revision_draft", "Draft a revision from a comment")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.revision_draft")),
        |c: Ctx, i: RevisionDraft| async move { draft(&c, i).await },
    );
    o.add(
        Op::read("dashboards.revision", "Look at a draft revision")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.revision")),
        |c: Ctx, i: RevisionRef| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| view(db, c.k.now(), &ws, &i))
        },
    );
    o.add(
        Op::write("dashboards.revision_publish", "Publish a draft revision to the dashboard")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.revision_publish")),
        |c: Ctx, i: RevisionRef| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| publish(tx, &ws, &i))
        },
    );
    o.add(
        Op::write("dashboards.revision_discard", "Discard a draft revision")
            .ui_only()
            .owner_only()
            .facts_in(says::of("dashboards.revision_discard")),
        |c: Ctx, i: RevisionRef| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| discard(tx, &ws, &i))?;
            Ok(chausar_kernel::DONE)
        },
    );
}
