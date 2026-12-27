//! The engine owner's language choice, applied before Chrome opens its managed profile.
use chausar_kernel::{Error, Kernel, Result, base::setting};
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::{ErrorKind, Write};
use std::path::Path;
use tokio::process::Command;

#[derive(Clone, Copy)]
pub(crate) enum Language {
    System,
    English,
    Hindi,
}

pub(crate) fn chosen(k: &Kernel) -> Result<Option<Language>> {
    Ok(match k.db().read(|db| setting(db, "browser.language"))?.as_ref().and_then(Value::as_str) {
        Some("system") => Some(Language::System),
        Some("en") => Some(Language::English),
        Some("hi") => Some(Language::Hindi),
        _ => None,
    })
}

impl Language {
    /// Whether Chrome can start with a positional page argument.
    pub(crate) fn prepare(self, cmd: &mut Command, profile: &Path) -> Result<bool> {
        let (locale, languages) = match self {
            Self::System => {
                preferences(profile, None)?;
                return Ok(true);
            }
            Self::English => ("en-US", "en-US,en"),
            Self::Hindi => ("hi", "hi,en-US,en"),
        };
        preferences(profile, Some(languages))?;
        if cfg!(target_os = "macos") {
            // Chrome takes its UI language from macOS. Set it for this process only.
            // Suppress startup pages so Chrome doesn't treat the AppleLanguages value as a URL.
            cmd.args(["--no-startup-window", "-AppleLanguages", &format!("({locale})")]);
            return Ok(false);
        }
        cmd.arg(format!("--lang={locale}"));
        #[cfg(target_os = "linux")]
        cmd.env("LANGUAGE", locale);
        Ok(true)
    }
}

fn preferences(profile: &Path, languages: Option<&str>) -> Result<()> {
    let dir = profile.join("Default");
    let path = dir.join("Preferences");
    let unexpected = || Error::internal("unexpected file in the managed Chrome profile");
    for path in [profile, &dir] {
        match path.symlink_metadata() {
            Ok(m) if m.is_dir() => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Ok(_) => return Err(unexpected()),
            Err(e) => return Err(e.into()),
        }
    }
    let mut prefs: Map<String, Value> = match path.symlink_metadata() {
        Ok(m) if m.is_file() => serde_json::from_reader(File::open(&path)?)?,
        Ok(_) => return Err(unexpected()),
        Err(e) if e.kind() == ErrorKind::NotFound && languages.is_none() => return Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Map::new(),
        Err(e) => return Err(e.into()),
    };
    // Chrome keeps both the effective and the selected languages. Removing these
    // overrides lets Chrome derive them from its normal defaults again.
    let keys = ["accept_languages", "selected_languages"];
    if let Some(languages) = languages {
        let intl = prefs.entry("intl").or_insert_with(|| Value::Object(Map::new()));
        let intl = intl.as_object_mut().ok_or_else(unexpected)?;
        if keys.iter().all(|key| intl.get(*key).and_then(Value::as_str) == Some(languages)) {
            return Ok(());
        }
        for key in keys {
            intl.insert(key.into(), Value::String(languages.into()));
        }
    } else if let Some(intl) = prefs.get_mut("intl").and_then(Value::as_object_mut) {
        let mut changed = false;
        for key in keys {
            changed |= intl.remove(key).is_some();
        }
        if !changed {
            return Ok(());
        }
    } else {
        return Ok(());
    }
    fs::create_dir_all(&dir)?;
    let temp = dir.join(format!(".language-{}", uuid::Uuid::new_v4().simple()));
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temp)?;
    let result = (|| {
        file.write_all(&serde_json::to_vec(&prefs)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
