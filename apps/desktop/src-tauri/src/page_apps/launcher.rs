//! OS launchers pass a selector to Chausar. The registry and native window decide what it opens.
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read, Write};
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

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Shortcut {
    executable: PathBuf,
    // A Windows link has OS-generated binary fields that cannot be reproduced from its target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    windows_link: Option<Vec<u8>>,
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

    pub fn write(self, dir: &Path, exe: &Path, id: &str, title: &str) -> io::Result<Shortcut> {
        if !valid_id(id) || !exe.is_absolute() || !dir.is_absolute() {
            return Err(invalid());
        }
        let exe_text = exe.to_str().filter(|s| !s.chars().any(char::is_control)).ok_or_else(invalid)?;
        let arg = format!("{ARG}{id}");
        fs::create_dir_all(dir)?;
        let destination = self.file(dir, id, title);
        let mut shortcut = Shortcut { executable: exe.to_owned(), windows_link: None };
        match self {
            Self::Mac => mac_bundle(&destination, exe_text, &arg, id, &name(title, id))?,
            Self::Linux => {
                let entry = desktop_entry(exe_text, &arg, &name(title, id))?;
                let mut file = fs::File::create_new(&destination)?;
                let result = file.write_all(entry.as_bytes()).and_then(|_| file.sync_all());
                if result.is_err() {
                    drop(file);
                    let _ = fs::remove_file(destination);
                }
                result?;
            }
            Self::Windows => {
                windows_shortcut(&destination, exe, &arg)?;
                shortcut.windows_link = Some(read_shortcut_file(&destination)?);
            }
        }
        Ok(shortcut)
    }

    pub fn remove(
        self,
        dir: &Path,
        id: &str,
        title: &str,
        shortcut: Option<&Shortcut>,
        fallback_exe: Option<&Path>,
    ) -> io::Result<()> {
        if !valid_id(id) || !dir.is_absolute() {
            return Err(invalid());
        }
        let file = self.file(dir, id, title);
        match fs::symlink_metadata(dir) {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
            Ok(_) => return Err(invalid()),
        }
        match fs::symlink_metadata(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        if matches!(self, Self::Windows) {
            let expected = shortcut.and_then(|s| s.windows_link.as_deref()).ok_or_else(invalid)?;
            return remove_file(&file, expected);
        }
        let exe = shortcut
            .map(|s| s.executable.as_path())
            .or(fallback_exe)
            .filter(|p| p.is_absolute())
            .and_then(Path::to_str)
            .ok_or_else(invalid)?;
        let arg = format!("{ARG}{id}");
        let title = name(title, id);
        match self {
            Self::Mac => remove_bundle(&file, exe, &arg, id, &title),
            Self::Linux => remove_file(&file, desktop_entry(exe, &arg, &title)?.as_bytes()),
            Self::Windows => unreachable!(),
        }
    }
}

fn read_shortcut_file(path: &Path) -> io::Result<Vec<u8>> {
    const LIMIT: u64 = 64 * 1024;
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    fs::File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Err(invalid());
    }
    Ok(bytes)
}

fn remove_file(path: &Path, expected: &[u8]) -> io::Result<()> {
    if read_shortcut_file(path)? != expected {
        return Err(invalid());
    }
    fs::remove_file(path)
}

fn expected_children(dir: &Path, count: usize) -> io::Result<()> {
    if !fs::symlink_metadata(dir)?.is_dir() || fs::read_dir(dir)?.count() != count {
        return Err(invalid());
    }
    Ok(())
}

fn remove_bundle(destination: &Path, exe: &str, arg: &str, id: &str, title: &str) -> io::Result<()> {
    let contents = destination.join("Contents");
    let directory = contents.join("MacOS");
    expected_children(destination, 1)?;
    expected_children(&contents, 2)?;
    expected_children(&directory, 1)?;
    let script = directory.join("launch");
    let plist = contents.join("Info.plist");
    if read_shortcut_file(&script)? != mac_script(exe, arg).as_bytes()
        || read_shortcut_file(&plist)? != mac_plist(id, title).as_bytes()
    {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::symlink_metadata(&script)?.permissions().mode() & 0o7777 != 0o755 {
            return Err(invalid());
        }
    }
    // Only remove our two files and empty directories, even if a file appears after the check.
    fs::remove_file(script)?;
    fs::remove_file(plist)?;
    fs::remove_dir(directory)?;
    fs::remove_dir(contents)?;
    fs::remove_dir(destination)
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
        fs::write(&script, mac_script(exe, arg))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&script, fs::Permissions::from_mode(0o755))?;
        }
        fs::write(destination.join("Contents/Info.plist"), mac_plist(id, title))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(destination);
    }
    result
}

fn mac_script(exe: &str, arg: &str) -> String {
    format!("#!/bin/sh\nexec {} {}\n", shell_arg(exe), shell_arg(arg))
}

fn mac_plist(id: &str, title: &str) -> String {
    let bundle_id = id.replace('_', "-");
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
    )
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
        let shortcut = Platform::Mac.write(&mac, exe, ID, title).unwrap();
        let bundle = Platform::Mac.file(&mac, ID, title);
        let script = fs::read_to_string(bundle.join("Contents/MacOS/launch")).unwrap();
        assert!(script.contains(&shell_arg(exe.to_str().unwrap())));
        assert!(script.contains(&format!("'{ARG}{ID}'")));
        assert!(fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap().contains("&amp;"));
        assert!(Platform::Mac.write(&mac, exe, ID, title).is_err());
        Platform::Mac.remove(&mac, ID, title, Some(&shortcut), None).unwrap();
        assert!(!bundle.exists());
        assert!(Platform::Linux.file(&linux, ID, title).is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn altered_bundles_and_replacements_at_the_shortcut_path_are_left_whole() {
        let root = std::env::temp_dir().join(format!("chausar-page-altered-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let platform = Platform::Mac;
        let exe = root.join("An earlier Chausar");
        let title = "Forecast";
        let shortcut = platform.write(&root, &exe, ID, title).unwrap();
        let bundle = platform.file(&root, ID, title);
        let script = bundle.join("Contents/MacOS/launch");
        let original = fs::read(&script).unwrap();
        let extra = bundle.join("Contents/notes.txt");
        fs::write(&extra, "owner's notes").unwrap();
        assert!(platform.remove(&root, ID, title, Some(&shortcut), None).is_err());
        assert_eq!(fs::read_to_string(&extra).unwrap(), "owner's notes");
        assert_eq!(fs::read(&script).unwrap(), original);

        fs::remove_file(extra).unwrap();
        fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        assert!(platform.remove(&root, ID, title, Some(&shortcut), None).is_err());
        assert!(bundle.join("Contents/Info.plist").is_file());
        assert_eq!(fs::read_to_string(&script).unwrap(), "#!/bin/sh\nexit 0\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_unmodified_linux_shortcuts_can_be_removed_from_the_original_executable() {
        let root = std::env::temp_dir().join(format!("chausar-page-old-linux-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let platform = Platform::Linux;
        let exe = root.join("Chausar");
        platform.write(&root, &exe, ID, "Forecast").unwrap();
        let file = platform.file(&root, ID, "Forecast");
        assert!(platform.remove(&root, ID, "Forecast", None, Some(&root.join("Another Chausar"))).is_err());
        assert!(file.is_file());
        platform.remove(&root, ID, "Forecast", None, Some(&exe)).unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_an_identical_shortcut_in_another_folder_is_left_in_place() {
        let root = std::env::temp_dir().join(format!("chausar-page-link-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let other = root.join("other");
        let platform = Platform::Linux;
        let shortcut = platform.write(&other, &root.join("Chausar"), ID, "Forecast").unwrap();
        let original = platform.file(&other, ID, "Forecast");
        let link = platform.file(&root, ID, "Forecast");
        std::os::unix::fs::symlink(&original, &link).unwrap();
        assert!(platform.remove(&root, ID, "Forecast", Some(&shortcut), None).is_err());
        assert_eq!(fs::read_link(&link).unwrap(), original);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_uses_the_recorded_link_bytes() {
        let root = std::env::temp_dir().join(format!("chausar-page-windows-{}", std::process::id()));
        let platform = Platform::Windows;
        let exe = std::env::current_exe().unwrap();
        let title = "Forecast";
        let shortcut = platform.write(&root, &exe, ID, title).unwrap();
        let file = platform.file(&root, ID, title);
        assert!(platform.remove(&root, ID, title, None, Some(&exe)).is_err());
        let original = fs::read(&file).unwrap();
        fs::write(&file, b"replaced shortcut").unwrap();
        assert!(platform.remove(&root, ID, title, Some(&shortcut), None).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"replaced shortcut");
        fs::write(&file, original).unwrap();
        platform.remove(&root, ID, title, Some(&shortcut), None).unwrap();
        assert!(!file.exists());
        fs::remove_dir_all(root).unwrap();
    }
}
