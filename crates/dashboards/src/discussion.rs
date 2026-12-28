//! Comments tied to the card and version that was read, and who may close them.
use crate::{
    doc::{Page, Widget},
    request::{self, RevisionRequest},
    revision, says, store,
};
use chausar_kernel::{Actor, Code, Ctx, Error, Ms, NewEvent, Op, Result, Tx, enum_col, new_id, op::Registry};
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, hash_map::Entry};

chausar_kernel::machine! {
    /// A comment on a dashboard.
    CommentMachine: "dashboard comment" on "dashboard_comments";
    states CommentState {
        Open = "open" ("It waits for an answer."),
        Resolved = "resolved" ("It was dealt with."),
    }
    events CommentEvent { Resolve = "resolve", Reopen = "reopen" }
    Open: Resolve => Resolved;
    Resolved: Reopen => Open;
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CommentIn {
    pub id: String,
    #[serde(default)]
    pub widget: Option<String>,
    pub text: String,
    /// The version that was read. Refused if it is no longer the newest.
    #[serde(default)]
    pub version: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommentResolve {
    pub id: String,
    pub comment: String,
    /// True to resolve, false to open it again.
    pub resolved: bool,
    /// `stamp` of the comment as it was on screen.
    pub stamp: u32,
    /// For the owner: the waiting draft that was on screen, which resolving discards.
    #[serde(default)]
    pub draft: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Comment {
    pub id: String,
    pub widget_id: Option<String>,
    pub text: String,
    pub actor: String,
    pub at: Ms,
    /// The version it was written on. Older comments do not have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// The card's title in that version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// What it speaks of is still as it was in that version.
    pub current: bool,
    pub state: CommentState,
    /// Goes up when it is resolved or opened again. Send it back with a change.
    pub stamp: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by: Option<String>,
    /// Whether the person asking may resolve it or open it again.
    pub may_resolve: bool,
    /// A draft made from it that waits to be published. Only the owner is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// The newest time the agent that made the page was asked for a draft. Only the owner is told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<RevisionRequest>,
    /// The version a draft made from it became.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_version: Option<u32>,
}

/// The parts of a comment that a change is checked against.
pub(crate) struct Subject {
    pub id: String,
    pub widget: Option<String>,
    author: String,
    pub text: String,
    pub version: Option<u32>,
    pub state: CommentState,
    pub stamp: u32,
}

pub(crate) fn find(c: &Connection, ws: &str, dashboard: &str, id: &str) -> Result<Subject> {
    c.query_row(
        "SELECT id, widget_id, actor, version, state, stamp, text FROM dashboard_comments
         WHERE workspace_id=? AND dashboard_id=? AND id=?",
        params![ws, dashboard, id],
        |r| {
            Ok(Subject {
                id: r.get(0)?,
                widget: r.get(1)?,
                author: r.get(2)?,
                version: r.get(3)?,
                state: enum_col(r, "state")?,
                stamp: r.get(5)?,
                text: r.get(6)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| Error::not_found("dashboard comment", id))
}

/// The dashboard is not the one that was on screen.
pub(crate) fn outdated(version: u32) -> Error {
    Error::conflict("Someone changed this dashboard since you opened it.").data(json!({"version": version}))
}
/// The comment is not as it was on screen.
pub(crate) fn moved_on() -> Error {
    Error::conflict("This comment changed since you opened it.")
        .recovery("Look at the discussion again, then choose.")
}

fn card<'a>(pages: &'a [Page], id: &str) -> Option<&'a Widget> {
    pages.iter().flat_map(|p| &p.widgets).find(|w| w.id == id)
}
/// Moving or resizing a card does not change what a comment on it speaks of.
fn same(a: &Widget, b: &Widget) -> bool {
    a.kind == b.kind && a.title == b.title && a.query == b.query && a.options == b.options
}
/// The pages of a version, or `None` when that version is not kept.
pub(crate) fn pages_at(c: &Connection, ws: &str, id: &str, version: u32) -> Result<Option<Vec<Page>>> {
    match store::version_doc(c, ws, id, version) {
        Ok(doc) => Ok(Some(doc.pages)),
        Err(e) if e.code == Code::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
/// Whether the card is now what it was then. A comment on the whole dashboard is about one version.
fn unchanged(now: &store::Dashboard, version: Option<u32>, widget: Option<&str>, then: &[Page]) -> bool {
    match (version, widget) {
        (None, _) => false,
        (Some(v), _) if v == now.version => true,
        (Some(_), None) => false,
        (Some(_), Some(id)) => {
            matches!((card(then, id), card(&now.pages, id)), (Some(a), Some(b)) if same(a, b))
        }
    }
}
pub(crate) fn is_current(c: &Connection, ws: &str, now: &store::Dashboard, s: &Subject) -> Result<bool> {
    let Some(version) = s.version else { return Ok(false) };
    let then = pages_at(c, ws, &now.id, version)?.unwrap_or_default();
    Ok(unchanged(now, s.version, s.widget.as_deref(), &then))
}

/// Resolving is for people: the owner, or whoever wrote the comment.
fn may_resolve(actor: &Actor, author: &str) -> bool {
    match actor {
        Actor::Owner => true,
        Actor::Person { .. } => actor.to_string() == author,
        _ => false,
    }
}

fn load(
    c: &Connection,
    now: Ms,
    ws: &str,
    id: &str,
    who: &Actor,
    only: Option<&str>,
) -> Result<Vec<Comment>> {
    let board = crate::reviewers::full(store::get(c, now, ws, id)?, matches!(who, Actor::Owner))?;
    let mut q = c.prepare(
        "SELECT c.id, c.widget_id, c.text, c.actor, c.at, c.version, c.state, c.stamp, c.resolved_by,
           (SELECT r.id FROM dashboard_revisions r WHERE r.comment_id=c.id AND r.state='ready'),
           (SELECT max(r.result_version) FROM dashboard_revisions r WHERE r.comment_id=c.id AND r.state='published')
         FROM dashboard_comments c WHERE c.workspace_id=?1 AND c.dashboard_id=?2 AND (?3 IS NULL OR c.id=?3)
         ORDER BY c.at, c.rowid",
    )?;
    let mut all = q
        .query_map(params![ws, id, only], |r| {
            let author: String = r.get(3)?;
            Ok(Comment {
                id: r.get(0)?,
                widget_id: r.get(1)?,
                text: r.get(2)?,
                at: r.get(4)?,
                version: r.get(5)?,
                section: None,
                current: false,
                state: enum_col(r, "state")?,
                stamp: r.get(7)?,
                resolved_by: r.get(8)?,
                may_resolve: may_resolve(who, &author),
                draft: if matches!(who, Actor::Owner) { r.get(9)? } else { None },
                request: None,
                published_version: r.get(10)?,
                actor: author,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    // Many comments share a version: read each document once.
    let mut read: HashMap<u32, Vec<Page>> = HashMap::new();
    for comment in &mut all {
        if matches!(who, Actor::Owner) {
            comment.request = request::newest(c, &comment.id)?;
        }
        let Some(version) = comment.version else { continue };
        let then: &[Page] = match read.entry(version) {
            Entry::Occupied(kept) => kept.into_mut(),
            Entry::Vacant(new) => new.insert(pages_at(c, ws, id, version)?.unwrap_or_default()),
        };
        let widget = comment.widget_id.as_deref();
        comment.section = widget.and_then(|w| card(then, w)).map(|w| w.title.clone());
        comment.current = unchanged(&board, Some(version), widget, then);
    }
    Ok(all)
}
fn one(c: &Connection, now: Ms, ws: &str, id: &str, who: &Actor, comment: &str) -> Result<Comment> {
    load(c, now, ws, id, who, Some(comment))?
        .pop()
        .ok_or_else(|| Error::not_found("dashboard comment", comment))
}

fn write(tx: &Tx, ws: &str, i: &CommentIn, who: &Actor) -> Result<Comment> {
    let board = crate::reviewers::edit(tx, ws, &i.id)?;
    let text = i.text.trim();
    if text.is_empty() || text.len() > 4000 {
        return Err(Error::invalid("Write a comment of up to 4,000 characters."));
    }
    if i.version.is_some_and(|v| v != board.version) {
        return Err(outdated(board.version));
    }
    if i.widget.as_deref().is_some_and(|w| card(&board.pages, w).is_none()) {
        return Err(Error::invalid("That widget is not on this dashboard."));
    }
    let id = new_id("cmt");
    tx.execute(
        "INSERT INTO dashboard_comments(id, dashboard_id, workspace_id, widget_id, text, actor, at, version, updated_at)
         VALUES(?,?,?,?,?,?,?,?,?)",
        params![id, i.id, ws, i.widget, text, tx.actor(), tx.now, board.version, tx.now],
    )?;
    tx.emit(NewEvent::new(
        ws,
        "dashboards",
        "commented",
        &i.id,
        if board.restricted {
            // Widget IDs can contain the card title. Only announce a refresh.
            json!({})
        } else {
            json!({"comment": id, "widget": i.widget, "version": board.version})
        },
    ))?;
    one(tx, tx.now, ws, &i.id, who, &id)
}

/// Move a comment on and leave a new stamp, so whatever was read before no longer counts.
pub(crate) fn step(tx: &Tx, id: &str, event: CommentEvent) -> Result<()> {
    tx.advance::<CommentMachine>(id, event, None)?;
    let by = matches!(event, CommentEvent::Resolve).then(|| tx.actor());
    tx.execute("UPDATE dashboard_comments SET stamp=stamp+1, resolved_by=? WHERE id=?", params![by, id])?;
    Ok(())
}

/// Also gives the agent's run that nobody needs any more.
fn resolve(tx: &Tx, ws: &str, i: &CommentResolve, who: &Actor) -> Result<(Comment, Option<String>)> {
    crate::reviewers::edit(tx, ws, &i.id)?;
    let subject = find(tx, ws, &i.id, &i.comment)?;
    if !may_resolve(who, &subject.author) {
        return Err(Error::new(
            Code::Denied,
            "Only the owner or the person who wrote this comment can resolve it or open it again.",
        ));
    }
    let mut unwanted = None;
    // A repeated request, or two people who agree, find it done already.
    if (subject.state == CommentState::Resolved) != i.resolved {
        if subject.stamp != i.stamp {
            return Err(moved_on());
        }
        if i.resolved {
            // The author is not told of a draft, so only the owner's screen can be behind on it.
            let waiting = revision::waiting(tx, &subject.id)?;
            if matches!(who, Actor::Owner) && waiting != i.draft {
                return Err(moved_on());
            }
            if let Some(draft) = waiting {
                revision::drop_draft(tx, &draft)?;
            }
            unwanted = request::halt(tx, &subject.id)?;
        }
        step(tx, &subject.id, if i.resolved { CommentEvent::Resolve } else { CommentEvent::Reopen })?;
    }
    Ok((one(tx, tx.now, ws, &i.id, who, &subject.id)?, unwanted))
}

pub fn register(o: &mut Registry) {
    o.add(
        Op::write("dashboards.comment", "Comment on a dashboard").facts_in(says::of("dashboards.comment")),
        |c: Ctx, i: CommentIn| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| write(tx, &ws, &i, &c.actor))
        },
    );
    o.add(
        Op::read("dashboards.comments", "Comments on a dashboard").facts_in(says::of("dashboards.comments")),
        |c: Ctx, i: crate::Id| async move {
            let ws = c.workspace()?.to_string();
            c.read(|db| {
                let db = db.unchecked_transaction()?;
                load(&db, c.k.now(), &ws, &i.id, &c.actor, None)
            })
        },
    );
    o.add(
        Op::write("dashboards.comment_resolve", "Resolve or reopen a comment")
            .ui_only()
            .for_team()
            .facts_in(says::of("dashboards.comment_resolve")),
        |c: Ctx, i: CommentResolve| async move {
            let ws = c.workspace()?.to_string();
            let (comment, unwanted) = c.write(|tx| resolve(tx, &ws, &i, &c.actor))?;
            request::stop_run(&c.k, &ws, unwanted.as_deref()).await;
            Ok(comment)
        },
    );
}
