//! Taking one person out of the content library: the words of projects and every earlier version
//! of them (a design, a video's captions and transcript, a walkthrough), file names, tags, notes,
//! prompts and what a provider was asked. The kernel's matcher does the finding and the clearing,
//! so a name, an address or a number is caught however it was typed, as a JSON key too.
//!
//! The bytes of pictures, video, audio and documents are not read. A file named after them is
//! renamed; what is shown inside it stays, and the owner is told.

use chausar_kernel::forget::{Who, scrub_table_where, scrub_table_with};
use chausar_kernel::{Forget, Kept, Result, Tx};

pub fn forget(tx: &Tx, f: &Forget) -> Result<Vec<Kept>> {
    let who = Who::new(f)?;
    let ws = Some(f.workspace_id.as_str());
    scrub_table_with(
        tx,
        "content_assets",
        "id",
        &["name", "tags", "rights", "provenance", "meta"],
        ws,
        &who,
    )?;
    scrub_table_with(tx, "content_collections", "id", &["name", "description"], ws, &who)?;
    scrub_table_with(tx, "content_brands", "id", &["name", "body"], ws, &who)?;
    scrub_table_with(tx, "content_projects", "id", &["title", "body"], ws, &who)?;
    // Earlier versions carry no workspace of their own: they belong to this workspace's projects.
    let mine = format!(
        "project_id IN (SELECT id FROM content_projects WHERE workspace_id = '{}')",
        f.workspace_id.replace('\'', "''")
    );
    scrub_table_where(
        tx,
        "content_project_versions",
        "rowid",
        &["title", "body", "note"],
        None,
        &who,
        &mine,
    )?;
    scrub_table_with(tx, "content_renders", "id", &["variant", "preset", "error", "info"], ws, &who)?;
    scrub_table_with(tx, "content_generations", "id", &["prompt", "input", "quote", "error"], ws, &who)?;

    let files: i64 =
        tx.query_row("SELECT count(*) FROM content_assets WHERE workspace_id = ?", [&f.workspace_id], |r| {
            r.get(0)
        })?;
    Ok(if files == 0 {
        vec![]
    } else {
        vec![Kept {
            what: "What the pictures, video, audio and documents in your library show or say".into(),
            why: "Chausar reads the words stored with a file, such as its name, tags and notes, not the file itself. Delete a file from the library if it shows them.".into(),
        }]
    })
}
