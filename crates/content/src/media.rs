//! Looking at media: sizes, durations, thumbnails, waveforms and perceptual hashes. Images are
//! read in-process; video and audio through `ffprobe` and `ffmpeg` as child processes.

use crate::assets;
use crate::proc::Running;
use crate::store;
use crate::tools;
use chausar_kernel::rusqlite::params;
use chausar_kernel::{Code, Error, JobCtx, JobHandler, Kernel, Outcome, Result};
use image::{DynamicImage, GenericImageView, imageops::FilterType};
use serde_json::{Value, json};
use std::path::Path;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;

pub struct ImageFacts {
    pub width: u32,
    pub height: u32,
    pub thumb: String,
    pub phash: String,
}

pub fn decode(bytes: &[u8]) -> Result<DynamicImage> {
    image::load_from_memory(bytes)
        .map_err(|e| Error::invalid("Chausar cannot read that picture. Use PNG, JPEG or WebP.").detail(e))
}

/// Size, a 320-pixel WebP preview stored in the content store, and a difference hash.
pub fn image_facts(k: &Kernel, bytes: &[u8]) -> Result<ImageFacts> {
    let img = decode(bytes)?;
    let (width, height) = img.dimensions();
    let thumb = thumb_of(k, &img)?;
    Ok(ImageFacts { width, height, thumb, phash: dhash(&img) })
}

pub fn thumb_of(k: &Kernel, img: &DynamicImage) -> Result<String> {
    let t = img.thumbnail(320, 320).to_rgba8();
    let mut out = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut out)
        .encode(t.as_raw(), t.width(), t.height(), image::ExtendedColorType::Rgba8)
        .map_err(Error::internal)?;
    store::put(k, &out)
}

/// 64-bit difference hash: robust to resizing and recompression, so re-saves group together.
pub fn dhash(img: &DynamicImage) -> String {
    let g = img.resize_exact(9, 8, FilterType::Triangle).to_luma8();
    let mut bits: u64 = 0;
    for y in 0..8 {
        for x in 0..8 {
            bits = (bits << 1) | u64::from(g.get_pixel(x, y)[0] > g.get_pixel(x + 1, y)[0]);
        }
    }
    format!("{bits:016x}")
}

/// Run a program to completion, keeping stdout, giving up when `cancel` fires or the default time
/// is up. Whatever the way out, the program and everything it started end.
pub async fn run(program: &str, args: &[String], cancel: &CancellationToken) -> Result<Vec<u8>> {
    run_for(program, args, cancel, crate::proc::LIMIT).await
}

pub async fn run_for(
    program: &str,
    args: &[String],
    cancel: &CancellationToken,
    limit: std::time::Duration,
) -> Result<Vec<u8>> {
    let helper = crate::helper::prepare(Path::new(program), args)?;
    let mut run = Running::start(&helper)?;
    let mut out = run.child.stdout.take().expect("stdout");
    let mut err = run.child.stderr.take().expect("stderr");
    enum End {
        Done(std::io::Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>)>),
        Cancelled,
        OutOfTime,
    }
    let end = {
        let read = async {
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let _ = tokio::join!(out.read_to_end(&mut o), err.read_to_end(&mut e));
            let status = run.child.wait().await?;
            Ok::<_, std::io::Error>((status, o, e))
        };
        tokio::select! {
            r = read => End::Done(r),
            _ = cancel.cancelled() => End::Cancelled,
            _ = tokio::time::sleep(limit) => End::OutOfTime,
        }
    };
    let r = match end {
        End::Done(r) => r,
        End::Cancelled => {
            run.stop().await;
            return Err(Error::new(Code::Cancelled, "Stopped."));
        }
        End::OutOfTime => {
            run.stop().await;
            return Err(crate::proc::too_long(limit));
        }
    };
    run.finished();
    let (status, o, e) = r?;
    if status.success() {
        return Ok(o);
    }
    let tail: String = String::from_utf8_lossy(&e)
        .lines()
        .rev()
        .take(6)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join("\n");
    Err(Error::new(Code::Internal, "The video program could not finish this.")
        .recovery("Check the source files, then try again.")
        .detail(format!("{program} {}: {tail}", args.join(" "))))
}

#[derive(Debug, Clone, Default)]
pub struct Probe {
    pub duration_ms: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub fps: Option<String>,
    pub has_audio: bool,
    pub has_video: bool,
}

pub async fn probe(ffprobe: &str, path: &Path, cancel: &CancellationToken) -> Result<Probe> {
    let out = run(
        ffprobe,
        &[
            "-v".into(),
            "error".into(),
            "-print_format".into(),
            "json".into(),
            "-show_format".into(),
            "-show_streams".into(),
            path.to_string_lossy().into(),
        ],
        cancel,
    )
    .await?;
    let v: Value = serde_json::from_slice(&out)?;
    let mut p = Probe {
        duration_ms: v
            .pointer("/format/duration")
            .and_then(Value::as_str)
            .and_then(|d| d.parse::<f64>().ok())
            .map(|s| (s * 1000.0).round() as i64),
        ..Default::default()
    };
    for s in v.get("streams").and_then(Value::as_array).into_iter().flatten() {
        match s.get("codec_type").and_then(Value::as_str) {
            Some("video") if !p.has_video => {
                // A cover picture inside an audio file is not a video.
                if s.pointer("/disposition/attached_pic").and_then(Value::as_i64) == Some(1) {
                    continue;
                }
                p.has_video = true;
                p.width = s.get("width").and_then(Value::as_i64);
                p.height = s.get("height").and_then(Value::as_i64);
                p.video_codec = s.get("codec_name").and_then(Value::as_str).map(str::to_string);
                p.fps = s.get("avg_frame_rate").and_then(Value::as_str).map(str::to_string);
            }
            Some("audio") if !p.has_audio => {
                p.has_audio = true;
                p.audio_codec = s.get("codec_name").and_then(Value::as_str).map(str::to_string);
            }
            _ => {}
        }
    }
    Ok(p)
}

/// Loudness peaks of the whole file, `points` values from 0 to 255.
pub async fn waveform(
    ffmpeg: &str,
    path: &Path,
    points: usize,
    cancel: &CancellationToken,
) -> Result<Vec<u8>> {
    let pcm = run(
        ffmpeg,
        &[
            "-v",
            "error",
            "-i",
            &path.to_string_lossy(),
            "-vn",
            "-ac",
            "1",
            "-ar",
            "8000",
            "-f",
            "s16le",
            "-acodec",
            "pcm_s16le",
            "pipe:1",
        ]
        .map(String::from),
        cancel,
    )
    .await?;
    let samples: Vec<i16> = pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect();
    Ok(peaks(&samples, points))
}

pub fn peaks(samples: &[i16], points: usize) -> Vec<u8> {
    if samples.is_empty() || points == 0 {
        return vec![];
    }
    let per = samples.len().div_ceil(points).max(1);
    samples
        .chunks(per)
        .map(|c| {
            let m = c.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0) as u32;
            (m * 255 / 32768) as u8
        })
        .collect()
}

/// One frame of a video at `at_ms`, as PNG bytes.
pub async fn frame(ffmpeg: &str, path: &Path, at_ms: i64, cancel: &CancellationToken) -> Result<Vec<u8>> {
    let at = format!("{:.3}", at_ms.max(0) as f64 / 1000.0);
    run(
        ffmpeg,
        &[
            "-v",
            "error",
            "-ss",
            &at,
            "-i",
            &path.to_string_lossy(),
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ]
        .map(String::from),
        cancel,
    )
    .await
}

/// Fills in what can only be learned by decoding: duration, size, thumbnail, waveform.
pub struct Analyse;
#[async_trait::async_trait]
impl JobHandler for Analyse {
    async fn run(&self, job: JobCtx) -> Result<Outcome> {
        let id = job.job.payload.get("asset_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let (asset, path) = assets::path(&job, &id)?;
        let mut meta = asset.meta.clone();
        let (mut w, mut h, mut d) = (asset.width, asset.height, asset.duration_ms);
        match asset.kind {
            assets::AssetKind::Image if !meta.analysed => {
                let bytes = store::get(&job.k, &asset.sha256)?;
                let f = image_facts(&job.k, &bytes)?;
                (w, h) = (Some(f.width as i64), Some(f.height as i64));
                meta.thumb = Some(f.thumb);
                meta.phash = Some(f.phash);
            }
            assets::AssetKind::Video | assets::AssetKind::Audio => match tools::find_ffmpeg(&job.k) {
                None => {
                    meta.analysis_error =
                        Some("Install FFmpeg to see the length, preview and sound of this file.".into())
                }
                Some(ff) => {
                    let p = probe(&ff.probe, &path, &job.cancel).await?;
                    (w, h, d) = (p.width.or(w), p.height.or(h), p.duration_ms.or(d));
                    meta.video_codec = p.video_codec;
                    meta.audio_codec = p.audio_codec;
                    meta.fps = p.fps;
                    meta.has_audio = Some(p.has_audio);
                    if p.has_audio {
                        meta.waveform = waveform(&ff.path, &path, 200, &job.cancel).await?;
                    }
                    if p.has_video {
                        let at = d.map_or(0, |d| (d / 10).min(1000));
                        let png = frame(&ff.path, &path, at, &job.cancel).await?;
                        let img = decode(&png)?;
                        meta.thumb = Some(thumb_of(&job.k, &img)?);
                        meta.phash = Some(dhash(&img));
                    }
                }
            },
            _ => {}
        }
        meta.analysed = true;
        let ws = job.workspace()?.to_string();
        job.write(|tx| {
            tx.execute(
                "UPDATE content_assets SET width=?, height=?, duration_ms=?, meta=?, updated_at=? WHERE id=?",
                params![w, h, d, serde_json::to_string(&meta)?, tx.now, id],
            )?;
            tx.emit(chausar_kernel::NewEvent::new(
                &ws,
                "content",
                "asset_updated",
                &id,
                json!({"analysed": true}),
            ))?;
            Ok(())
        })?;
        Outcome::done()
    }
}
