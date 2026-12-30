//! Only the focused installed desk reports the device preference. The two-byte
//! mirror also works before the webview or the local engine can start.
pub mod decision;
pub mod menu;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::MessageDialogButtons;

pub struct Locale {
    path: PathBuf,
    hindi: AtomicBool,
}

impl Locale {
    pub fn load(home: &Path) -> Self {
        let path = home.join("desktop-language-v1");
        let mut bytes = Vec::new();
        let hindi = fs::symlink_metadata(&path).is_ok_and(|m| m.is_file() && m.len() == 2)
            && fs::File::open(&path)
                .and_then(|file| file.take(3).read_to_end(&mut bytes))
                .is_ok_and(|_| bytes == b"hi");
        Self { path, hindi: AtomicBool::new(hindi) }
    }

    fn current(&self) -> bool {
        self.hindi.load(Ordering::Relaxed)
    }

    // Called on the main thread, in the same order as the menu changes.
    fn remember(&self, hindi: bool) -> io::Result<()> {
        if self.hindi.swap(hindi, Ordering::Relaxed) == hindi {
            return Ok(());
        }
        let temp = self.path.with_extension(format!("{}.new", std::process::id()));
        let mut file = fs::File::create_new(&temp)?;
        let result = file.write_all(if hindi { b"hi" } else { b"en" });
        drop(file);
        result.and_then(|()| fs::rename(&temp, &self.path)).inspect_err(|_| {
            let _ = fs::remove_file(temp);
        })
    }
}

pub fn hindi(app: &AppHandle) -> bool {
    app.state::<Locale>().current()
}

pub fn remember(app: &AppHandle, hindi: bool) {
    let locale = app.state::<Locale>();
    if locale.current() == hindi {
        return;
    }
    if locale.remember(hindi).is_err() {
        eprintln!("Chausar could not remember the desktop language.");
    }
    apply(app, hindi);
}

pub fn apply(app: &AppHandle, hindi: bool) {
    crate::tray::language(app, hindi);
    #[cfg(desktop)]
    crate::screen_key::desktop::language(app, hindi);
    #[cfg(any(target_os = "macos", windows))]
    app.state::<menu::Labels>().show(hindi);
    #[cfg(target_os = "macos")]
    {
        crate::activity::mac::language(app, hindi);
        crate::selection_reader::language(app, hindi);
    }
}

pub fn text(hindi: bool, en: &'static str, hi: &'static str) -> &'static str {
    if hindi { hi } else { en }
}

pub fn ok(hindi: bool) -> MessageDialogButtons {
    MessageDialogButtons::OkCustom(text(hindi, "OK", "ठीक है").into())
}

pub fn cancel(hindi: bool) -> &'static str {
    text(hindi, "Cancel", "रद्द करें")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relaunch_without_an_engine_uses_only_the_local_language_code() {
        let dir = std::env::temp_dir().join(format!("desktop-lang-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let first = Locale::load(&dir);
        assert!(!first.current());
        first.remember(true).unwrap();
        let next = Locale::load(&dir);
        assert!(next.current());
        assert_eq!(fs::read(&next.path).unwrap(), b"hi");
        assert!(!Locale::load(&dir.join("other")).current());
        next.remember(false).unwrap();
        assert!(!Locale::load(&dir).current());
        for invalid in ["hi-extra", "h", "", "fr"] {
            fs::write(&next.path, invalid).unwrap();
            assert!(!Locale::load(&dir).current());
        }
        fs::remove_dir_all(&dir).unwrap();
        let unavailable = Locale::load(&dir);
        assert!(unavailable.remember(true).is_err());
        assert!(unavailable.current());
    }
}
