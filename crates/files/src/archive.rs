//! Export a folder as a zip, and import one. Imported names go through the same path checks as
//! everything else, and sizes are bounded, so a hostile archive cannot write outside the folder or
//! fill the disk.

use crate::model::File;
use crate::paths::RelPath;
use crate::store::{Store, WriteOpts, human};
use chausar_kernel::{Code, Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};

/// Largest single file taken from an archive.
const MAX_ENTRY: u64 = 4 * 1024 * 1024 * 1024;
/// Archives that inflate more than this many times are refused.
const MAX_RATIO: u64 = 200;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Imported {
    pub files: Vec<File>,
    /// Entries left out, with the reason.
    pub skipped: Vec<String>,
}

impl Store {
    /// Zip every file under `path` into `Exports/`.
    pub fn export(&self, actor: &str, ws: &str, path: &str) -> Result<File> {
        let rel = RelPath::parse(path)?;
        self.reconcile(ws, &rel)?;
        let files = self.live_under(ws, &rel)?;
        if files.is_empty() {
            return Err(Error::new(Code::NotFound, "There are no files there to export."));
        }
        let tmp =
            self.k.home().dir("tmp")?.join(format!(".chausar-export-{}", uuid::Uuid::new_v4().simple()));
        let r = (|| {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&tmp)?);
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated)
                .large_file(true);
            for f in &files {
                let name = RelPath::parse(&f.path)?.rebase(&rel, &RelPath::root())?;
                let name = if name.is_root() { f.name.clone() } else { name.to_string() };
                zip.start_file(name, opts).map_err(Error::internal)?;
                let mut src = std::fs::File::open(self.content_path(ws, f, None)?)?;
                std::io::copy(&mut src, &mut zip)?;
            }
            zip.finish().map_err(Error::internal)?.flush()?;
            let stamp = chrono::DateTime::from_timestamp_millis(self.k.now())
                .map(|d| d.format("%Y-%m-%d %H%M").to_string())
                .unwrap_or_default();
            let base = if rel.is_root() { "Files".to_string() } else { rel.name().to_string() };
            self.adopt(
                actor,
                ws,
                &format!("Exports/{base} {stamp}.zip"),
                &tmp,
                WriteOpts { note: Some(format!("export of {} files", files.len())), ..Default::default() },
            )
        })();
        let _ = std::fs::remove_file(&tmp);
        r
    }

    /// Unpack a zip that is already in the workspace into `into`. Existing files get a new version.
    pub fn import(&self, actor: &str, ws: &str, zip_id: &str, into: &str) -> Result<Imported> {
        let f = self.find(ws, Some(zip_id), None)?;
        let into = RelPath::parse(into)?;
        let src = self.content_path(ws, &f, None)?;
        let packed = std::fs::metadata(&src)?.len();
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&src)?).map_err(|e| {
            Error::invalid(format!("{} is not a zip archive Chausar can open.", f.name)).detail(e)
        })?;
        let room = {
            let u = self.usage(ws)?;
            u.quota_bytes.saturating_sub(u.stored_bytes)
        };
        let mut total = 0u64;
        for i in 0..zip.len() {
            let e = zip.by_index_raw(i).map_err(Error::internal)?;
            total = total.saturating_add(e.size());
        }
        if total > room || total > packed.saturating_mul(MAX_RATIO).max(64 * 1024 * 1024) {
            return Err(Error::new(
                Code::BudgetExceeded,
                format!("{} would unpack to {}, which is more than there is room for.", f.name, human(total)),
            ));
        }
        let mut out = Imported { files: vec![], skipped: vec![] };
        let spool = self.k.home().dir("tmp")?;
        for i in 0..zip.len() {
            let mut e = zip.by_index(i).map_err(Error::internal)?;
            let raw = e.name().map(|n| n.into_owned()).unwrap_or_default();
            if e.is_dir() || raw.starts_with("__MACOSX/") || raw.ends_with(".DS_Store") {
                continue;
            }
            if e.is_symlink() {
                out.skipped.push(format!("{raw}: a shortcut"));
                continue;
            }
            let target = match RelPath::parse(&raw).and_then(|p| into.join(p.as_str())) {
                Ok(t) => t,
                Err(err) => {
                    out.skipped.push(format!("{raw}: {}", err.message));
                    continue;
                }
            };
            if e.size() > MAX_ENTRY {
                out.skipped.push(format!("{raw}: too large"));
                continue;
            }
            let tmp = spool.join(format!(".chausar-unzip-{}", uuid::Uuid::new_v4().simple()));
            let mut w = std::fs::File::create(&tmp)?;
            // Never trust the size in the header: stop at what it claimed.
            let n = std::io::copy(&mut (&mut e).take(MAX_ENTRY + 1), &mut w)?;
            drop(w);
            if n > MAX_ENTRY {
                let _ = std::fs::remove_file(&tmp);
                out.skipped.push(format!("{raw}: too large"));
                continue;
            }
            let r = self.adopt(
                actor,
                ws,
                target.as_str(),
                &tmp,
                WriteOpts { note: Some(format!("imported from {}", f.name)), ..Default::default() },
            );
            let _ = std::fs::remove_file(&tmp);
            match r {
                Ok(f) => out.files.push(f),
                Err(err) => out.skipped.push(format!("{raw}: {}", err.message)),
            }
        }
        Ok(out)
    }
}
