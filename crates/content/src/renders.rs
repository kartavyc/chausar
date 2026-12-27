//! Renders: turning a project version into a file in the library. Pictures render at once; videos
//! are jobs with progress, cancellation and resume.

use crate::assets::Asset;
use crate::image::encode::ImageFormat;
use crate::projects::{self, Project, ProjectKind};
use chausar_kernel::rusqlite::{self, OptionalExtension, params};
use chausar_kernel::{ById, Code, Ctx, Error, Ms, NewEvent, NewJob, Op, Result, Setup, Tx, json_col, new_id};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

chausar_kernel::machine! {
    /// Making one output file from one version of a project.
    RenderMachine: "content_render" on "content_renders";
    states RenderState {
        Queued = "queued" ("Waiting to start."),
        Rendering = "rendering" ("Being made."),
        Done = "done" final ("Finished and saved in the library."),
        Failed = "failed" ("Could not finish. It can be tried again."),
        Cancelled = "cancelled" final ("Stopped on request."),
    }
    events RenderEvent { Start = "start", Finish = "finish", Fail = "fail", Retry = "retry", Cancel = "cancel" }
    Queued: Start => Rendering, Cancel => Cancelled;
    Rendering: Finish => Done, Fail => Failed, Cancel => Cancelled;
    Failed: Retry => Queued, Cancel => Cancelled;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RenderFormat {
    Png,
    Jpeg,
    Webp,
    Pdf,
    /// H.264 video with AAC sound.
    Mp4,
}
impl RenderFormat {
    pub fn image(self) -> Option<ImageFormat> {
        match self {
            RenderFormat::Png => Some(ImageFormat::Png),
            RenderFormat::Jpeg => Some(ImageFormat::Jpeg),
            RenderFormat::Webp => Some(ImageFormat::Webp),
            RenderFormat::Pdf => Some(ImageFormat::Pdf),
            RenderFormat::Mp4 => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Render {
    pub id: String,
    pub project_id: String,
    pub project_version: i64,
    pub format: RenderFormat,
    pub preset: Option<String>,
    /// Aspect-ratio variant of a video, such as `9:16`.
    pub variant: Option<String>,
    pub state: RenderState,
    /// 0 to 100.
    pub progress: i64,
    pub job_id: Option<String>,
    /// The finished file in the library.
    pub asset_id: Option<String>,
    pub error: Option<String>,
    /// Encoder used, timings, chunk count.
    pub info: Value,
    pub created_at: Ms,
    pub updated_at: Ms,
}
fn load(r: &rusqlite::Row) -> rusqlite::Result<Render> {
    Ok(Render {
        id: r.get("id")?,
        project_id: r.get("project_id")?,
        project_version: r.get("project_version")?,
        format: chausar_kernel::enum_col(r, "format")?,
        preset: r.get("preset")?,
        variant: r.get("variant")?,
        state: chausar_kernel::enum_col(r, "state")?,
        progress: r.get("progress")?,
        job_id: r.get("job_id")?,
        asset_id: r.get("asset_id")?,
        error: r.get("error")?,
        info: json_col(r, "info")?,
        created_at: r.get("created_at")?,
        updated_at: r.get("updated_at")?,
    })
}
pub fn get(c: &rusqlite::Connection, ws: &str, id: &str) -> Result<Render> {
    c.query_row("SELECT * FROM content_renders WHERE id=? AND workspace_id=?", params![id, ws], load)
        .optional()?
        .ok_or_else(|| Error::not_found("render", id))
}

pub fn create(
    tx: &Tx,
    ws: &str,
    p: &Project,
    format: RenderFormat,
    preset: Option<&str>,
    variant: Option<&str>,
) -> Result<String> {
    if format == RenderFormat::Jpeg
        && variant.is_none()
        && let Some(preset) = preset
    {
        crate::carousel::review::replacing(tx, ws, p, preset)?;
    }
    let id = new_id("rnd");
    tx.execute(
        "INSERT INTO content_renders(id,workspace_id,project_id,project_version,format,preset,variant,state,progress,info,created_at,updated_at) VALUES(?,?,?,?,?,?,?,'queued',0,'{}',?,?)",
        params![id, ws, p.id, p.version, chausar_kernel::enum_str(&format)?, preset, variant, tx.now, tx.now],
    )?;
    tx.emit(NewEvent::new(ws, "content", "render_created", &id, json!({"project_id": p.id})))?;
    Ok(id)
}

pub fn finish(tx: &Tx, ws: &str, id: &str, asset_id: &str, info: &Value) -> Result<()> {
    tx.execute(
        "UPDATE content_renders SET asset_id=?, progress=100, info=?, error=NULL WHERE id=?",
        params![asset_id, info.to_string(), id],
    )?;
    tx.advance::<RenderMachine>(id, RenderEvent::Finish, None)?;
    tx.emit(NewEvent::new(ws, "content", "render_done", id, json!({"asset_id": asset_id})))?;
    Ok(())
}
pub fn fail(tx: &Tx, id: &str, e: &Error) -> Result<()> {
    tx.execute("UPDATE content_renders SET error=? WHERE id=?", params![e.message, id])?;
    let state: String = tx.query_row("SELECT state FROM content_renders WHERE id=?", [id], |r| r.get(0))?;
    if state == "rendering" {
        tx.advance::<RenderMachine>(id, RenderEvent::Fail, Some(&e.message))?;
    }
    Ok(())
}

/// Render a picture project now and record it.
pub async fn render_now(
    ctx: &Ctx,
    p: &Project,
    f: ImageFormat,
    preset: Option<&str>,
) -> Result<(Render, Asset)> {
    let ws = ctx.workspace()?.to_string();
    let fmt = match f {
        ImageFormat::Png => RenderFormat::Png,
        ImageFormat::Jpeg => RenderFormat::Jpeg,
        ImageFormat::Webp => RenderFormat::Webp,
        ImageFormat::Pdf => RenderFormat::Pdf,
    };
    let id = ctx.write(|tx| {
        let id = create(tx, &ws, p, fmt, preset, None)?;
        tx.advance::<RenderMachine>(&id, RenderEvent::Start, None)?;
        Ok(id)
    })?;
    match crate::design::render_to_asset(ctx, p, f, preset, 90, &id).await {
        Ok(asset) => {
            ctx.write(|tx| {
                finish(tx, &ws, &id, &asset.id, &json!({"width": asset.width, "height": asset.height}))
            })?;
            Ok((ctx.read(|c| get(c, &ws, &id))?, asset))
        }
        Err(e) => {
            ctx.write(|tx| fail(tx, &id, &e))?;
            Err(e)
        }
    }
}

/// A picture rendered by a job, so making many survives a restart and no request waits on it.
pub const PICTURE_JOB: &str = "content.render_picture";

/// Queue a picture render in the same transaction as the change that asked for it.
pub fn queue_picture(tx: &Tx, ws: &str, p: &Project, f: ImageFormat, preset: Option<&str>) -> Result<Render> {
    let fmt = match f {
        ImageFormat::Png => RenderFormat::Png,
        ImageFormat::Jpeg => RenderFormat::Jpeg,
        ImageFormat::Webp => RenderFormat::Webp,
        ImageFormat::Pdf => RenderFormat::Pdf,
    };
    let id = create(tx, ws, p, fmt, preset, None)?;
    let job = tx.enqueue(
        NewJob::new(ws, PICTURE_JOB, json!({"render_id": id}))
            .attempts(3)
            .lane(format!("content-render:{id}")),
    )?;
    tx.execute("UPDATE content_renders SET job_id=? WHERE id=?", params![job, id])?;
    get(tx, ws, &id)
}

pub struct RenderPicture;
#[async_trait::async_trait]
impl chausar_kernel::JobHandler for RenderPicture {
    async fn run(&self, job: chausar_kernel::JobCtx) -> Result<chausar_kernel::Outcome> {
        use chausar_kernel::Outcome;
        let id = job.job.payload.get("render_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let ws = job.workspace()?.to_string();
        let r = job.read(|c| get(c, &ws, &id))?;
        match r.state {
            RenderState::Done | RenderState::Cancelled | RenderState::Failed => return Outcome::done(),
            RenderState::Queued => {
                job.write(|tx| tx.advance::<RenderMachine>(&id, RenderEvent::Start, None).map(|_| ()))?;
            }
            RenderState::Rendering => {}
        }
        let Some(f) = r.format.image() else {
            return Err(Error::internal("a video render was queued as a picture"));
        };
        let p = job.read(|c| projects::at_version(c, &ws, &r.project_id, r.project_version))?;
        // The file is made once: after a restart the saved asset is used, not made again.
        let made = job
            .step("asset", || async {
                crate::design::render_to_asset(&job, &p, f, r.preset.as_deref(), 90, &id).await.map(|a| a.id)
            })
            .await;
        match made {
            Ok(asset_id) => {
                let a = job.read(|c| crate::assets::get(c, &ws, &asset_id))?;
                job.write(|tx| finish(tx, &ws, &id, &a.id, &json!({"width": a.width, "height": a.height})))?;
            }
            // Said on the render, which can be tried again; the job itself is over.
            Err(e) => job.write(|tx| fail(tx, &id, &e))?,
        }
        Outcome::done()
    }
}

#[derive(Debug, Clone, Deserialize, Serialize, JsonSchema)]
pub struct RenderInput {
    pub project_id: String,
    /// png, jpeg, webp or pdf for pictures; mp4 for videos.
    pub format: RenderFormat,
    /// Export preset, such as `instagram_story`. Pictures re-lay out for it; videos use its size and bitrate.
    pub preset: Option<String>,
    /// For videos: which aspect-ratio variant, such as `9:16`.
    pub variant: Option<String>,
    /// Render this version instead of the latest.
    pub version: Option<i64>,
}

pub fn register(s: &mut Setup) {
    s.machine::<RenderMachine>();
    s.job(PICTURE_JOB, RenderPicture);
    let o = &mut s.ops;
    o.add(
        Op::write("content.render", "Render a project").describe(
            "Make a file from a project: pictures and designs as png, jpeg, webp or pdf (returned finished), videos as mp4 (a background job: watch content.render_get for progress). Results go to the library with provenance.",
        )
        .timeout(300),
        |c: Ctx, i: RenderInput| async move {
            let ws = c.workspace()?.to_string();
            let p = c.read(|db| match i.version {
                Some(v) => projects::at_version(db, &ws, &i.project_id, v),
                None => projects::get(db, &ws, &i.project_id),
            })?;
            match (p.kind, i.format.image()) {
                (ProjectKind::Image | ProjectKind::Design, Some(f)) => Ok(render_now(&c, &p, f, i.preset.as_deref()).await?.0),
                (ProjectKind::Video | ProjectKind::Walkthrough, None) => crate::video::render_job::start(&c, &p, i.preset.as_deref(), i.variant.as_deref()),
                (ProjectKind::Image | ProjectKind::Design, None) => Err(Error::invalid("Pictures render as png, jpeg, webp or pdf.")),
                (ProjectKind::Video | ProjectKind::Walkthrough, Some(_)) => Err(Error::invalid("Videos render as mp4. Use content.frame for a still.")),
                (ProjectKind::Campaign, _) => Err(Error::invalid("Render the campaign's pieces, or make its export pack with content.campaign_pack.")),
            }
        },
    );
    o.add(Op::read("content.render_get", "Check a render"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| get(db, &ws, &i.id))
    });
    o.add(Op::read("content.renders", "List a project's renders"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.read(|db| {
            let mut st = db.prepare_cached("SELECT * FROM content_renders WHERE project_id=? AND workspace_id=? ORDER BY created_at DESC LIMIT 100")?;
            Ok(st.query_map(params![i.id, ws], load)?.collect::<rusqlite::Result<Vec<_>>>()?)
        })
    });
    o.add(Op::write("content.render_cancel", "Stop a render"), |c: Ctx, i: ById| async move {
        let ws = c.workspace()?.to_string();
        c.write(|tx| {
            let r = get(tx, &ws, &i.id)?;
            tx.advance::<RenderMachine>(&r.id, RenderEvent::Cancel, Some("stopped on request"))?;
            if let Some(j) = &r.job_id {
                let _ = tx.cancel_job(j, "render stopped");
            }
            get(tx, &ws, &i.id)
        })
    });
    o.add(
        Op::write("content.render_retry", "Try a render again")
            .describe("Continues from the parts already made."),
        |c: Ctx, i: ById| async move {
            let ws = c.workspace()?.to_string();
            c.write(|tx| {
                let r = get(tx, &ws, &i.id)?;
                if r.state != RenderState::Failed {
                    return Err(Error::new(Code::NotAllowedNow, "Only a failed render can be tried again."));
                }
                tx.advance::<RenderMachine>(&r.id, RenderEvent::Retry, None)?;
                let kind =
                    if r.format == RenderFormat::Mp4 { crate::video::render_job::KIND } else { PICTURE_JOB };
                let job = tx.enqueue(
                    NewJob::new(&ws, kind, json!({"render_id": r.id}))
                        .attempts(3)
                        .lane(format!("content-render:{}", r.id)),
                )?;
                tx.execute("UPDATE content_renders SET job_id=?, error=NULL WHERE id=?", params![job, r.id])?;
                get(tx, &ws, &i.id)
            })
        },
    );
}
