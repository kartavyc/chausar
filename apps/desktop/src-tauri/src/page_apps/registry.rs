use super::{Ability, FAILED, Platform, Target, UNAVAILABLE, launcher::Shortcut, valid_id};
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
    // A reviewed copy has explicit decisions for both abilities, including refusals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_epoch: Option<String>,
    // A legacy page scope stays intact for existing questions. Its account is recorded separately.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shortcut: Option<Shortcut>,
}

impl Grant {
    pub fn input(&self) -> Value {
        json!({"id": self.target.id, "page": self.target.page, "version": self.target.version, "scope": self.scope, "launcher":self.id, "revision":self.revision})
    }

    pub fn manageable(&self, account: &str, current: bool) -> bool {
        match self.scope.split_once(':').map(|(saved, _)| saved).or(self.owner.as_deref()) {
            Some(saved) => saved == account,
            None => current,
        }
    }

    pub fn needs_owner(&self) -> bool {
        !self.scope.contains(':') && self.owner.is_none()
    }

    fn matches(&self, ws: Option<&str>, target: Option<&Target>) -> bool {
        ws.is_none_or(|ws| self.workspace == ws)
            && target.is_none_or(|target| self.target.id == target.id && self.target.page == target.page)
    }
}

#[derive(Deserialize)]
pub(super) struct LauncherAccess {
    pub account: String,
    pub current: Vec<bool>,
}

pub(super) struct Registry(pub PathBuf);

impl Registry {
    fn file(&self, id: &str) -> Result<PathBuf, &'static str> {
        if valid_id(id) { Ok(self.0.join(format!("{id}.json"))) } else { Err(UNAVAILABLE) }
    }

    pub fn read(&self, id: &str) -> Result<Grant, &'static str> {
        let file = self.file(id)?;
        if !fs::symlink_metadata(&self.0).is_ok_and(|m| m.is_dir())
            || !fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
        {
            return Err(UNAVAILABLE);
        }
        let bytes = fs::read(file).map_err(|_| UNAVAILABLE)?;
        let grant: Grant = serde_json::from_slice(&bytes).map_err(|_| UNAVAILABLE)?;
        if grant.id == id { Ok(grant) } else { Err(UNAVAILABLE) }
    }

    pub fn check_open(
        &self,
        id: &str,
        call: impl FnOnce(&str, &str, Value) -> Result<Value, &'static str>,
    ) -> Result<(), &'static str> {
        let grant = self.read(id)?;
        let view = call(
            &grant.workspace,
            "dashboards.desktop_page",
            json!({ "target": grant.input(), "render": false }),
        )?;
        if view["scope"].as_str() != Some(&grant.scope) {
            return Err(UNAVAILABLE);
        }
        Ok(())
    }

    pub fn read_in(
        &self,
        id: &str,
        ws: Option<&str>,
        target: Option<&Target>,
    ) -> Result<Grant, &'static str> {
        let grant = self.read(id)?;
        if grant.matches(ws, target) { Ok(grant) } else { Err(UNAVAILABLE) }
    }

    pub fn save(&self, grant: &Grant) -> Result<(), &'static str> {
        let path = self.file(&grant.id)?;
        let temp = path.with_extension(format!("{}.new", std::process::id()));
        fs::create_dir_all(&self.0).map_err(|_| FAILED)?;
        if !fs::symlink_metadata(&self.0).is_ok_and(|m| m.is_dir()) {
            return Err(FAILED);
        }
        let mut file = File::create_new(&temp).map_err(|_| FAILED)?;
        let out = (|| -> io::Result<()> {
            file.write_all(&serde_json::to_vec(grant)?)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, &path)
        })();
        let _ = fs::remove_file(temp);
        out.map_err(|_| FAILED)
    }

    fn entries(&self, ws: Option<&str>, target: Option<&Target>) -> Result<Vec<Grant>, &'static str> {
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

    pub fn remember_owner(&self, grant: &mut Grant, account: &str, current: bool) {
        if current && grant.needs_owner() {
            grant.owner = Some(account.to_owned());
            if self.save(grant).is_err() {
                grant.owner = None;
            }
        }
    }

    pub fn list(
        &self,
        ws: Option<&str>,
        target: Option<&Target>,
        mut check: impl FnMut(&str, &[Grant]) -> Result<LauncherAccess, &'static str>,
    ) -> Result<Vec<(Grant, bool)>, &'static str> {
        let mut grants = self.entries(ws, target)?;
        grants.sort_by(|a, b| (&a.workspace, &a.title, &a.id).cmp(&(&b.workspace, &b.title, &b.id)));
        let mut copies = Vec::new();
        let mut account = None;
        for grants in grants.chunk_by_mut(|a, b| a.workspace == b.workspace) {
            let access = check(&grants[0].workspace, grants)?;
            if account.replace(access.account.clone()).is_some_and(|past| past != access.account) {
                return Err(UNAVAILABLE);
            }
            for (grant, current) in grants.iter_mut().zip(access.current) {
                if grant.manageable(&access.account, current) {
                    self.remember_owner(grant, &access.account, current);
                    let current = current && target.is_none_or(|t| t.version == grant.target.version);
                    copies.push((grant.clone(), current));
                }
            }
        }
        Ok(copies)
    }

    pub fn revoke(
        &self,
        grant: &Grant,
        account: &str,
        current: bool,
        platform: Platform,
        folder: &Path,
        fallback_exe: Option<&Path>,
    ) -> Result<bool, &'static str> {
        if !grant.manageable(account, current) {
            return Err(UNAVAILABLE);
        }
        fs::remove_file(self.file(&grant.id)?).map_err(|_| FAILED)?;
        Ok(platform.remove(folder, &grant.id, &grant.title, grant.shortcut.as_ref(), fallback_exe).is_ok())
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
            revision: None,
            ask_epoch: None,
            owner: None,
            shortcut: None,
        };
        (root, registry, grant)
    }

    #[test]
    fn opening_requires_this_devices_copy_and_its_current_account_and_page_scope() {
        let (root, registry, grant) = fixture("open");
        let absent = |_: &str, _: &str, _: Value| panic!("no call for an absent installation");
        assert!(registry.check_open(&grant.id, absent).is_err());
        registry.save(&grant).unwrap();
        assert!(Registry(root.join("other-device")).check_open(&grant.id, absent).is_err());
        registry
            .check_open(&grant.id, |ws, op, input| {
                assert_eq!(ws, grant.workspace);
                assert_eq!(op, "dashboards.desktop_page");
                assert_eq!(input, json!({"target": grant.input(), "render": false}));
                Ok(json!({"scope": grant.scope}))
            })
            .unwrap();
        assert!(registry.check_open(&grant.id, |_, _, _| Err(UNAVAILABLE)).is_err());
        assert!(registry.check_open(&grant.id, |_, _, _| Ok(json!({"scope": "other"}))).is_err());
        fs::remove_file(registry.file(&grant.id).unwrap()).unwrap();
        assert!(registry.check_open(&grant.id, absent).is_err());
        fs::remove_dir_all(root).unwrap();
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
        assert!(registry.revoke(&first, "first-account", true, Platform::Linux, &root, None).unwrap());
        assert!(registry.read(&first.id).is_err());
        assert!(registry.read("../desktop-pages").is_err());
        assert_eq!(registry.entries(Some(&first.workspace), Some(&first.target)).unwrap().len(), 1);
        let remaining = registry.read(&second.id).unwrap();
        assert!(!remaining.approved.contains(&Ability::Ask));
        assert!(remaining.approved.contains(&Ability::Notify));
        assert!(registry.read_in(&remaining.id, Some("other-workspace"), None).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn device_list_and_revocation_cover_archived_workspaces_without_crossing_accounts_or_profiles() {
        let (root, registry, mut first) = fixture("accounts");
        let folder = root.join("shortcuts");
        let platform = Platform::Linux;
        let exe = root.join("Chausar");
        first.workspace = "archived-workspace".into();
        let mut second = first.clone();
        second.id = "pageapp_22222222222222222222222222222222".into();
        second.scope = "second-account:second-logins-page".into();
        let mut active = first.clone();
        active.id = "pageapp_33333333333333333333333333333333".into();
        active.workspace = "active-workspace".into();
        let mut other_profile = first.clone();
        other_profile.id = "pageapp_44444444444444444444444444444444".into();
        let other_registry = Registry(root.join("another-profile").join("desktop-pages"));
        for (registry, grant) in [
            (&registry, &mut first),
            (&registry, &mut second),
            (&registry, &mut active),
            (&other_registry, &mut other_profile),
        ] {
            grant.shortcut = Some(platform.write(&folder, &exe, &grant.id, &grant.title).unwrap());
            registry.save(grant).unwrap();
        }

        let list = |ws: &str, grants: &[Grant]| {
            Ok(LauncherAccess {
                account: "first-account".into(),
                current: vec![ws == "active-workspace"; grants.len()],
            })
        };
        assert_eq!(registry.list(Some(&active.workspace), None, list).unwrap().len(), 1);
        let visible = registry.list(None, None, list).unwrap();
        assert_eq!(
            visible.iter().map(|(g, current)| (g.id.as_str(), *current)).collect::<Vec<_>>(),
            [(&*active.id, true), (&*first.id, false)]
        );
        assert!(registry.read_in(&other_profile.id, None, None).is_err());
        assert!(registry.revoke(&second, "first-account", false, platform, &folder, None).is_err());
        let grant = registry.read_in(&first.id, None, None).unwrap();
        assert!(registry.revoke(&grant, "first-account", false, platform, &folder, None).unwrap());
        assert!(registry.read(&first.id).is_err());
        assert!(!folder.join(format!("dev.chausar.{}.desktop", first.id)).exists());
        for (registry, grant) in
            [(&registry, &second), (&registry, &active), (&other_registry, &other_profile)]
        {
            assert!(registry.read(&grant.id).is_ok());
            assert!(folder.join(format!("dev.chausar.{}.desktop", grant.id)).is_file());
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn legacy_scope_stays_unchanged_and_only_a_proven_account_can_revoke_an_obsolete_copy() {
        let (root, registry, mut grant) = fixture("legacy");
        grant.scope = "page-version-one".into();
        let folder = root.join("shortcuts");
        let exe = root.join("Chausar");
        let platform = Platform::Linux;
        platform.write(&folder, &exe, &grant.id, &grant.title).unwrap();
        grant.approved.insert(Ability::Ask);
        registry.save(&grant).unwrap();

        let list = |account: &str, current| {
            registry
                .list(None, None, |_, _| {
                    Ok(LauncherAccess { account: account.into(), current: vec![current] })
                })
                .unwrap()
        };
        assert!(list("second-account", false).is_empty());
        assert!(list("first-account", false).is_empty());
        assert!(registry.revoke(&grant, "first-account", false, platform, &folder, Some(&exe)).is_err());
        let wrong_page = Target { page: "sibling".into(), ..grant.target.clone() };
        assert!(registry.read_in(&grant.id, Some(&grant.workspace), Some(&wrong_page)).is_err());

        let visible = list("first-account", true);
        assert!(visible[0].1);
        let saved = registry.read(&grant.id).unwrap();
        assert_eq!(saved.owner.as_deref(), Some("first-account"));
        assert_eq!(saved.scope, grant.scope);
        assert!(saved.approved.contains(&Ability::Ask));
        assert!(list("second-account", false).is_empty());
        assert!(!list("first-account", false)[0].1);
        assert!(registry.revoke(&saved, "second-account", false, platform, &folder, Some(&exe)).is_err());
        assert!(registry.revoke(&saved, "first-account", false, platform, &folder, Some(&exe)).unwrap());
        assert!(registry.read(&grant.id).is_err());
        assert!(!folder.join(format!("dev.chausar.{}.desktop", grant.id)).exists());
        fs::remove_dir_all(root).unwrap();
    }

    // Exercise the actual Mac entry point and argument quoting without registering
    // an application with Launch Services or starting the owner's desktop instance.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_launcher_selects_only_its_own_copy_and_cannot_reopen_after_removal() {
        use super::super::launcher::{launched, name};
        use std::process::Command;

        let (root, registry, mut first) = fixture("native-launch");
        let folder = root.join("Local Applications");
        let receiver = root.join("Owner's Chausar");
        std::os::unix::fs::symlink("/bin/echo", &receiver).unwrap();
        first.title = "डिलीवरी & orders".into();
        let mut second = first.clone();
        second.id = "pageapp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into();
        for grant in [&mut first, &mut second] {
            grant.shortcut = Some(Platform::Mac.write(&folder, &receiver, &grant.id, &grant.title).unwrap());
            registry.save(grant).unwrap();
        }
        let contents = |g: &Grant| folder.join(format!("{}.app/Contents", name(&g.title, &g.id)));
        let launch = |g: &Grant| {
            let meta = Command::new("/usr/bin/plutil")
                .args(["-extract", "CFBundleExecutable", "raw", "-o", "-"])
                .arg(contents(g).join("Info.plist"))
                .output()
                .unwrap();
            assert!(meta.status.success());
            let entry = String::from_utf8(meta.stdout).unwrap();
            assert_eq!(entry.trim(), "launch");
            let result =
                Command::new(contents(g).join("MacOS").join(entry.trim())).env_clear().output().unwrap();
            assert!(result.status.success());
            let arg = String::from_utf8(result.stdout).unwrap();
            let selector = launched(["Chausar".to_owned(), arg.trim_end().to_owned()]).unwrap();
            assert_eq!(selector, g.id);
            registry
                .check_open(&selector, |ws, op, input| {
                    assert_eq!(ws, g.workspace);
                    assert_eq!(op, "dashboards.desktop_page");
                    assert_eq!(input, json!({"target":g.input(), "render":false}));
                    Ok(json!({"scope":g.scope}))
                })
                .unwrap();
            selector
        };
        let stale = launch(&first);
        let copy = registry.read(&stale).unwrap();
        assert!(registry.revoke(&copy, "other", true, Platform::Mac, &folder, None).is_err());
        assert_eq!(launch(&first), stale);
        assert!(registry.revoke(&copy, "first-account", true, Platform::Mac, &folder, None).unwrap());
        assert!(!contents(&first).exists());
        assert!(registry.check_open(&stale, |_, _, _| panic!("revoked copy reached the engine")).is_err());
        assert_eq!(launch(&second), second.id);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn revocation_deletes_the_grant_even_when_the_shortcut_was_edited() {
        let (root, registry, mut grant) = fixture("edited");
        let folder = root.join("shortcuts");
        let exe = root.join("Chausar");
        let platform = Platform::Linux;
        grant.approved.insert(Ability::Ask);
        grant.shortcut = Some(platform.write(&folder, &exe, &grant.id, &grant.title).unwrap());
        registry.save(&grant).unwrap();
        let file = folder.join(format!("dev.chausar.{}.desktop", grant.id));
        let edited = format!("{}Comment=Edited by the owner\n", fs::read_to_string(&file).unwrap());
        fs::write(&file, &edited).unwrap();
        assert!(!registry.revoke(&grant, "first-account", false, platform, &folder, None).unwrap());
        assert_eq!(fs::read_to_string(file).unwrap(), edited);
        assert!(registry.read(&grant.id).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
