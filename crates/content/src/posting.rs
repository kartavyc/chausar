//! What Content hands to Posts: a finished piece as one record, with its file in Files.
//!
//! A piece goes out only once its project is approved and has been rendered at the approved version
//! (the same rule as the campaign pack). The approved picture's bytes are put in Files, and what comes
//! back names that file, its hash and everything that must go with it: the words, the description
//! (only if the piece has one; it is never made up), the lines that must be in the words and whether
//! the picture was made with AI. Posts ties its yes to that file's hash, so a render made afterwards
//! is another file and takes the yes back.

use crate::assets;
use crate::brand;
use crate::campaign::Campaign;
use crate::projects::{self, ProjectKind, ProjectState};
use base64::Engine as _;
use chausar_kernel::{Code, Ctx, Error, Op, Result, Setup};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PieceToPost {
    /// The campaign.
    pub campaign_id: String,
    pub piece_id: String,
    /// One of the piece's formats, such as `instagram_portrait`. Leave it out if the piece has one.
    #[serde(default)]
    pub format: Option<String>,
    /// Require this exact preview, including approval and brand.
    pub expected_piece: Option<String>,
    /// Also check the right to use this picture in a paid advert.
    #[serde(default)]
    pub ad: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PieceForPost {
    pub campaign_id: String,
    pub piece_id: String,
    pub format: String,
    pub project_id: String,
    /// The version of the project that was approved and rendered.
    pub project_version: i64,
    pub asset_id: String,
    /// The picture in Files.
    pub file_id: String,
    pub path: String,
    pub sha256: String,
    pub mime: String,
    pub size: i64,
    /// The words that go with it.
    pub text: String,
    /// For people who cannot see the picture: only what the piece says, never made up.
    pub alt_text: Option<String>,
    /// Lines that must be in the words.
    pub lines: Vec<String>,
    /// The picture was made with AI or staged virtually.
    pub ai_made: bool,
    pub channel: Option<String>,
    /// YYYY-MM-DD.
    pub publish_on: Option<String>,
}

fn slug(s: &str) -> String {
    let s: String = s.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    s.split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PostPreview {
    pub campaign_version: i64,
    pub title: String,
    pub project_id: String,
    pub project_version: i64,
    pub format: String,
    pub render_id: String,
    pub asset_id: String,
    pub sha256: String,
    pub mime: String,
    pub size: i64,
    pub brand_name: Option<String>,
    pub channel: Option<String>,
    pub publish_on: Option<String>,
    pub text: String,
    pub alt_text: Option<String>,
    pub ai_made: bool,
    pub lines: Vec<String>,
    /// Pass back as expected_piece. Never substitute another export.
    pub seen: String,
}

fn changed() -> Error {
    Error::conflict(
        "The campaign, approval, file or brand changed. Review the image again before creating the post.",
    )
}

fn slug_part(s: &str) -> String {
    let mut part = String::new();
    for c in slug(s).chars() {
        if part.len() + c.len_utf8() > 48 {
            break;
        }
        part.push(c);
    }
    if part.is_empty() { "campaign".to_string() } else { part }
}

// Resolve exactly the proof used by the campaign calendar and ZIP. The
// transition number changes even for reopen + approve in the same clock tick.
fn preview(c: &Ctx, i: &PieceToPost) -> Result<PostPreview> {
    let ws = c.workspace()?;
    let now = c.k.now();
    c.read(|db| read_preview(db, ws, now, i))
}

fn read_preview(
    db: &chausar_kernel::rusqlite::Connection,
    ws: &str,
    now: chausar_kernel::Ms,
    i: &PieceToPost,
) -> Result<PostPreview> {
    let p = projects::get(db, ws, &i.campaign_id)?;
    if p.kind != ProjectKind::Campaign {
        return Err(Error::invalid("That project is not a campaign."));
    }
    if p.state == ProjectState::Archived {
        return Err(changed());
    }
    let camp = Campaign::parse(&p.body)?;
    if camp.carousel.is_some() {
        return Err(Error::invalid("Export the carousel together instead of posting one slide."));
    }
    let mut pieces = camp.pieces.iter().filter(|piece| piece.id == i.piece_id);
    let piece = pieces.next().ok_or_else(|| Error::not_found("piece", &i.piece_id))?;
    if pieces.next().is_some() {
        return Err(changed());
    }
    let format = match (&i.format, piece.projects.len()) {
        (Some(f), _) => f.clone(),
        (None, 1) => piece.projects.keys().next().cloned().unwrap_or_default(),
        _ => {
            return Err(Error::invalid("This piece has several formats. Say which one.")
                .recovery("Name one of its formats."));
        }
    };
    let pid = piece.projects.get(&format).ok_or_else(|| {
        Error::invalid(format!("The piece has not been made in {format}."))
            .recovery("Produce the campaign first.")
    })?;
    let project = projects::get(db, ws, pid)?;
    if project.parent_id.as_deref() != Some(&p.id) || project.brand_id != p.brand_id {
        return Err(changed());
    }
    if project.state != ProjectState::Approved {
        return Err(
            Error::conflict("The piece is not approved yet.").recovery("Approve it, then hand it over.")
        );
    }
    let proof = crate::campaign::proof(db, ws, &project, &format)?;
    let render = proof.render.filter(|r| r.state == crate::renders::RenderState::Done).ok_or_else(|| {
        Error::conflict("The piece is still being made, or was not made at the approved version.")
            .recovery("Wait until it is made, or make it again, then hand it over.")
    })?;
    let asset = assets::get(db, ws, render.asset_id.as_deref().ok_or_else(changed)?)?;
    if asset.state != assets::AssetState::Active {
        return Err(changed());
    }
    let mut lines = camp.brief.must_say.clone();
    let brand = brand::resolve(db, ws, p.brand_id.as_deref())?;
    if let Some(b) = &brand {
        for d in &b.kit.disclaimers {
            if !lines.contains(d) {
                lines.push(d.clone());
            }
        }
    }
    let mut ai_made = false;
    for source in std::iter::once(&asset.id).chain(asset.provenance.derived_from.iter()) {
        let a = assets::get(db, ws, source)?;
        ai_made |= a.provenance.needs_disclosure();
        let usage = if i.ad { crate::rights::Use::Ads } else { crate::rights::Use::Social };
        if let Some(problem) = crate::rights::check(source, &a.rights, &a.provenance, usage, now)
            .into_iter()
            .find(|p| p.blocking)
        {
            return Err(Error::invalid(problem.message));
        }
        if let Some(credit) =
            a.rights.attribution.filter(|line| !line.trim().is_empty() && !lines.contains(line))
        {
            lines.push(credit);
        }
    }
    let approval: i64 = db.query_row(
        "SELECT COALESCE(MAX(id),0) FROM transitions
          WHERE entity_id=? AND workspace_id=? AND machine='content_project'",
        chausar_kernel::rusqlite::params![pid, ws],
        |row| row.get(0),
    )?;
    let mut details = PostPreview {
        campaign_version: p.version,
        title: piece.title.clone(),
        project_id: project.id,
        project_version: project.version,
        format,
        render_id: render.id,
        asset_id: asset.id,
        sha256: asset.sha256,
        mime: asset.mime,
        size: asset.size,
        brand_name: brand.as_ref().map(|b| b.kit.name.clone()),
        channel: piece.channel.clone(),
        publish_on: piece.publish_on.clone(),
        text: piece.post_text.clone().unwrap_or_default(),
        alt_text: piece.slots.get("alt").filter(|a| !a.trim().is_empty()).cloned(),
        ai_made,
        lines,
        seen: String::new(),
    };
    let binding = (ws, &p.id, &piece.id, approval, brand.as_ref().map(|b| (&b.id, b.version)), &details);
    details.seen = hex::encode(Sha256::digest(serde_json::to_vec(&binding)?));
    if i.expected_piece.as_ref().is_some_and(|x| x != &details.seen) {
        return Err(changed());
    }
    Ok(details)
}

async fn piece_to_post(c: &Ctx, mut i: PieceToPost) -> Result<PieceForPost> {
    let proof = preview(c, &i)?;
    if c.k.ops().get("files.write").is_none() {
        return Err(Error::missing("files", "Files is not set up here, so the picture has nowhere to go."));
    }
    let (asset, bytes) = assets::bytes(c, &proof.asset_id)?;
    if hex::encode(Sha256::digest(&bytes)) != proof.sha256 {
        return Err(changed());
    }
    let ext = match proof.mime.as_str() {
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "video/mp4" => "mp4",
        "application/pdf" => "pdf",
        _ => "bin",
    };
    // A new campaign with the same title must never overwrite a prior handoff.
    // Keep this name stable for repeat requests for the same rendered asset.
    let unique = hex::encode(Sha256::digest(serde_json::to_vec(&(
        &i.campaign_id,
        &i.piece_id,
        &proof.project_id,
        &proof.format,
        &proof.sha256,
    ))?));
    let path = format!(
        "Posts/{}/{}-{}-v{}-{}.{ext}",
        slug_part(proof.channel.as_deref().unwrap_or("other")),
        slug_part(&proof.title),
        slug_part(&proof.format),
        proof.project_version,
        &unique[..24]
    );
    let file = match c.call("files.get", json!({"path": path})).await {
        Ok(existing) => existing,
        Err(e) if e.code == Code::NotFound => {
            let input = json!({
                "path": path, "base64": base64::engine::general_purpose::STANDARD.encode(&bytes),
                "note": format!("{}, approved version {}", asset.name, proof.project_version),
                "expect_version": 0,
            });
            c.call("files.write", input).await?
        }
        Err(e) => return Err(e),
    };
    let file_id = file["id"].as_str().filter(|id| !id.is_empty()).ok_or_else(changed)?;
    if file["sha256"] != proof.sha256 {
        return Err(changed());
    }
    i.expected_piece = Some(proof.seen);
    preview(c, &i)?;
    Ok(PieceForPost {
        campaign_id: i.campaign_id,
        piece_id: i.piece_id,
        format: proof.format,
        project_id: proof.project_id,
        project_version: proof.project_version,
        asset_id: proof.asset_id,
        file_id: file_id.to_owned(),
        path,
        sha256: proof.sha256,
        mime: proof.mime,
        size: proof.size,
        text: proof.text,
        alt_text: proof.alt_text,
        lines: proof.lines,
        ai_made: proof.ai_made,
        channel: proof.channel,
        publish_on: proof.publish_on,
    })
}

pub fn register(s: &mut Setup) {
    s.ops.add(
        Op::read("content.post_preview", "Review a campaign image for Posts")
            .describe("Inspect an approved campaign export, its brand, caption and required lines. Nothing is copied or posted. Use seen as expected_piece when saving a draft."),
        |c: Ctx, i: PieceToPost| async move { preview(&c, &i) },
    );
    s.ops.add(
        Op::write("content.piece_to_post", "Hand a finished piece to Posts")
            .describe("Put an approved, finished piece's picture in Files and return it with its words, description, lines that must be in the words, and whether it was made with AI. Refuses a piece that is not approved or not made at the approved version. Nothing is posted."),
        |c: Ctx, i: PieceToPost| async move { piece_to_post(&c, i).await },
    );
}
