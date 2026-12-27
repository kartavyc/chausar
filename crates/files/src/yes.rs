//! What the owner reads before files are taken away, and the hold that makes the yes cover exactly
//! those files (docs/design/what-a-yes-covers.md). Every file goes by name with its size, when it
//! went to the trash and who put it there; one an agent or a workflow put there says so.

use crate::model::File;
use crate::paths::RelPath;
use crate::store::Store;
use chausar_kernel::shown::{self, Item, Shown};
use chausar_kernel::{Ctx, Facts, Result};
use rusqlite::{Connection, OptionalExtension};

// The labels a yes is held to; the same words are written out where the question is made, so the
// Hindi list finds them. A mismatch refuses every yes (`shown::hold_to_all`), and the tests say so.
pub const TRASH: &str = "Everything in the trash";
pub const FOR_GOOD: &str = "Deleted for good";
pub const TO_TRASH: &str = "Goes to the trash";

/// Who put a file where it is, in words; an agent or a workflow is named as such.
fn by(who: &str) -> String {
    match who.split_once(':') {
        None if who == "owner" => "by you".into(),
        Some(("agent", id)) => format!("by an agent ({id})"),
        Some(("workflow", id)) => format!("by a workflow ({id})"),
        Some(("person", id)) => format!("by a teammate ({id})"),
        _ => format!("by {who}"),
    }
}
fn when(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.format("%-d %b %Y %H:%M UTC").to_string())
        .unwrap_or_default()
}

/// A person, not an agent or a workflow: the owner, a teammate, or a change made on the disk.
fn a_person(who: &str) -> bool {
    who == "owner" || who == "outside" || who.starts_with("person:")
}

/// Each file as an item of an "all of it" question: tied to its id, version and bytes, grouped by
/// who put it there, and first when a person made it or put it there.
pub fn items(c: &Connection, files: &[File]) -> Result<Vec<Item>> {
    let mut out = Vec::with_capacity(files.len());
    for f in files {
        let mut detail = shown::size(f.size);
        let mut put = f.by.clone();
        if let Some(at) = f.trashed_at {
            let who: Option<String> = c
                .query_row(
                    "SELECT actor FROM transitions WHERE entity_id=? AND event='trash' ORDER BY id DESC LIMIT 1",
                    [&f.id],
                    |r| r.get(0),
                )
                .optional()?;
            put = who.unwrap_or_else(|| "someone".into());
            detail += &format!(", put in the trash {}", when(at));
        }
        if f.by != put {
            detail += &format!(", made {}", by(&f.by));
        }
        out.push(Item {
            id: f.id.clone(),
            version: format!("{}:{}:{:?}:{:?}", f.version, f.sha256, f.state, f.trashed_at),
            name: f.path.clone(),
            detail,
            by: Some(format!("Put there {}", by(&put))),
            person: a_person(&f.by) || a_person(&put),
        });
    }
    Ok(out)
}

/// Each folder the files are in, with how many of them it holds.
fn folders(files: &[File]) -> Vec<Shown> {
    let mut n: std::collections::BTreeMap<&str, usize> = Default::default();
    for f in files {
        if let Some((dir, _)) = f.path.rsplit_once('/') {
            *n.entry(dir).or_default() += 1;
        }
    }
    n.into_iter()
        .map(|(d, k)| {
            Shown::new("Folder", if k == 1 { format!("{d}, 1 file") } else { format!("{d}, {k} files") })
        })
        .collect()
}
/// The question: the count first, then each folder, then every file.
fn said(what: &str, c: &Connection, files: &[File], total: Option<String>) -> Result<Vec<Shown>> {
    let mut out = shown::all_of(what, &items(c, files)?, total)?;
    let rest = out.split_off(1);
    out.extend(folders(files));
    out.extend(rest);
    Ok(out)
}
fn total(files: &[File]) -> Option<String> {
    Some(shown::size(files.iter().map(|f| f.size).sum()))
}

/// `files.empty_trash`: every file in the trash.
pub fn empty_trash(s: &Store, ws: &str) -> Result<Vec<Shown>> {
    s.k.db().read(|c| {
        let all = crate::trash::trashed_in(c, ws)?;
        said("Everything in the trash", c, &all, total(&all))
    })
}
/// `files.purge`: the one file, which must be in the trash.
pub fn purge(s: &Store, ws: &str, id: &str) -> Result<Vec<Shown>> {
    s.k.db().read(|c| {
        let f = crate::store::get_row(c, ws, id)?;
        said("Deleted for good", c, std::slice::from_ref(&f), None)
    })
}
/// `files.remove`: the file at the path, or every file under the folder.
pub fn remove(s: &Store, ws: &str, path: &str) -> Result<Vec<Shown>> {
    let rel = RelPath::parse(path)?;
    s.k.db().read(|c| {
        let files: Vec<File> = crate::trash::live_under_in(c, ws, &rel)?;
        said("Goes to the trash", c, &files, total(&files))
    })
}

/// The hold for one of these: the files in the transaction are exactly those the yes was tied to.
pub fn hold(
    agreed: Option<Facts>,
    what: &'static str,
) -> impl Fn(&Connection, &[File]) -> Result<()> + Send + Sync {
    move |c, files| {
        crate::kept::refuse_any(c, files)?;
        shown::hold_to_all(agreed.as_ref(), what, &items(c, files)?)
    }
}
/// What the owner agreed to, when this call runs under a yes.
pub fn agreed(c: &Ctx) -> Result<Option<Facts>> {
    c.agreed()
}
