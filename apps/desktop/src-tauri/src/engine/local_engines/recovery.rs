//! The sidecar owns SQLite, integrity checks, workspace move guards and the
//! restore journal. The desktop pins the reviewed home, files and backup.
use super::{Engine, Process, Result, catalog::Card, directory, process};
use crate::database_recovery::check::{self, Finding, Snapshot};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Deserialize, Serialize, PartialEq)]
pub(super) struct Copy {
    at: i64,
    files: u64,
    digest: String,
}

#[derive(Serialize)]
pub(super) struct Summary {
    at: i64,
    files: u64,
}

fn manifest(home: &Path, at: i64) -> Result<(PathBuf, String)> {
    let backups = home.join("backups");
    let dir = backups.join(format!("chausar-{at}"));
    if !directory(&backups)? || !directory(&dir)? {
        return Err("backup");
    }
    for name in ["manifest.json", "chausar.sqlite", "files.list"] {
        if !dir.join(name).symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err("backup");
        }
    }
    directory(&dir.join("data"))?;
    let mut data = Vec::new();
    fs::File::open(dir.join("manifest.json"))
        .and_then(|f| f.take(262145).read_to_end(&mut data))
        .map_err(|_| "backup")?;
    if data.len() > 262144 {
        return Err("backup");
    }
    Ok((dir, hex::encode(Sha256::digest(data))))
}

impl Copy {
    pub fn summary(&self) -> Option<Summary> {
        // Never send an invalid date from a damaged catalog to the renderer.
        (1..=8_640_000_000_000_000).contains(&self.at).then_some(Summary { at: self.at, files: self.files })
    }

    fn path(&self, home: &Path) -> Result<PathBuf> {
        let (path, digest) = manifest(home, self.at)?;
        if digest != self.digest {
            return Err("backup");
        }
        Ok(path)
    }

    pub fn make(child: &mut Process, home: &Path) -> Result<Self> {
        directory(&home.join("backups"))?;
        let reply = child.post("/api/op/backups.make", json!({})).ok_or("backup")?;
        let at = reply["created_at"].as_i64().ok_or("backup")?;
        if !reply["checked_at"].is_number()
            || !reply["problem"].is_null()
            || reply["id"] != format!("chausar-{at}")
        {
            return Err("backup");
        }
        let files = reply["files"].as_u64().ok_or("backup")?;
        let (_, digest) = manifest(home, at)?;
        Ok(Self { at, files, digest })
    }
}

#[derive(Serialize)]
pub(super) struct Report {
    id: u8,
    result: &'static str,
    ticket: Option<String>,
}

pub(super) struct Review {
    id: u8,
    ticket: String,
    database: Snapshot,
    card: Card,
}

fn inspect(engine: &Engine, home: &Path, database: Option<Snapshot>) -> Finding {
    check::inspect(home, database, || {
        process::isolated(engine, home).arg("database-check").status().ok()?.code()
    })
}

pub(super) fn review(engine: &Engine, root: &Path, id: u8) -> Result<(Report, Option<Review>)> {
    let card = Card::stopped(root, id)?;
    if card.archived {
        return Err("changed");
    }
    let home = root.join(id.to_string());
    if !engine.bin.is_file() {
        return Err("engine");
    }
    let database = Snapshot::read(&home);
    let finding = inspect(engine, &home, database);
    let result = match finding {
        Finding::Healthy => "healthy",
        Finding::InvalidHeader | Finding::Damaged => "damaged",
        Finding::Pending => "pending",
        Finding::Busy => return Err("busy"),
        Finding::Changed => return Err("changed"),
        Finding::Unavailable => return Err("missing"),
    };
    let review = database
        .filter(|_| {
            finding != Finding::Pending && card.backup.as_ref().is_some_and(|copy| copy.path(&home).is_ok())
        })
        .map(|database| Review { id, ticket: uuid::Uuid::new_v4().to_string(), database, card });
    Ok((Report { id, result, ticket: review.as_ref().map(|r| r.ticket.clone()) }, review))
}

impl Review {
    pub fn restore(self, engine: &Engine, root: &Path, id: u8, ticket: String) -> Result<()> {
        if (self.id, self.ticket) != (id, ticket) {
            return Err("changed");
        }
        let card = Card::stopped(root, id)?;
        if card != self.card {
            return Err("changed");
        }
        let home = root.join(id.to_string());
        if !engine.bin.is_file() {
            return Err("engine");
        }
        card.ready(&home)?;
        let dir = card.backup.as_ref().ok_or("changed")?.path(&home)?;
        for name in ["restoring.json", "restore-request.json", "chausar.sqlite.restoring", "restoring-files"]
        {
            if !matches!(home.join(name).symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err("changed");
            }
        }
        for name in ["replaced", "content", "voice"] {
            directory(&home.join(name))?;
        }
        if !check::can_replace(&home, Some(self.database)) {
            return Err("changed");
        }
        // Never pass --latest. A newer backup can appear while the owner reads.
        let status =
            process::isolated(engine, &home).arg("restore").arg(dir).status().map_err(|_| "restore")?;
        if !status.success() {
            return Err("restore");
        }
        if inspect(engine, &home, Snapshot::read(&home)) != Finding::Healthy {
            return Err("verify");
        }
        Ok(())
    }
}
