//! Check the encoded file before recording the video, optional sidecar and
//! finished job together. A stop or an archived duplicate rolls back all three.
use super::{Timeline, captions};
use crate::assets::{self, AssetKind, AssetState, NewAsset};
use crate::media::{self, Probe};
use crate::renders::{self, Render, RenderState};
use crate::rights::{self, Origin, Provenance, Rights, Use};
use crate::{store, tools};
use chausar_kernel::{Code, Error, JobCtx, Result};
use serde_json::json;
use std::path::Path;

pub(super) struct Output<'a> {
    pub render: &'a Render,
    pub timeline: &'a Timeline,
    pub total: i64,
    pub title: &'a str,
    pub sources: Vec<String>,
    pub synthetic: bool,
    pub staged: bool,
    pub disclosure: Option<String>,
    pub chunks: usize,
    pub elapsed: i64,
    pub encoder: String,
}

pub(super) fn allowed(a: &assets::Asset, now: chausar_kernel::Ms) -> Result<()> {
    if let Some(problem) =
        rights::check(&a.id, &a.rights, &a.provenance, Use::Internal, now).into_iter().find(|p| p.blocking)
    {
        return Err(Error::new(Code::Denied, problem.message));
    }
    Ok(())
}

fn verify(t: &Timeline, total: i64, measured: &Probe) -> Result<()> {
    // Allow one partial picture and one AAC packet at the end.
    let tolerance = 1000_u64.div_ceil(u64::from(t.fps)) + 22;
    if !measured.has_video
        || !measured.has_audio
        || measured.width != Some(t.width as i64)
        || measured.height != Some(t.height as i64)
        || measured.duration_ms.is_none_or(|ms| ms <= 0 || ms.abs_diff(total) > tolerance)
    {
        return Err(Error::invalid("The exported file does not match the video size, sound or timing.")
            .recovery("Check the source clips and try the export again."));
    }
    Ok(())
}

impl Output<'_> {
    pub async fn finish(self, job: &JobCtx, ff: &tools::Ffmpeg, file: &Path) -> Result<()> {
        let ws = job.workspace()?;
        let r = self.render;
        let measured = media::probe(&ff.probe, file, &job.cancel).await?;
        verify(self.timeline, self.total, &measured)?;
        let (hash, size) = store::put_file(&job.k, file)?;
        let sidecar = self
            .timeline
            .captions
            .as_ref()
            .filter(|c| !c.burn_in && !c.cues.is_empty())
            .map(|c| captions::to_srt(&c.cues));
        let caption_hash = sidecar.as_ref().map(|s| store::put(&job.k, s.as_bytes())).transpose()?;
        let name = format!(
            "{}{}",
            self.title,
            r.variant.as_deref().or(r.preset.as_deref()).map(|v| format!(" ({v})")).unwrap_or_default()
        );
        let rights = Rights { licence: Some("owned".into()), ..Default::default() };
        let source = Provenance {
            origin: Origin::Rendered,
            project_id: Some(r.project_id.clone()),
            render_id: Some(r.id.clone()),
            ..Default::default()
        };
        job.write(|tx| {
            let current = renders::get(tx, ws, &r.id)?;
            if current.state != RenderState::Rendering || current.job_id.as_ref() != Some(&job.job.id)
                || job.cancel.is_cancelled() {
                return Err(Error::new(Code::Cancelled, "Stopped."));
            }
            // Someone may withdraw consent while the encoder is working.
            for id in &self.sources {
                allowed(&assets::get(tx, ws, id)?, tx.now)?;
            }
            let record = |hash: &str, size: i64, a: NewAsset| -> Result<String> {
                let (asset, _) = assets::record(tx, ws, hash, size, a)?;
                if asset.state != AssetState::Active {
                    return Err(Error::conflict("This file already exists in Content. Check the original asset and restore it if archived."));
                }
                Ok(asset.id)
            };
            let video = record(&hash, size as i64, NewAsset {
                name: format!("{name}.mp4"), mime: "video/mp4".into(), tags: vec!["render".into()],
                rights: rights.clone(),
                provenance: Provenance {
                    derived_from: self.sources, synthetic: self.synthetic, virtually_staged: self.staged,
                    ..source.clone()
                },
                width: measured.width, height: measured.height, duration_ms: measured.duration_ms,
                ..Default::default()
            })?;
            let captions_asset = if let (Some(text), Some(hash)) = (sidecar, caption_hash) {
                Some(record(&hash, text.len() as i64, NewAsset {
                    name: format!("{name}.srt"), mime: "application/x-subrip".into(),
                    kind: Some(AssetKind::Document), tags: vec!["captions".into()],
                    rights, provenance: source, ..Default::default()
                })?)
            } else { None };
            let info = json!({
                "encoder": self.encoder, "hardware": ff.hardware_h264.is_some(),
                "chunks": self.chunks, "ms": self.elapsed, "duration_ms": self.total,
                "file_duration_ms": measured.duration_ms, "width": measured.width,
                "height": measured.height, "video_codec": measured.video_codec, "audio_codec": measured.audio_codec,
                "disclosure": self.disclosure, "captions_asset_id": captions_asset, "file_stem": name,
                "ffmpeg": ff.version, "ffmpeg_licence": ff.licence
            });
            renders::finish(tx, ws, &r.id, &video, &info)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_or_missing_parts_cannot_pass_the_saved_check() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.mp4");
        std::fs::write(&path, b"complete").unwrap();
        let expected = store::hash_file(&path).unwrap();
        std::fs::write(&path, b"comp").unwrap();
        assert_ne!(store::hash_file(&path).unwrap(), expected);
        std::fs::remove_file(&path).unwrap();
        assert!(store::hash_file(&path).is_err());
    }

    #[test]
    fn exported_file_must_match_the_project() {
        let t = Timeline::default();
        let mut file = Probe {
            has_video: true,
            has_audio: true,
            width: Some(1080),
            height: Some(1920),
            duration_ms: Some(2033),
            ..Default::default()
        };
        verify(&t, 2000, &file).unwrap();
        assert!(verify(&t, 3000, &file).is_err());
        file.has_audio = false;
        assert!(verify(&t, 2000, &file).is_err());
        file.has_audio = true;
        file.height = Some(1080);
        assert!(verify(&t, 2000, &file).is_err());
    }
}
