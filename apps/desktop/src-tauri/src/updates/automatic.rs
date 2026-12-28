use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

pub(super) const START_DELAY: Duration = Duration::from_secs(30);
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
static FILE: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize, PartialEq, Eq)]
struct Channel {
    endpoint: String,
    public_key: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    on: bool,
    #[serde(default)]
    download: bool,
    revision: u64,
    channel: Option<Channel>,
    last_attempt: Option<u64>,
}

#[derive(Debug, Serialize)]
pub(super) struct Consent {
    pub on: bool,
    pub download: bool,
    pub revision: u64,
}

#[derive(Deserialize)]
pub struct Change {
    on: bool,
    #[serde(default)]
    download: bool,
    revision: u64,
}

impl Preferences {
    fn allows(&self, channel: &Channel, revision: u64) -> bool {
        self.on && self.channel.as_ref() == Some(channel) && self.revision == revision
    }

    fn change(&mut self, channel: Channel, change: Change) -> Result<(), &'static str> {
        if self.revision != change.revision {
            return Err("preference_changed");
        }
        let same_channel = self.channel.as_ref() == Some(&channel);
        // Check-only consent from an older client cannot authorise a download.
        let download = change.on && change.download;
        if same_channel && self.on == change.on && self.download == download {
            return Ok(());
        }
        let revision = self.revision.checked_add(1).ok_or("settings")?;
        if !same_channel {
            self.channel = Some(channel);
            self.last_attempt = None;
        }
        self.on = change.on;
        self.download = download;
        self.revision = revision;
        Ok(())
    }

    // Also record failed requests. After a clock rollback, pace from the new clock.
    fn reserve(&mut self, now: u64) -> bool {
        if self.last_attempt.is_some_and(|last| now >= last && now - last < INTERVAL.as_secs()) {
            return false;
        }
        self.last_attempt.replace(now).is_none_or(|last| now >= last)
    }
}

pub(super) struct Local {
    _lock: MutexGuard<'static, ()>,
    channel: Channel,
    path: PathBuf,
    prefs: Preferences,
}

impl Local {
    pub fn open(app: &AppHandle, config: &Value) -> Result<Self, &'static str> {
        let _lock = FILE.lock().map_err(|_| "settings")?;
        let channel = Channel {
            endpoint: config["endpoints"][0].as_str().ok_or("disabled")?.into(),
            public_key: config["pubkey"].as_str().ok_or("disabled")?.into(),
        };
        let path = app.path().app_config_dir().map_err(|_| "settings")?.join("desktop-updates-v1.json");
        let prefs = read(&path)?;
        Ok(Self { _lock, channel, path, prefs })
    }

    pub fn consent(&self) -> Consent {
        let revision = self.prefs.revision;
        let on = self.allows(revision);
        Consent { on, download: on && self.prefs.download, revision }
    }

    pub fn allows(&self, revision: u64) -> bool {
        self.prefs.allows(&self.channel, revision)
    }

    pub fn change(mut self, change: Change) -> Result<u64, &'static str> {
        self.prefs.change(self.channel, change)?;
        save(&self.path, &self.prefs)?;
        Ok(self.prefs.revision)
    }

    pub fn reserve(&mut self, revision: u64) -> Result<bool, &'static str> {
        if !self.allows(revision) {
            return Ok(false);
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_| "settings")?.as_secs();
        let previous = self.prefs.last_attempt;
        let due = self.prefs.reserve(now);
        if self.prefs.last_attempt != previous {
            save(&self.path, &self.prefs)?;
        }
        Ok(due)
    }
}

fn read(path: &Path) -> Result<Preferences, &'static str> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "settings"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Preferences::default()),
        Err(_) => Err("settings"),
    }
}

fn save(path: &Path, prefs: &Preferences) -> Result<(), &'static str> {
    fs::create_dir_all(path.parent().ok_or("settings")?).map_err(|_| "settings")?;
    let tmp = path.with_extension("new");
    fs::write(&tmp, serde_json::to_vec(prefs).map_err(|_| "settings")?).map_err(|_| "settings")?;
    fs::rename(tmp, path).map_err(|_| "settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel(endpoint: &str) -> Channel {
        Channel { endpoint: endpoint.into(), public_key: "fixture".into() }
    }

    #[test]
    fn consent_is_explicit_and_bound_to_the_current_channel_and_revision() {
        let mut prefs = Preferences::default();
        assert!(!prefs.allows(&channel("stable"), 0));
        prefs.change(channel("stable"), Change { download: false, on: true, revision: 0 }).unwrap();
        assert!(prefs.allows(&channel("stable"), 1));
        prefs.change(channel("stable"), Change { download: false, on: true, revision: 1 }).unwrap();
        assert!(prefs.allows(&channel("stable"), 1));
        assert!(!prefs.allows(&channel("beta"), 1));
        prefs.change(channel("stable"), Change { download: false, on: false, revision: 1 }).unwrap();
        assert_eq!(
            prefs.change(channel("stable"), Change { download: false, on: true, revision: 1 }),
            Err("preference_changed")
        );
        assert!(!prefs.allows(&channel("stable"), 2));
        prefs.change(channel("stable"), Change { download: false, on: true, revision: 2 }).unwrap();
        assert!(!prefs.allows(&channel("stable"), 1));
        assert!(prefs.allows(&channel("stable"), 3));
    }

    #[test]
    fn legacy_checks_never_imply_a_download_and_switching_off_clears_both() {
        let mut prefs: Preferences = serde_json::from_str(
            r#"{"on":true,"channel":{"endpoint":"stable","public_key":"key"},"revision":7,"last_attempt":2}"#,
        )
        .unwrap();
        assert!(!prefs.download);
        let signed = || Channel { endpoint: "stable".into(), public_key: "key".into() };
        let download = |revision| Change { on: true, download: true, revision };
        prefs.change(signed(), download(7)).unwrap();
        assert!(prefs.download && prefs.allows(&signed(), 8));
        assert!(!prefs.allows(&channel("other"), 8));
        assert!(!prefs.reserve(3));
        prefs.change(signed(), Change { on: false, download: true, revision: 8 }).unwrap();
        assert!(!prefs.on && !prefs.download);
        assert_eq!(prefs.change(signed(), download(8)), Err("preference_changed"));
        prefs.change(signed(), serde_json::from_str(r#"{"on":true,"revision":9}"#).unwrap()).unwrap();
        assert!(prefs.on && !prefs.download);
    }

    #[test]
    fn pacing_survives_relaunch_and_consent_changes() {
        let mut prefs = Preferences::default();
        prefs.change(channel("stable"), Change { download: false, on: true, revision: 0 }).unwrap();
        assert!(prefs.reserve(10));
        let mut next: Preferences = serde_json::from_slice(&serde_json::to_vec(&prefs).unwrap()).unwrap();
        next.change(channel("stable"), Change { download: false, on: false, revision: 1 }).unwrap();
        next.change(channel("stable"), Change { download: false, on: true, revision: 2 }).unwrap();
        assert!(!next.reserve(10));
        assert!(!next.reserve(10 + INTERVAL.as_secs() - 1));
        assert!(next.reserve(10 + INTERVAL.as_secs()));
        assert!(!next.reserve(20)); // Clock rollback rebases the cooldown without a check.
        assert!(!next.reserve(21));
        assert!(next.reserve(20 + INTERVAL.as_secs()));
    }
}
