//! What describes an earlier revision of a file.

use crate::mime;
use crate::model::File;
use crate::store::{Store, head_of};
use chausar_kernel::Result;
use rusqlite::params;

impl Store {
    /// `f` as it was at `version`, so bytes and description never come from two revisions. Which
    /// file it is, its state and its draft and withheld marks stay as they are today: an old revision
    /// is never freer than the file. The old place is only reported, nothing is opened by it.
    pub(crate) fn as_of(&self, ws: &str, mut f: File, version: u32) -> Result<File> {
        // The current revision is where the file is now: a rename makes no new version.
        if version == f.version {
            return Ok(f);
        }
        // Refuses another workspace's file, an unknown version and a missing copy.
        let copy = self.content_path(ws, &f, Some(version))?;
        let (sha256, size, path, by) = self.k.db().read(|c| {
            Ok(c.query_row(
                "SELECT sha256, size, path, by FROM file_versions WHERE file_id=? AND version=?",
                params![f.id, version],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, i64>(1)? as u64,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                },
            )?)
        })?;
        f.name = path.rsplit('/').next().unwrap_or_default().to_string();
        // A version keeps no type of its own. It came from this name and these first bytes.
        f.mime = mime::sniff(&f.name, &head_of(&copy)?);
        (f.version, f.sha256, f.size, f.path, f.by) = (version, sha256, size, path, by);
        Ok(f)
    }
}
