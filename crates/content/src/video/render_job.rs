//! Rendering a video is a job: FFmpeg runs as a child process per chunk, each finished chunk is a
//! saved step (so a restart resumes), progress goes out as signals, and cancelling kills FFmpeg.

use super::graph::{self, Cards, Encoder, Media, MediaKind};
use super::timeline::{Timeline, TrackKind};
use crate::assets::{self, AssetKind, NewAsset};
use crate::brand::{self, BrandKit};
use crate::image::render::{self as draw, Env};
use crate::image::text::Fonts;
use crate::image::{Align, Rect, TextStyle, VAlign, encode, smart};
use crate::proc::Running;
use crate::projects::{self, Project, ProjectKind};
use crate::renders::{self, Render, RenderEvent, RenderMachine, RenderState};
use crate::rights::{Origin, Provenance, Rights};
use crate::{media, store, tools};
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Ctx, Error, JobCtx, JobHandler, Kernel, NewJob, Outcome, Result};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio_util::sync::CancellationToken;

pub const KIND: &str = "content.render_video";
const CHUNK_MS: i64 = 10_000;

/// Queue a video render. Returns at once; the job does the work.
pub fn start(ctx: &Ctx, p: &Project, preset: Option<&str>, variant: Option<&str>) -> Result<Render> {
    let ws = ctx.workspace()?.to_string();
    if let Some(pr) = preset
        && crate::presets::find(pr).is_none()
    {
        return Err(Error::invalid(format!("There is no preset called \"{pr}\".")));
    }
    tools::need_ffmpeg(&ctx.k)?;
    ctx.write(|tx| {
        let id = renders::create(tx, &ws, p, renders::RenderFormat::Mp4, preset, variant)?;
        let job = tx.enqueue(
            NewJob::new(&ws, KIND, json!({"render_id": id})).attempts(3).lane(format!("content-render:{id}")),
        )?;
        tx.execute("UPDATE content_renders SET job_id=? WHERE id=?", params![job, id])?;
        renders::get(tx, &ws, &id)
    })
}

/// A project as a timeline at the size it will be rendered.
pub async fn timeline_for(
    ctx: &Ctx,
    p: &Project,
    preset: Option<&str>,
    variant: Option<&str>,
) -> Result<Timeline> {
    let base = match p.kind {
        ProjectKind::Video => Timeline::parse(&p.body)?,
        ProjectKind::Walkthrough => {
            crate::walkthrough::to_timeline(ctx, &crate::walkthrough::Walkthrough::parse(&p.body)?)?
        }
        _ => return Err(Error::invalid("Only videos and walkthroughs have a timeline.")),
    };
    let t = base.variant(variant, preset.and_then(crate::presets::find))?;
    t.check()?;
    Ok(t)
}

/// Everything a render needs about its sources, read from the library (probing what is unknown).
pub async fn gather(
    ctx: &Ctx,
    t: &Timeline,
    ffprobe: &str,
) -> Result<(HashMap<String, Media>, Vec<String>, bool, bool)> {
    let mut media = HashMap::new();
    let (mut synthetic, mut staged) = (false, false);
    let ids: Vec<String> = {
        let mut v: Vec<String> =
            t.tracks.iter().flat_map(|tr| tr.clips.iter()).filter_map(|c| c.asset_id.clone()).collect();
        v.sort();
        v.dedup();
        v
    };
    for id in &ids {
        let (a, path) = assets::path(ctx, id)?;
        synthetic |= a.provenance.needs_disclosure();
        staged |= a.provenance.virtually_staged;
        let kind = match a.kind {
            AssetKind::Video => MediaKind::Video,
            AssetKind::Image => MediaKind::Image,
            AssetKind::Audio => MediaKind::Audio,
            _ => return Err(Error::invalid(format!("{} cannot go on a timeline.", a.name))),
        };
        let (mut duration, mut has_audio) = (a.duration_ms, a.meta.has_audio);
        if kind != MediaKind::Image && (duration.is_none() || has_audio.is_none()) {
            let p = media::probe(ffprobe, &path, &ctx.cancel).await?;
            duration = duration.or(p.duration_ms);
            has_audio = Some(p.has_audio);
        }
        let focus = match &a.meta.thumb {
            Some(th) => {
                store::get(&ctx.k, th).ok().and_then(|b| media::decode(&b).ok()).map_or((0.5, 0.5), |img| {
                    let img = img.to_rgba8();
                    let (x, y, w, h) = smart::crop_window(&img, t.width, t.height, None);
                    (
                        (x as f32 + w as f32 / 2.0) / img.width() as f32,
                        (y as f32 + h as f32 / 2.0) / img.height() as f32,
                    )
                })
            }
            None => (0.5, 0.5),
        };
        media.insert(
            id.clone(),
            Media {
                path,
                kind,
                duration_ms: duration,
                has_audio: kind != MediaKind::Image && has_audio.unwrap_or(false),
                focus,
            },
        );
    }
    Ok((media, ids, synthetic, staged))
}

pub fn disclosure_text(t: &Timeline, synthetic: bool, staged: bool) -> Option<String> {
    t.disclosure.clone().or(match (synthetic, staged) {
        (_, true) => Some("Virtually staged".into()),
        (true, false) => Some("Contains AI-generated media".into()),
        _ => None,
    })
}

/// Text clips, caption cues and the disclosure label as transparent PNGs, from the shared renderer.
pub async fn cards(
    ctx: &Ctx,
    t: &Timeline,
    kit: Option<BrandKit>,
    disclosure: Option<String>,
    dir: &Path,
) -> Result<Cards> {
    let fonts = Fonts::system();
    let (t, dir) = (t.clone(), dir.to_path_buf());
    let c = ctx.clone();
    tokio::task::spawn_blocking(move || {
        let env = Env {
            asset: Box::new(|id| assets::bytes(&c, id).map(|(_, b)| b)),
            brand: kit,
            fonts,
            matte: None,
        };
        let mut out = Cards::default();
        let write = |name: &str, img: image::RgbaImage| -> Result<PathBuf> {
            let p = dir.join(name);
            std::fs::write(&p, encode::png(&img)?)?;
            Ok(p)
        };
        for tr in t.tracks.iter().filter(|tr| tr.kind == TrackKind::Text) {
            for clip in &tr.clips {
                let Some(text) = &clip.text else { continue };
                let style = clip.style.clone().unwrap_or(TextStyle {
                    colour: Some("#FFFFFF".into()),
                    shadow: true,
                    ..Default::default()
                });
                let rect = clip.rect.unwrap_or(Rect { x: 0.08, y: 0.1, w: 0.84, h: 0.2 });
                let img = draw::text_card(t.width, t.height, text, &rect, &style, &env)?;
                // Clip ids are arbitrary document text, never filenames.
                let file = write(&format!("text-{}.png", out.text.len()), img)?;
                out.text.insert(clip.id.clone(), file);
            }
        }
        if let Some(caps) = t.captions.as_ref().filter(|c| c.burn_in) {
            let (rect, style) = caps.style.layout();
            for (i, q) in caps.cues.iter().enumerate() {
                let img = draw::text_card(t.width, t.height, &q.text, &rect, &style, &env)?;
                out.cues.push((q.start_ms, q.end_ms, write(&format!("cue-{i}.png"), img)?));
            }
        }
        if let Some(label) = disclosure {
            let style = TextStyle {
                size: Some(26.0),
                weight: Some(600),
                colour: Some("#FFFFFF".into()),
                background: Some("#000000A0".into()),
                padding: Some(10.0),
                radius: Some(8.0),
                align: Align::Left,
                valign: VAlign::Top,
                ..Default::default()
            };
            let img = draw::text_card(
                t.width,
                t.height,
                &label,
                &Rect { x: 0.03, y: 0.03, w: 0.6, h: 0.06 },
                &style,
                &env,
            )?;
            out.disclosure = Some(write("disclosure.png", img)?);
        }
        Ok(out)
    })
    .await?
}

/// Run FFmpeg, reporting progress (0 to 1) from its `-progress` output, killing it on cancel.
pub async fn run_ffmpeg(
    ffmpeg: &str,
    args: &[String],
    span_ms: i64,
    cancel: &CancellationToken,
    mut on: impl FnMut(f64),
) -> Result<()> {
    let helper = crate::helper::prepare(std::path::Path::new(ffmpeg), args)?;
    let mut run = Running::start(&helper)?;
    let mut lines = BufReader::new(run.child.stdout.take().expect("stdout")).lines();
    let mut err = run.child.stderr.take().expect("stderr");
    let err_task = tokio::spawn(async move {
        let mut e = Vec::new();
        let _ = err.read_to_end(&mut e).await;
        e
    });
    let limit = crate::proc::render_limit(span_ms);
    let end = {
        let work = async {
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<i64>().ok())
                {
                    on((us as f64 / 1000.0 / span_ms.max(1) as f64).clamp(0.0, 1.0));
                }
            }
            run.child.wait().await
        };
        tokio::select! {
            s = work => Some(s),
            _ = cancel.cancelled() => None,
            _ = tokio::time::sleep(limit) => {
                err_task.abort();
                Some(Err(std::io::ErrorKind::TimedOut.into()))
            }
        }
    };
    let status = match end {
        Some(Ok(s)) => s,
        Some(Err(e)) if e.kind() == std::io::ErrorKind::TimedOut => {
            run.stop().await;
            return Err(crate::proc::too_long(limit));
        }
        Some(Err(e)) => {
            run.stop().await;
            return Err(e.into());
        }
        None => {
            run.stop().await;
            err_task.abort();
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
    };
    run.finished();
    let stderr = err_task.await.unwrap_or_default();
    if status.success() {
        Ok(())
    } else {
        let tail: Vec<String> =
            String::from_utf8_lossy(&stderr).lines().rev().take(8).map(str::to_string).collect();
        Err(Error::new(Code::Internal, "FFmpeg could not make this part of the video.")
            .recovery("Check that the source files play, then try again.")
            .detail(tail.into_iter().rev().collect::<Vec<_>>().join("\n")))
    }
}

fn set_progress(k: &Kernel, id: &str, pct: i64) {
    let ws = k.db().write(|tx| {
        tx.execute("UPDATE content_renders SET progress=? WHERE id=? AND progress<?", params![pct, id, pct])?;
        Ok(tx.query_row("SELECT workspace_id FROM content_renders WHERE id=?", [id], |r| {
            r.get::<_, String>(0)
        })?)
    });
    // Nobody hears progress of a render whose workspace cannot be told.
    if let Ok(ws) = ws {
        k.signal(Some(&ws), id, "progress", json!({"progress": pct}));
    }
}

pub struct RenderVideo;
#[async_trait::async_trait]
impl JobHandler for RenderVideo {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.job.payload.get("render_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let ws = job.workspace()?.to_string();
        let r = job.read(|c| renders::get(c, &ws, &id))?;
        match r.state {
            RenderState::Done | RenderState::Cancelled => return Outcome::done(),
            RenderState::Queued => {
                job.write(|tx| tx.advance::<RenderMachine>(&id, RenderEvent::Start, None).map(|_| ()))?;
            }
            RenderState::Failed => return Outcome::done(),
            RenderState::Rendering => {}
        }
        let ff = tools::need_ffmpeg(&job.k)?;
        let p = job.read(|c| projects::at_version(c, &ws, &r.project_id, r.project_version))?;
        let t = timeline_for(&job, &p, r.preset.as_deref(), r.variant.as_deref()).await?;
        let (media, sources, synthetic, staged) = gather(&job, &t, &ff.probe).await?;
        let total =
            t.duration(&media.iter().filter_map(|(k, m)| m.duration_ms.map(|d| (k.clone(), d))).collect());
        if total <= 0 {
            return Err(Error::invalid("This video is empty. Add a clip first."));
        }
        let dir = store::work_dir(&job.k, &id)?;
        let kit = job.read(|c| brand::resolve(c, &ws, p.brand_id.as_deref()))?.map(|b| b.kit);
        let disclosure = disclosure_text(&t, synthetic, staged);
        let label = if t.labelled_in_place { t.disclosure.clone() } else { disclosure.clone() };
        let cards = cards(&job, &t, kit, label, &dir).await?;
        let preset = r.preset.as_deref().and_then(crate::presets::find);
        let enc = Encoder {
            video: ff.h264.clone().unwrap_or_else(|| "mpeg4".into()),
            kbps: preset.map_or(8_000, |p| p.video_kbps),
        };
        let windows = graph::chunks(&t, total, CHUNK_MS);
        let started = std::time::Instant::now();
        let mut parts = Vec::new();
        for (i, (a, b)) in windows.iter().enumerate() {
            let out = dir.join(format!("chunk-{i:04}.mp4"));
            // A chunk finished before a restart is a saved step whose file is still there: skip it.
            for attempt in 0.. {
                let name = format!("chunk:{i}:{attempt}");
                let path: String = job
                    .step(&name, || async {
                        let args = graph::video_args(
                            &t,
                            &media,
                            &cards,
                            total,
                            *a,
                            *b,
                            &enc,
                            &out.to_string_lossy(),
                            false,
                        );
                        let (k, rid, n) = (job.k.clone(), id.clone(), windows.len() as f64);
                        let mut last = 0;
                        run_ffmpeg(&ff.path, &args, b - a, &job.cancel, |f| {
                            let pct = (((i as f64 + f) / n) * 90.0) as i64;
                            if pct > last {
                                last = pct;
                                set_progress(&k, &rid, pct);
                            }
                        })
                        .await?;
                        Ok(out.to_string_lossy().to_string())
                    })
                    .await?;
                if Path::new(&path).exists() {
                    break;
                }
            }
            set_progress(&job.k, &id, (((i + 1) as f64 / windows.len() as f64) * 90.0) as i64);
            parts.push(out);
        }
        let list = dir.join("parts.txt");
        std::fs::write(
            &list,
            parts
                .iter()
                .map(|p| format!("file '{}'\n", p.to_string_lossy().replace('\'', "'\\''")))
                .collect::<String>(),
        )?;
        let picture = dir.join("picture.mp4");
        let sound = dir.join("sound.m4a");
        let fin = dir.join("final.mp4");
        let cancel = job.cancel.clone();
        let quiet = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        media::run(
            &ff.path,
            &[
                quiet(&["-hide_banner", "-nostdin", "-y", "-f", "concat", "-safe", "0", "-i"]),
                vec![list.to_string_lossy().into()],
                quiet(&["-c", "copy"]),
                vec![picture.to_string_lossy().into()],
            ]
            .concat(),
            &cancel,
        )
        .await?;
        set_progress(&job.k, &id, 93);
        media::run(&ff.path, &graph::audio_args(&t, &media, total, &sound.to_string_lossy()), &cancel)
            .await?;
        set_progress(&job.k, &id, 97);
        media::run(
            &ff.path,
            &[
                quiet(&["-hide_banner", "-nostdin", "-y", "-i"]),
                vec![picture.to_string_lossy().into()],
                quiet(&["-i"]),
                vec![sound.to_string_lossy().into()],
                quiet(&["-map", "0:v", "-map", "1:a", "-c", "copy", "-shortest", "-movflags", "+faststart"]),
                vec![fin.to_string_lossy().into()],
            ]
            .concat(),
            &cancel,
        )
        .await?;
        let (hash, size) = store::put_file(&job.k, &fin)?;
        let title = format!(
            "{}{}.mp4",
            p.title,
            r.variant.as_deref().or(r.preset.as_deref()).map(|v| format!(" ({v})")).unwrap_or_default()
        );
        let caption_file = t
            .captions
            .as_ref()
            .filter(|c| !c.burn_in && !c.cues.is_empty())
            .map(|c| super::captions::to_srt(&c.cues));
        let elapsed = started.elapsed().as_millis() as i64;
        let actor = job.actor.to_string();
        let asset = job.k.db().write_as(&actor, |tx| {
            let (a, _) = assets::record(
                tx,
                &ws,
                &hash,
                size as i64,
                NewAsset {
                    name: title.clone(),
                    mime: "video/mp4".into(),
                    tags: vec!["render".into()],
                    rights: Rights { licence: Some("owned".into()), ..Default::default() },
                    provenance: Provenance {
                        origin: Origin::Rendered,
                        project_id: Some(p.id.clone()),
                        render_id: Some(id.clone()),
                        derived_from: sources.clone(),
                        synthetic,
                        virtually_staged: staged,
                        ..Default::default()
                    },
                    width: Some(t.width as i64),
                    height: Some(t.height as i64),
                    duration_ms: Some(total),
                    ..Default::default()
                },
            )?;
            Ok(a)
        })?;
        let captions_asset = match caption_file {
            Some(srt) => Some(
                assets::save_made(
                    &job.k,
                    &ws,
                    &actor,
                    srt.as_bytes(),
                    NewAsset {
                        name: format!("{}.srt", p.title),
                        mime: "application/x-subrip".into(),
                        kind: Some(AssetKind::Document),
                        tags: vec!["captions".into()],
                        rights: Rights { licence: Some("owned".into()), ..Default::default() },
                        provenance: Provenance {
                            origin: Origin::Rendered,
                            project_id: Some(p.id.clone()),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                )?
                .id,
            ),
            None => None,
        };
        let info = json!({"encoder": enc.video, "hardware": ff.hardware_h264.is_some(), "chunks": windows.len(), "ms": elapsed, "duration_ms": total, "width": t.width, "height": t.height, "disclosure": disclosure, "captions_asset_id": captions_asset, "ffmpeg": ff.version, "ffmpeg_licence": ff.licence});
        job.write(|tx| renders::finish(tx, &ws, &id, &asset.id, &info))?;
        let _ = std::fs::remove_dir_all(&dir);
        Outcome::done()
    }
    async fn gave_up(&self, k: &Kernel, job: &chausar_kernel::job::Job, error: &Error) {
        if let Some(id) = job.payload.get("render_id").and_then(Value::as_str) {
            let _ = k.db().write(|tx| renders::fail(tx, id, error));
        }
    }
}

/// One frame of a video project as PNG bytes, from the same graph as the export.
pub async fn frame(
    ctx: &Ctx,
    p: &Project,
    at_ms: i64,
    preset: Option<&str>,
    variant: Option<&str>,
) -> Result<Vec<u8>> {
    let ff = tools::need_ffmpeg(&ctx.k)?;
    let ws = ctx.workspace()?.to_string();
    let t = timeline_for(ctx, p, preset, variant).await?;
    let (media, _, synthetic, staged) = gather(ctx, &t, &ff.probe).await?;
    let total =
        t.duration(&media.iter().filter_map(|(k, m)| m.duration_ms.map(|d| (k.clone(), d))).collect());
    let at = at_ms.clamp(0, (total - 1).max(0));
    let temp = tempfile::Builder::new().prefix("chausar-frame-").tempdir()?;
    let dir = temp.path();
    let kit = ctx.read(|c| brand::resolve(c, &ws, p.brand_id.as_deref()))?.map(|b| b.kit);
    let label =
        if t.labelled_in_place { t.disclosure.clone() } else { disclosure_text(&t, synthetic, staged) };
    let cards = cards(ctx, &t, kit, label, dir).await?;
    let out = dir.join("frame.png");
    let step = (1000 / t.fps.max(1) as i64).max(1);
    let args = graph::video_args(
        &t,
        &media,
        &cards,
        total,
        at,
        at + step,
        &Encoder { video: "png".into(), kbps: 0 },
        &out.to_string_lossy(),
        true,
    );
    media::run(&ff.path, &args, &ctx.cancel).await?;
    Ok(std::fs::read(&out)?)
}
