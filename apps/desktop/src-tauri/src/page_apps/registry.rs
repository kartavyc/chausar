use super::{Ability, FAILED, Target, UNAVAILABLE, valid_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    pub id: String,
    pub target: Target,
    pub workspace: String,
    pub title: String,
    pub scope: String,
    pub hindi: bool,
    pub approved: BTreeSet<Ability>,
}

impl Grant {
    pub fn input(&self) -> Value {
        json!({"id": self.target.id, "page": self.target.page, "version": self.target.version, "scope": self.scope})
    }

    pub fn matches(&self, ws: &str, target: &Target) -> bool {
        self.workspace == ws && self.target.id == target.id && self.target.page == target.page
    }
}

pub(super) struct Registry(pub PathBuf);

impl Registry {
    fn file(&self, id: &str) -> Result<PathBuf, &'static str> {
        if valid_id(id) { Ok(self.0.join(format!("{id}.json"))) } else { Err(UNAVAILABLE) }
    }

    pub fn read(&self, id: &str) -> Result<Grant, &'static str> {
        let bytes = fs::read(self.file(id)?).map_err(|_| UNAVAILABLE)?;
        let grant: Grant = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
        if grant.id == id { Ok(grant) } else { Err(UNAVAILABLE) }
    }

    pub fn save(&self, grant: &Grant) -> Result<(), &'static str> {
        let path = self.file(&grant.id)?;
        let temp = path.with_extension("new");
        let out = (|| -> io::Result<()> {
            fs::create_dir_all(&self.0)?;
            let mut file = File::create_new(&temp)?;
            file.write_all(&serde_json::to_vec(grant)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &path)
        })();
        let _ = fs::remove_file(temp);
        out.map_err(|_| FAILED)
    }

    pub fn entries(&self) -> Result<Vec<Grant>, &'static str> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(_) => return Err(FAILED),
        };
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|file| self.read(file.strip_suffix(".json")?).ok())
            .collect())
    }

    pub fn revoke(&self, id: &str) -> Result<(), &'static str> {
        fs::remove_file(self.file(id)?).map_err(|_| FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoking_one_copy_preserves_the_other_and_its_distinct_permissions() {
        let root = std::env::temp_dir().join(format!("chausar-page-registry-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let registry = Registry(root.join("desktop-pages"));
        let mut first = Grant {
            id: "pageapp_0123456789abcdef0123456789abcdef".into(),
            target: Target { id: "fixture-board".into(), page: "first".into(), version: 1 },
            workspace: "fixture-workspace".into(),
            title: "Page".into(),
            scope: "fixture-scope".into(),
            hindi: false,
            approved: BTreeSet::new(),
        };
        let mut second = first.clone();
        second.id = "pageapp_22222222222222222222222222222222".into();
        registry.save(&first).unwrap();
        registry.save(&second).unwrap();
        first.approved.insert(Ability::Ask);
        second.approved.insert(Ability::Notify);
        registry.save(&first).unwrap();
        registry.save(&second).unwrap();
        assert!(!registry.read(&first.id).unwrap().approved.contains(&Ability::Notify));
        registry.revoke(&first.id).unwrap();
        assert!(registry.read(&first.id).is_err());
        assert!(registry.read("../desktop-pages").is_err());
        assert_eq!(registry.entries().unwrap().len(), 1);
        let remaining = registry.read(&second.id).unwrap();
        assert!(!remaining.approved.contains(&Ability::Ask));
        assert!(remaining.approved.contains(&Ability::Notify));
        assert!(!remaining.matches("other-workspace", &second.target));
        fs::remove_dir_all(root).unwrap();
    }
}
