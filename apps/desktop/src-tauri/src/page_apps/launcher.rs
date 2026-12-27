//! OS launchers pass a selector to Chausar. The registry and native window decide what it opens.
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const ARG: &str = "--chausar-page-app=";

pub fn valid_id(id: &str) -> bool {
    id.strip_prefix("pageapp_").is_some_and(|id| {
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    })
}

pub fn launched(args: impl IntoIterator<Item = String>) -> Option<String> {
    let mut args = args.into_iter().skip(1).filter_map(|a| a.strip_prefix(ARG).map(str::to_owned));
    let id = args.next()?;
    (valid_id(&id) && args.next().is_none()).then_some(id)
}

fn invalid() -> io::Error {
    io::ErrorKind::InvalidInput.into()
}

pub(super) fn name(title: &str, id: &str) -> String {
    let title: String =
        title.chars().filter(|c| !c.is_control() && !"/\\:\"*?<>|".contains(*c)).take(45).collect();
    let name = title.trim_matches(|c: char| c.is_whitespace() || c == '.');
    format!("{} - {}", if name.is_empty() { "Chausar" } else { name }, &id[id.len() - 12..])
}

#[derive(Clone, Copy, Debug)]
pub enum Platform {
    Mac,
    Windows,
    Linux,
}

impl Platform {
    pub fn here() -> Option<Self> {
        match std::env::consts::OS {
            "macos" => Some(Self::Mac),
            "windows" => Some(Self::Windows),
            "linux" => Some(Self::Linux),
            _ => None,
        }
    }

    pub fn folder(self) -> Option<PathBuf> {
        let home = std::env::home_dir()?;
        Some(match self {
            Self::Mac => home.join("Applications/Chausar Pages"),
            Self::Windows => PathBuf::from(std::env::var_os("APPDATA")?)
                .join("Microsoft/Windows/Start Menu/Programs/Chausar Pages"),
            Self::Linux => std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute())
                .unwrap_or_else(|| home.join(".local/share"))
                .join("applications"),
        })
    }

    fn file(self, dir: &Path, id: &str, title: &str) -> PathBuf {
        dir.join(match self {
            Self::Mac => format!("{}.app", name(title, id)),
            Self::Windows => format!("Chausar - {}.lnk", name(title, id)),
            Self::Linux => format!("dev.chausar.{id}.desktop"),
        })
    }

    pub fn write(self, dir: &Path, exe: &Path, id: &str, title: &str) -> io::Result<()> {
        if !valid_id(id) || !exe.is_absolute() || !dir.is_absolute() {
            return Err(invalid());
        }
        let exe_text = exe.to_str().filter(|s| !s.chars().any(char::is_control)).ok_or_else(invalid)?;
        let arg = format!("{ARG}{id}");
        fs::create_dir_all(dir)?;
        let destination = self.file(dir, id, title);
        match self {
            Self::Mac => mac_bundle(&destination, exe_text, &arg, id, &name(title, id)),
            Self::Linux => {
                let entry = desktop_entry(exe_text, &arg, &name(title, id))?;
                let mut file = fs::File::create_new(&destination)?;
                let result = file.write_all(entry.as_bytes()).and_then(|_| file.sync_all());
                if result.is_err() {
                    drop(file);
                    let _ = fs::remove_file(destination);
                }
                result
            }
            Self::Windows => windows_shortcut(&destination, exe, &arg),
        }
    }

    pub fn remove(self, dir: &Path, id: &str, title: &str) -> io::Result<()> {
        if !valid_id(id) || !dir.is_absolute() {
            return Err(invalid());
        }
        let file = self.file(dir, id, title);
        let removed = match self {
            Self::Mac => fs::remove_dir_all(file),
            _ => fs::remove_file(file),
        };
        match removed {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }
}

fn shell_arg(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn mac_bundle(destination: &Path, exe: &str, arg: &str, id: &str, title: &str) -> io::Result<()> {
    fs::create_dir(destination)?;
    let result = (|| {
        let directory = destination.join("Contents/MacOS");
        fs::create_dir_all(&directory)?;
        let script = directory.join("launch");
        fs::write(&script, format!("#!/bin/sh\nexec {} {}\n", shell_arg(exe), shell_arg(arg)))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
        }
        let bundle_id = id.replace('_', "-");
        fs::write(
            destination.join("Contents/Info.plist"),
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleExecutable</key><string>launch</string>
<key>CFBundleIdentifier</key><string>dev.chausar.{bundle_id}</string>
<key>CFBundleName</key><string>{}</string>
<key>CFBundleVersion</key><string>1</string>
<key>LSUIElement</key><true/>
</dict></plist>
"#,
                xml(title),
            ),
        )
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    result
}

fn desktop_entry(exe: &str, arg: &str, title: &str) -> io::Result<String> {
    // Desktop entries unescape values before tokenizing Exec. Percent starts a
    // field code even in a quoted argument; reject it rather than rely on undefined behavior.
    if exe.contains('%') {
        return Err(invalid());
    }
    let mut quoted = String::new();
    for c in exe.chars() {
        match c {
            '\\' => quoted.push_str("\\\\\\\\"),
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            _ => quoted.push(c),
        }
    }
    let title: String = title.chars().filter(|c| !c.is_control()).collect();
    let title = title.replace('\\', "\\\\");
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec=\"{quoted}\" {arg}\nTerminal=false\n",
        title.trim()
    ))
}

#[cfg(windows)]
fn windows_shortcut(path: &Path, exe: &Path, arg: &str) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    if path.exists() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or_else(invalid)?);
    let status = std::process::Command::new(system.join("System32/WindowsPowerShell/v1.0/powershell.exe"))
        .creation_flags(0x0800_0000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            concat!(
                "$ErrorActionPreference='Stop'; ",
                "$link=(New-Object -ComObject WScript.Shell).CreateShortcut($env:CHAUSAR_PAGE_LINK); ",
                "$link.TargetPath=$env:CHAUSAR_PAGE_EXE; $link.Arguments=$env:CHAUSAR_PAGE_ARG; $link.Save()"
            ),
        ])
        .env("CHAUSAR_PAGE_LINK", path)
        .env("CHAUSAR_PAGE_EXE", exe)
        .env("CHAUSAR_PAGE_ARG", arg)
        .status()?;
    if status.success() && path.is_file() { Ok(()) } else { Err(io::Error::other("shortcut")) }
}

#[cfg(not(windows))]
fn windows_shortcut(_: &Path, _: &Path, _: &str) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "pageapp_0123456789abcdef0123456789abcdef";

    #[test]
    fn treats_only_a_single_canonical_argument_as_a_selector() {
        let entry = format!("{ARG}{ID}");
        assert_eq!(launched(["app".into(), entry.clone()]), Some(ID.into()));
        for args in [
            vec![entry.clone()],
            vec!["app".into(), entry.clone(), entry],
            vec!["app".into(), format!("{ARG}../{ID}")],
            vec!["app".into(), format!("chausar://open/{ID}")],
            vec!["app".into(), format!("{ARG}{ID}?token=no")],
        ] {
            assert!(launched(args).is_none());
        }
    }

    #[test]
    fn shortcut_files_are_scoped_and_quote_names_and_executables() {
        let root = std::env::temp_dir().join(format!("chausar-page-fixtures-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let linux = root.join("linux");
        let mac = root.join("mac");
        let exe = Path::new("/Applications/User's `quoted` $Chausar/chausar");
        let title = "../Q\nExec=should-stay-a-name <&>";
        Platform::Linux.write(&linux, exe, ID, title).unwrap();
        let entry = fs::read_to_string(Platform::Linux.file(&linux, ID, title)).unwrap();
        assert_eq!(entry.lines().filter(|s| s.starts_with("Exec=")).count(), 1);
        assert!(entry.lines().any(|s| s.ends_with(&format!("{ARG}{ID}"))));
        assert!(desktop_entry("/a/%u", "argument", title).is_err());
        Platform::Mac.write(&mac, exe, ID, title).unwrap();
        let bundle = Platform::Mac.file(&mac, ID, title);
        let script = fs::read_to_string(bundle.join("Contents/MacOS/launch")).unwrap();
        assert!(script.contains(&shell_arg(exe.to_str().unwrap())));
        assert!(script.contains(&format!("'{ARG}{ID}'")));
        assert!(fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap().contains("&amp;"));
        assert!(Platform::Mac.write(&mac, exe, ID, title).is_err());
        Platform::Mac.remove(&mac, ID, title).unwrap();
        assert!(!bundle.exists());
        assert!(Platform::Linux.file(&linux, ID, title).is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
