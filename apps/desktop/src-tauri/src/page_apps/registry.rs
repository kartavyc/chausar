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

    pub fn current(&self, target: &Target, scope: &str) -> bool {
        self.target.version == target.version
            && (self.scope == scope || scope.split_once(':').is_some_and(|(_, page)| self.scope == page))
    }

    fn matches(&self, ws: &str, target: &Target, scope: &str) -> bool {
        self.workspace == ws
            && self.target.id == target.id
            && self.target.page == target.page
            && match (self.scope.split_once(':'), scope.split_once(':')) {
                (Some((saved, _)), Some((current, _))) => saved == current,
                // A legacy grant has no separate account binding. Match only the current page and login.
                _ => self.current(target, scope),
            }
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

    pub fn read_matching(
        &self,
        id: &str,
        ws: &str,
        target: &Target,
        scope: &str,
    ) -> Result<Grant, &'static str> {
        let grant = self.read(id)?;
        if grant.matches(ws, target, scope) { Ok(grant) } else { Err(UNAVAILABLE) }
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

    pub fn entries(&self, ws: &str, target: &Target, scope: &str) -> Result<Vec<Grant>, &'static str> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(_) => return Err(FAILED),
        };
        Ok(entries
            .filter_map(Result::ok)
            .filter_map(|e| e.file_name().into_string().ok())
            .filter_map(|file| self.read(file.strip_suffix(".json")?).ok())
            .filter(|grant| grant.matches(ws, target, scope))
            .collect())
    }

    pub fn revoke(&self, id: &str) -> Result<(), &'static str> {
        fs::remove_file(self.file(id)?).map_err(|_| FAILED)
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
        registry.revoke(&first.id).unwrap();
        assert!(registry.read(&first.id).is_err());
        assert!(registry.read("../desktop-pages").is_err());
        assert_eq!(registry.entries(&first.workspace, &first.target, &first.scope).unwrap().len(), 1);
        let remaining = registry.read(&second.id).unwrap();
        assert!(!remaining.approved.contains(&Ability::Ask));
        assert!(remaining.approved.contains(&Ability::Notify));
        assert!(!remaining.matches("other-workspace", &second.target, &second.scope));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn management_lists_and_selects_only_the_current_accounts_copies() {
        let (root, registry, first) = fixture("accounts");
        let mut second = first.clone();
        second.id = "pageapp_22222222222222222222222222222222".into();
        second.scope = "second-account:second-logins-page".into();
        registry.save(&first).unwrap();
        registry.save(&second).unwrap();
        for (own, other) in [(&first, &second), (&second, &first)] {
            let visible = registry.entries(&own.workspace, &own.target, &own.scope).unwrap();
            assert_eq!(visible.len(), 1);
            assert_eq!(visible[0].id, own.id);
            assert!(visible[0].current(&own.target, &own.scope));
            assert!(registry.read_matching(&other.id, &own.workspace, &own.target, &own.scope).is_err());
        }

        // The same account can still revoke an old copy after updating the dashboard or signing in again.
        let mut updated = first.target.clone();
        updated.version += 1;
        let scope = "first-account:page-version-two";
        let grant = registry.read_matching(&first.id, &first.workspace, &updated, scope).unwrap();
        assert!(!grant.current(&updated, scope));
        assert!(!grant.current(&first.target, "first-account:new-login"));
        registry.revoke(&grant.id).unwrap();
        assert!(registry.read(&second.id).is_ok());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_legacy_copy_is_manageable_only_when_its_original_page_and_login_are_current() {
        let (root, registry, mut grant) = fixture("legacy");
        let scope = std::mem::replace(&mut grant.scope, "page-version-one".into());
        registry.save(&grant).unwrap();
        let visible = registry.entries(&grant.workspace, &grant.target, &scope).unwrap();
        assert_eq!(visible.len(), 1);
        assert!(visible[0].current(&grant.target, &scope));
        let different = "second-account:second-logins-page";
        assert!(registry.entries(&grant.workspace, &grant.target, different).unwrap().is_empty());
        assert!(registry.read_matching(&grant.id, &grant.workspace, &grant.target, different).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
