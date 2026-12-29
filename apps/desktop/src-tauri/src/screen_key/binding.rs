use std::fs;
use std::path::Path;

#[cfg(target_os = "macos")]
const DEFAULT: &str = "alt+space";
#[cfg(not(target_os = "macos"))]
const DEFAULT: &str = "alt+q";
// A bare "on" opted into the original fixed key. An upgrade must never
// start intercepting a different key without an explicit change or reset.
#[cfg(target_os = "macos")]
const ORIGINAL: &str = "mod+alt+shift+s";
#[cfg(not(target_os = "macos"))]
const ORIGINAL: &str = "alt+q";
const PREF: &str = "screen-shortcut-v1";
#[cfg(target_os = "macos")]
const COMMAND: u32 = 1 << 8;
#[cfg(target_os = "macos")]
const SHIFT: u32 = 1 << 9;
#[cfg(target_os = "macos")]
const OPTION: u32 = 1 << 11;
#[cfg(target_os = "macos")]
const CONTROL: u32 = 1 << 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Binding {
    pub combo: String,
    pub enabled: bool,
}

impl Default for Binding {
    fn default() -> Self {
        Self { combo: DEFAULT.into(), enabled: false }
    }
}

impl Binding {
    pub fn accepts(&self, combo: &str) -> bool {
        self.enabled && self.combo == combo
    }

    pub fn load(dir: &Path) -> Self {
        let Ok(saved) = fs::read_to_string(dir.join(PREF)) else { return Self::default() };
        if saved == "on" {
            return Self { enabled: true, combo: ORIGINAL.into() };
        }
        match saved.split_once('\n') {
            Some((mode @ ("on" | "off"), combo)) if Combination::parse(combo).is_some() => {
                Self { combo: combo.into(), enabled: mode == "on" }
            }
            _ => Self::default(),
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let mode = if self.enabled { "on" } else { "off" };
        fs::create_dir_all(dir)?;
        let temp = dir.join("screen-shortcut-v1.new");
        fs::write(&temp, format!("{mode}\n{}", self.combo))?;
        fs::rename(temp, dir.join(PREF))
    }

    pub fn restore(
        &mut self,
        register: impl FnOnce(&str) -> bool,
        save: impl FnOnce(&Self) -> bool,
    ) -> Result<(), &'static str> {
        if self.enabled && !register(&self.combo) {
            // Keep the chosen keys, and clear the failed opt-in for the next launch.
            self.enabled = false;
            return Err(if save(self) { "conflict" } else { "save" });
        }
        Ok(())
    }

    pub fn change(
        &mut self,
        next: Self,
        register: impl FnOnce(&str) -> bool,
        mut release: impl FnMut(&str) -> bool,
        save: impl FnOnce(&Self) -> bool,
    ) -> Result<(), &'static str> {
        if *self == next {
            return Ok(());
        }
        let claim = next.enabled && (!self.enabled || self.combo != next.combo);
        if claim && !register(&next.combo) {
            return Err("conflict");
        }
        if !save(&next) {
            if claim && !release(&next.combo) {
                return Err("release");
            }
            return Err("save");
        }
        let previous = std::mem::replace(self, next);
        // A failed release can leave a key claimed by macOS. Only the committed
        // enabled combination may call the capture handler, even in that case.
        if previous.enabled && (!self.enabled || self.combo != previous.combo) && !release(&previous.combo) {
            return Err("release");
        }
        Ok(())
    }
}

pub(super) struct Combination {
    pub accelerator: String,
    #[cfg(target_os = "macos")]
    pub key_code: u32,
    #[cfg(target_os = "macos")]
    pub modifiers: u32,
}

impl Combination {
    #[cfg(not(target_os = "macos"))]
    pub fn parse(combo: &str) -> Option<Self> {
        // Ctrl+Alt can produce text via AltGr. Keep Ctrl alone for editing.
        let (prefix, key) = combo.rsplit_once('+').unwrap_or(("", combo));
        let native = match prefix {
            "" => "",
            "mod" => "Ctrl+",
            "shift" => "Shift+",
            "mod+shift" => "Ctrl+Shift+",
            "alt" => "Alt+",
            "alt+shift" => "Alt+Shift+",
            _ => return None,
        };
        let function = key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=20).contains(&n) && key == format!("f{n}"));
        let letter =
            matches!(prefix, "alt" | "alt+shift" | "mod+shift") && matches!(key.as_bytes(), [b'a'..=b'z']);
        if (!function && !letter)
            || combo.starts_with('+')
            || matches!(
                combo,
                "alt+f4"
                    | "alt+shift+s"
                    | "mod+shift+c"
                    | "mod+shift+g"
                    | "mod+shift+q"
                    | "mod+shift+r"
                    | "mod+shift+t"
                    | "mod+shift+v"
                    | "mod+shift+w"
                    | "mod+shift+z"
            )
        {
            return None;
        }
        Some(Self { accelerator: format!("{native}{key}") })
    }

    #[cfg(target_os = "macos")]
    pub fn parse(combo: &str) -> Option<Self> {
        // The renderer records one base key and canonical modifiers. Keep the native
        // input narrow, including when reading an old or hand-edited preference.
        let mut key = combo;
        let mut modifiers = 0;
        let mut accelerator = String::new();
        for (prefix, native, mask) in [
            ("mod+", "Cmd+", COMMAND),
            ("ctrl+", "Ctrl+", CONTROL),
            ("alt+", "Alt+", OPTION),
            ("shift+", "Shift+", SHIFT),
        ] {
            if let Some(rest) = key.strip_prefix(prefix) {
                modifiers |= mask;
                accelerator.push_str(native);
                key = rest;
            }
        }
        let zoom = matches!(key, "=" | "-" | "0") && (modifiers & !SHIFT) == COMMAND;
        let switch_computer = matches!(key.as_bytes(), [b'1'..=b'9']) && modifiers == (COMMAND | CONTROL);
        if zoom
            || switch_computer
            || matches!(
                combo,
                "mod+space"
                    | "ctrl+space"
                    | "mod+ctrl+space"
                    | "mod+shift+space"
                    | "mod+q"
                    | "mod+,"
                    | "mod+."
                    | "mod+ctrl+alt+."
                    | "mod+alt+shift+r"
            )
        {
            return None;
        }
        let key_code = if let Some(number) = key.strip_prefix('f').filter(|value| !value.is_empty()) {
            let number = number.parse::<usize>().ok()?;
            if key != format!("f{number}") {
                return None;
            }
            // macOS virtual key codes for F1 through F20, in order.
            *[122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90]
                .get(number.checked_sub(1)?)?
        } else {
            let cmd = modifiers & COMMAND != 0;
            let ctrl = modifiers & CONTROL != 0;
            let alt = modifiers & OPTION != 0;
            if key == "space" && (cmd || ctrl || alt) {
                49
            } else if cmd || (ctrl && alt) {
                match key.as_bytes() {
                    [letter @ b'a'..=b'z'] => [
                        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13,
                        7, 16, 6,
                    ][(letter - b'a') as usize],
                    [digit @ b'0'..=b'9'] => {
                        [29, 18, 19, 20, 21, 23, 22, 26, 28, 25][(digit - b'0') as usize]
                    }
                    [punctuation] => {
                        let index = b"=-][';\\,/.`".iter().position(|symbol| symbol == punctuation)?;
                        [24, 27, 30, 33, 39, 41, 42, 43, 44, 47, 50][index]
                    }
                    _ => return None,
                }
            } else {
                // Option produces text and Control alone is used by macOS editors.
                return None;
            }
        };
        accelerator.push_str(key);
        Some(Self { accelerator, key_code, modifiers })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    #[cfg(not(target_os = "macos"))]
    fn physical_keys_on_windows_and_x11_keep_dock_stop_and_editing_available() {
        assert_eq!(Combination::parse(DEFAULT).unwrap().accelerator, "Alt+q");
        assert_eq!(Combination::parse("mod+shift+j").unwrap().accelerator, "Ctrl+Shift+j");
        for combo in [
            "q",
            "+f3",
            "ctrl+q",
            "alt+f4",
            "alt+shift+s",
            "mod+shift+space",
            "mod+alt+j",
            "mod+c",
            "alt+q\n",
            "f01",
            "f21",
        ] {
            assert!(Combination::parse(combo).is_none(), "{combo}");
        }
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn canonical_keys_map_to_the_same_accelerator_and_mac_key() {
        let key = Combination::parse(DEFAULT).unwrap();
        assert_eq!(key.accelerator, "Alt+space");
        assert_eq!((key.key_code, key.modifiers), (49, OPTION));
        let original = Combination::parse(ORIGINAL).unwrap();
        assert_eq!(original.accelerator, "Cmd+Alt+Shift+s");
        assert_eq!((original.key_code, original.modifiers), (1, COMMAND | OPTION | SHIFT));
        assert_eq!(Combination::parse("f20").unwrap().key_code, 90);
        assert_eq!(Combination::parse("mod+shift+/").unwrap().key_code, 44);
        for combo in [
            "s",
            "alt+shift+a",
            "ctrl+a",
            "mod+space",
            "shift+space",
            "mod+mod+s",
            "f21",
            "f01",
            "mod+enter",
            "MOD+S",
            "mod+a\n",
        ] {
            assert!(Combination::parse(combo).is_none(), "{combo}");
        }
    }

    #[test]
    fn a_conflict_or_failed_save_keeps_the_previous_key() {
        let previous = Binding { combo: DEFAULT.into(), enabled: true };
        let next = Binding { combo: "mod+alt+j".into(), enabled: true };
        let mut active = previous.clone();
        let mut calls = vec![];
        assert_eq!(active.change(next.clone(), |_| false, |_| panic!(), |_| panic!()), Err("conflict"));
        assert_eq!(active, previous);
        assert_eq!(
            active.change(
                next.clone(),
                |_| true,
                |key| {
                    calls.push(key.to_owned());
                    true
                },
                |_| false
            ),
            Err("save")
        );
        assert_eq!(active, previous);
        assert_eq!(calls.as_slice(), std::slice::from_ref(&next.combo));

        let calls = RefCell::new(Vec::new());
        assert_eq!(
            active.change(
                next.clone(),
                |_| {
                    calls.borrow_mut().push("register");
                    true
                },
                |key| {
                    assert_eq!(key, previous.combo);
                    calls.borrow_mut().push("release");
                    true
                },
                |value| {
                    assert_eq!(*value, next);
                    calls.borrow_mut().push("save");
                    true
                }
            ),
            Ok(())
        );
        assert_eq!(calls.into_inner(), ["register", "save", "release"]);
        assert_eq!(active, next);
    }

    #[test]
    fn the_opt_in_and_selected_keys_survive_restart_independently() {
        let dir = std::env::temp_dir().join(format!("chausar-screen-shortcut-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let mut fresh = Binding::load(&dir);
        assert_eq!(fresh, Binding { enabled: false, combo: DEFAULT.into() });
        fresh.restore(|_| panic!("must opt in first"), |_| panic!()).unwrap();
        fs::write(dir.join(PREF), "on").unwrap();
        let mut active = Binding::load(&dir);
        active.restore(|key| key == ORIGINAL, |_| panic!()).unwrap();
        assert!(active.accepts(ORIGINAL));
        active.save(&dir).unwrap();
        assert_eq!(Binding::load(&dir), active);

        let disabled = Binding { enabled: false, ..active.clone() };
        assert_eq!(
            active.change(disabled, |_| panic!(), |_| false, |value| value.save(&dir).is_ok()),
            Err("release")
        );
        assert!(!active.accepts(ORIGINAL));
        let custom = Binding { combo: "mod+shift+j".into(), enabled: false };
        active.change(custom.clone(), |_| panic!(), |_| panic!(), |value| value.save(&dir).is_ok()).unwrap();
        let mut restored = Binding::load(&dir);
        assert_eq!(restored, custom);
        restored.restore(|_| panic!("disabled binding must not register"), |_| panic!()).unwrap();

        let enabled = Binding { enabled: true, ..custom };
        active
            .change(
                enabled.clone(),
                |key| key == "mod+shift+j",
                |_| panic!(),
                |value| value.save(&dir).is_ok(),
            )
            .unwrap();
        let mut restored = Binding::load(&dir);
        assert_eq!(restored, enabled);
        restored.restore(|key| key == "mod+shift+j", |_| panic!()).unwrap();
        assert!(restored.accepts("mod+shift+j"));
        assert!(!restored.accepts(DEFAULT));
        assert_eq!(restored.restore(|_| false, |value| value.save(&dir).is_ok()), Err("conflict"));
        assert_eq!(Binding::load(&dir), Binding { enabled: false, ..enabled });
        fs::write(dir.join(PREF), "on\nmod+a\n").unwrap();
        assert_eq!(Binding::load(&dir), Binding::default());
        fs::remove_dir_all(dir).unwrap();
    }
}
