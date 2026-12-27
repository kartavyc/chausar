//! Approval covers the exact JPEG a person reviewed. The brand and other
//! render inputs can change even when the editable document has not.
use crate::campaign::Campaign;
use crate::projects::{Project, ProjectEvent, ProjectKind, ProjectMachine, ProjectState, Review};
use crate::renders::{Render, RenderFormat, RenderState};
use chausar_kernel::rusqlite::{OptionalExtension, params};
use chausar_kernel::{Error, Result, Tx};
use serde_json::{Value, json};

struct Slide {
    parent: String,
    preset: String,
}

fn slide(tx: &Tx, ws: &str, project: &Project) -> Result<Option<Slide>> {
    let Some(parent) = &project.parent_id else { return Ok(None) };
    if project.kind != ProjectKind::Design {
        return Ok(None);
    }
    let body: Option<String> = tx
        .query_row(
            "SELECT body FROM content_projects WHERE id=? AND workspace_id=? AND kind='campaign'
         AND json_extract(body, '$.carousel') IS NOT NULL",
            params![parent, ws],
            |row| row.get(0),
        )
        .optional()?;
    let Some(body) = body else { return Ok(None) };
    let campaign = Campaign::parse(&serde_json::from_str(&body)?)?;
    Ok(campaign
        .pieces
        .into_iter()
        .flat_map(|p| p.projects)
        .find(|(_, child)| child == &project.id)
        .map(|(preset, _)| Slide { parent: parent.clone(), preset }))
}

fn receipt(parent: &str, r: &Render) -> Value {
    json!({"carousel":parent, "slide":r.project_id, "version":r.project_version,
           "render":r.id, "asset":r.asset_id, "preset":r.preset})
}

/// Called after verifying the supplied render is complete and current and
/// the actor is the owner. The editable project body cannot supply a receipt.
pub(crate) fn approve(tx: &Tx, ws: &str, p: &Project, request: &Review) -> Result<()> {
    let Some(slide) = slide(tx, ws, p)? else { return Ok(()) };
    let invalid = || Error::conflict("Open the finished slide in its carousel to approve it.");
    let id = request.expected_render_id.as_deref().ok_or_else(invalid)?;
    let render = crate::renders::get(tx, ws, id)?;
    if request.expected_version != Some(p.version)
        || request.expected_state != Some(p.state)
        || render.preset.as_deref() != Some(slide.preset.as_str())
        || render.format != RenderFormat::Jpeg
        || render.state != RenderState::Done
        || render.asset_id.is_none()
        || render.project_id != p.id
        || render.project_version != p.version
    {
        return Err(invalid());
    }
    tx.execute(
        "UPDATE content_renders SET info=json_set(info,'$.carousel_review',json(?))
         WHERE workspace_id=? AND id=?",
        params![receipt(&slide.parent, &render).to_string(), ws, id],
    )?;
    Ok(())
}

/// An old approval without the receipt cannot vouch for a new export.
pub(crate) fn reviewed(parent: &str, p: &Project, render: Option<&Render>) -> bool {
    p.parent_id.as_deref() == Some(parent)
        && render.is_some_and(|r| r.info.get("carousel_review") == Some(&receipt(parent, r)))
}

/// Re-read the state in the same transaction that queues the replacement.
/// A parallel approval may have landed after the caller opened this project.
pub(crate) fn replacing(tx: &Tx, ws: &str, p: &Project, preset: &str) -> Result<()> {
    if p.kind != ProjectKind::Design || p.parent_id.is_none() {
        return Ok(());
    }
    let current = crate::projects::get(tx, ws, &p.id)?;
    if current.state == ProjectState::Approved
        && current.version == p.version
        && slide(tx, ws, &current)?.is_some_and(|s| s.preset == preset)
    {
        tx.advance::<ProjectMachine>(&p.id, ProjectEvent::Reopen, Some("carousel slide refreshed"))?;
    }
    Ok(())
}
