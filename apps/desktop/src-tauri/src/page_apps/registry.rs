use super::{Ability, FAILED, Platform, Target, UNAVAILABLE, valid_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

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

    pub fn manageable(&self, account: &str, current: bool) -> bool {
        // Legacy grants lack an account binding. Only their exact original page and login prove ownership.
        match self.scope.split_once(':') {
            Some((saved, _)) => saved == account,
            None => current,
        }
    }

    fn matches(&self, ws: &str, target: Option<&Target>) -> bool {
        self.workspace == ws
            && target.is_none_or(|target| self.target.id == target.id && self.target.page == target.page)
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

    pub fn read_in(&self, id: &str, ws: &str, target: Option<&Target>) -> Result<Grant, &'static str> {
        let grant = self.read(id)?;
        if grant.matches(ws, target) { Ok(grant) } else { Err(UNAVAILABLE) }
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

    pub fn entries(&self, ws: &str, target: Option<&Target>) -> Result<Vec<Grant>, &'static str> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(_) => return Err(FAILED),
        };
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|file| self.read(file.strip_suffix(".json")?).ok())
            .filter(|grant| grant.matches(ws, target))
            .collect())
    }

    pub fn revoke(
        &self,
        grant: &Grant,
        account: &str,
        current: bool,
        platform: Platform,
        folder: &Path,
    ) -> Result<bool, &'static str> {
        if !grant.manageable(account, current) {
            return Err(UNAVAILABLE);
        }
        fs::remove_file(self.file(&grant.id)?).map_err(|_| FAILED)?;
        Ok(platform.remove(folder, &grant.id, &grant.title).is_ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(test: &str) -> (PathBuf, Registry, Grant) {
        let root = std::env::temp_dir().join(format!("chausar-page-registry-{test}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let registry = Registry(root.join("desktop-pages"));
        let grant = Grant {
            id: "pageapp_0123456789abcdef0123456789abcdef".into(),
            target: Target { id: "fixture-board".into(), page: "first".into(), version: 1 },
            workspace: "fixture-workspace".into(),
            title: "Page".into(),
            scope: "first-account:page-version-one".into(),
            hindi: false,
            approved: BTreeSet::new(),
        };
        (root, registry, grant)
    }

    #[test]
    fn revoking_one_copy_preserves_the_other_and_its_distinct_permissions() {
        let (root, registry, mut first) = fixture("copies");
        let mut second = first.clone();
        second.id = "pageapp_22222222222222222222222222222222".into();
        registry.save(&first).unwrap();
        registry.save(&second).unwrap();
        first.approved.insert(Ability::Ask);
        second.approved.insert(Ability::Notify);
        registry.save(&first).unwrap();
        registry.save(&second).unwrap();
        assert!(!registry.read(&first.id).unwrap().approved.contains(&Ability::Notify));
        assert!(registry.revoke(&first, "first-account", true, Platform::Linux, &root).unwrap());
        assert!(registry.read(&first.id).is_err());
        assert!(registry.read("../desktop-pages").is_err());
        assert_eq!(registry.entries(&first.workspace, Some(&first.target)).unwrap().len(), 1);
        let remaining = registry.read(&second.id).unwrap();
        assert!(!remaining.approved.contains(&Ability::Ask));
        assert!(remaining.approved.contains(&Ability::Notify));
        assert!(registry.read_in(&remaining.id, "other-workspace", None).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn obsolete_copies_can_be_listed_and_removed_only_by_the_installing_account() {
        let (root, registry, first) = fixture("accounts");
        let folder = root.join("shortcuts");
        let platform = Platform::Linux;
        let mut second = first.clone();
        second.id = "pageapp_22222222222222222222222222222222".into();
        second.scope = "second-account:second-logins-page".into();
        for grant in [&first, &second] {
            registry.save(grant).unwrap();
            platform.write(&folder, &root.join("Chausar"), &grant.id, &grant.title).unwrap();
        }
        for (account, own, other) in [("first-account", &first, &second), ("second-account", &second, &first)]
        {
            let visible: Vec<_> = registry
                .entries(&own.workspace, None)
                .unwrap()
                .into_iter()
                .filter(|grant| grant.manageable(account, false))
                .collect();
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].id, own.id);
            assert!(registry.revoke(other, account, false, platform, &folder).is_err());
            assert!(registry.read(&other.id).is_ok());
        }

        let grant = registry.read_in(&first.id, &first.workspace, None).unwrap();
        assert!(registry.revoke(&grant, "first-account", false, platform, &folder).unwrap());
        assert!(registry.read(&first.id).is_err());
        assert!(registry.read(&second.id).is_ok());
        assert!(!folder.join(format!("dev.chausar.{}.desktop", first.id)).exists());
        assert!(folder.join(format!("dev.chausar.{}.desktop", second.id)).is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_legacy_copy_is_manageable_only_when_its_original_page_and_login_are_current() {
        let (root, registry, mut grant) = fixture("legacy");
        grant.scope = "page-version-one".into();
        registry.save(&grant).unwrap();
        let saved = registry.read_in(&grant.id, &grant.workspace, Some(&grant.target)).unwrap();
        assert!(saved.manageable("first-account", true));
        assert!(!saved.manageable("first-account", false));
        assert!(registry.revoke(&saved, "first-account", false, Platform::Linux, &root).is_err());
        let wrong_page = Target { page: "sibling".into(), ..grant.target.clone() };
        assert!(registry.read_in(&grant.id, &grant.workspace, Some(&wrong_page)).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
