//! A slot stays reserved if its drive or folder disappears. The matching tag
//! inside the home prevents a replacement folder inheriting its name and backup.
use super::{LIMIT, Result, create, directory, occupied};
use crate::engine::listener::read;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use uuid::Uuid;

const TAG: &str = "desktop-id";

#[derive(Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Card {
    pub name: String,
    pub archived: bool,
    // Only a folder allocated by Create may bootstrap an empty database.
    new_home: bool,
    tag: String,
    pub backup: Option<super::recovery::Copy>,
}

fn file(home: &Path, name: &str) -> bool {
    home.join(name).symlink_metadata().is_ok_and(|m| {
        #[cfg(unix)]
        if std::os::unix::fs::MetadataExt::nlink(&m) != 1 {
            return false;
        }
        m.is_file()
    })
}

pub(super) fn reserved(root: &Path, id: u8) -> bool {
    !matches!(root.join(format!("{id}.json")).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
}

pub(super) fn label(input: &str) -> Result<String> {
    if input.chars().any(|c| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return Err("name");
    }
    let name = input.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() > 60 {
        return Err("name");
    }
    Ok(name)
}

impl Card {
    pub fn load(root: &Path, id: u8) -> Result<Self> {
        if !(1..=LIMIT).contains(&id) || !directory(root)? {
            return Err("changed");
        }
        if !reserved(root, id) {
            return Ok(Self::default()); // Numbered homes made by earlier versions.
        }
        let bytes = read(root, &format!("{id}.json")).ok_or("folder")?;
        let card: Self = serde_json::from_slice(&bytes).map_err(|_| "folder")?;
        if Uuid::parse_str(&card.tag).is_err() || label(&card.name)? != card.name {
            return Err("folder");
        }
        Ok(card)
    }

    pub fn available(&self, home: &Path) -> bool {
        directory(home) == Ok(true)
            && (self.tag.is_empty() || read(home, TAG).as_deref() == Some(self.tag.as_bytes()))
    }

    pub fn stopped(root: &Path, id: u8) -> Result<Self> {
        let card = Self::load(root, id)?;
        let home = root.join(id.to_string());
        if !card.available(&home) || occupied(&home) {
            return Err("folder");
        }
        Ok(card)
    }

    // Never let serve bootstrap an empty database over an existing business.
    pub fn ready(&self, home: &Path) -> Result<()> {
        if self.archived {
            return Err("changed");
        }
        if file(home, "chausar.sqlite") {
            if !file(home, "owner.token") {
                return Err("missing");
            }
        } else if !self.new_home
            || self.tag.is_empty()
            || !fs::read_dir(home)
                .map_err(|_| "folder")?
                .all(|entry| entry.is_ok_and(|e| e.file_name() == TAG))
        {
            return Err("missing");
        }
        Ok(())
    }

    pub fn save(&mut self, root: &Path, id: u8) -> Result<()> {
        let home = root.join(id.to_string());
        if !self.available(&home) {
            return Err("changed");
        }
        if self.tag.is_empty() {
            // A failed metadata write can leave our tag in place. Retry only
            // with a valid tag in this exact directory.
            self.tag = if let Some(existing) = read(&home, TAG) {
                let value = String::from_utf8(existing).map_err(|_| "folder")?;
                Uuid::parse_str(&value).map_err(|_| "folder")?;
                value
            } else {
                let value = Uuid::new_v4().to_string();
                let mut tag = File::create_new(home.join(TAG)).map_err(|_| "folder")?;
                tag.write_all(value.as_bytes()).and_then(|_| tag.sync_all()).map_err(|_| "folder")?;
                value
            };
        }
        let temp = root.join(format!("{}.new", Uuid::new_v4()));
        let mut file = File::create_new(&temp).map_err(|_| "folder")?;
        let write = || -> std::io::Result<()> {
            file.write_all(&serde_json::to_vec(self)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, root.join(format!("{id}.json")))
        };
        write().map_err(|_| {
            let _ = fs::remove_file(temp);
            "folder"
        })
    }

    pub fn add(root: &Path, ids: &[u8], name: &str) -> Result<u8> {
        let name = label(name)?;
        if !name.is_empty() {
            for &other in ids {
                if Self::load(root, other)?.name.to_lowercase() == name.to_lowercase() {
                    return Err("duplicate");
                }
            }
        }
        let id = (1..=LIMIT).find(|id| !ids.contains(id)).ok_or("changed")?;
        if !directory(root)? {
            create(root)?;
        }
        if reserved(root, id) {
            return Err("changed");
        }
        create(&root.join(id.to_string()))?;
        Self { name, new_home: true, ..Self::default() }.save(root, id)?;
        Ok(id)
    }

    pub fn register(&mut self, root: &Path, id: u8) -> Result<()> {
        if self.tag.is_empty() || self.new_home {
            self.new_home = false;
            self.save(root, id)?;
        }
        Ok(())
    }
}
