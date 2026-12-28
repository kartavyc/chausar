//! Appearance belongs to this device, even while the user is connected to a server.
//! Commands never take a path and never return raw file contents, paths or CSS.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::{Manager, WebviewWindow};

#[derive(Deserialize)]
struct File {
    name: String,
    colors: serde_json::Map<String, serde_json::Value>,
}
#[derive(Serialize)]
pub struct Palette {
    id: String,
    name: String,
    // Keep the original flat response for older UIs. Only known hex colours reach the webview.
    #[serde(flatten)]
    colors: BTreeMap<String, String>,
}

#[derive(Default, Serialize)]
pub struct Library {
    palettes: Vec<Palette>,
    skipped: usize,
    limited: bool,
}

fn directory(window: &WebviewWindow) -> Result<PathBuf, &'static str> {
    let uri = window.url().map_err(|_| "restricted")?;
    if !matches!(
        (uri.scheme(), uri.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    ) {
        return Err("restricted");
    }
    window.path().app_config_dir().map(|p| p.join("themes")).map_err(|_| "missing")
}

fn regular_folder(folder: &Path) -> bool {
    fs::symlink_metadata(folder).is_ok_and(|m| m.is_dir() && !m.is_symlink())
}

fn read_one(path: &Path) -> Option<Palette> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 65536 {
        return None;
    }
    let id = path.file_stem()?.to_str()?;
    if id.is_empty()
        || id.len() > 96
        || !id.bytes().all(|x| x.is_ascii_alphanumeric() || b"_.- ".contains(&x))
    {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let actual = file.metadata().ok()?;
    if !actual.is_file() || actual.len() > 65536 {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (meta.dev(), meta.ino()) != (actual.dev(), actual.ino()) || actual.nlink() != 1 {
            return None;
        }
    }
    let mut data = String::new();
    file.take(65537).read_to_string(&mut data).ok()?;
    if data.len() > 65536 {
        return None;
    }
    let File { name, colors } = serde_json::from_str(data.trim_start_matches('\u{feff}')).ok()?;
    if name.trim().is_empty()
        || name.chars().count() > 64
        || name.chars().any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        || !colors.contains_key("accent")
    {
        return None;
    }
    let mut checked = BTreeMap::new();
    for key in ["accent", "surface", "background", "text", "chat", "chatBackground"] {
        if let Some(value) = colors.get(key) {
            let value = value.as_str()?;
            let hex = value.strip_prefix('#')?;
            if hex.len() != 6 || !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                return None;
            }
            checked.insert(key.to_string(), value.to_string());
        }
    }
    Some(Palette { id: id.to_owned(), name: name.trim().to_owned(), colors: checked })
}

fn scan(folder: &Path) -> Result<Library, &'static str> {
    if !folder.try_exists().map_err(|_| "missing")? {
        return Ok(Library::default());
    }
    if !regular_folder(folder) {
        return Err("restricted");
    }
    let mut result = Library::default();
    let mut files = Vec::new();
    for (i, item) in fs::read_dir(folder).map_err(|_| "missing")?.enumerate() {
        if i >= 256 {
            result.limited = true;
            break;
        }
        let file = item.map_err(|_| "missing")?.path();
        if file.extension().is_some_and(|x| x.eq_ignore_ascii_case("json")) {
            files.push(file)
        }
    }
    files.sort();
    for file in files {
        if result.palettes.len() == 32 {
            result.limited = true;
            break;
        }
        if let Some(p) = read_one(&file) { result.palettes.push(p) } else { result.skipped += 1 }
    }
    Ok(result)
}
#[tauri::command]
pub async fn device_palettes(window: WebviewWindow) -> Result<Library, &'static str> {
    let dir = directory(&window)?;
    tauri::async_runtime::spawn_blocking(move || scan(&dir)).await.map_err(|_| "missing")?
}
#[tauri::command]
pub async fn show_palettes(window: WebviewWindow) -> Result<(), &'static str> {
    let dir = directory(&window)?;
    fs::create_dir_all(&dir).map_err(|_| "missing")?;
    if !regular_folder(&dir) {
        return Err("restricted");
    }
    #[cfg(target_os = "macos")]
    let cmd = "/usr/bin/open";
    #[cfg(target_os = "windows")]
    let cmd = "explorer.exe";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let cmd = "xdg-open";
    let mut child = crate::rendering::external(cmd).arg(dir).spawn().map_err(|_| "missing")?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rereads_all_theme_colours_and_skips_invalid_edits() {
        let dir = std::env::temp_dir().join(format!("theme-edits-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("Rose.json");
        let colors = serde_json::json!({
            "accent": "#ce7580", "surface": "#fffafa", "text": "#202020",
            "background": "#fff0f4", "chat": "#feecee", "chatBackground": "#fff6fa"
        });
        let mut theme = serde_json::json!({"name": "Rose", "colors": colors, "id": "../x"});
        theme["colors"]["warning"] = serde_json::json!("ignored");
        fs::write(&file, theme.to_string()).unwrap();
        let mut expected = colors;
        expected["id"] = serde_json::json!("Rose");
        expected["name"] = serde_json::json!("Rose");
        let found = scan(&dir).unwrap();
        assert_eq!(serde_json::to_value(&found.palettes[0]).unwrap(), expected);
        for invalid in [serde_json::json!("url(x)"), serde_json::Value::Null] {
            theme["colors"]["chat"] = invalid;
            fs::write(&file, theme.to_string()).unwrap();
            assert_eq!(scan(&dir).unwrap().skipped, 1);
        }
        theme["colors"]["chat"] = serde_json::json!("#abcdef");
        fs::write(&file, theme.to_string()).unwrap();
        assert_eq!(scan(&dir).unwrap().palettes[0].colors["chat"], "#abcdef");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn reads_only_label_and_colour_from_regular_files() {
        let root = std::env::temp_dir().join(format!(
            "palettes-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let dir = root.join("themes");
        assert!(scan(&dir).unwrap().palettes.is_empty());
        fs::create_dir_all(&dir).unwrap();
        let good = r##"{"name":"Lake","colors":{"accent":"#224aaa"},"extra":"do not return"}"##;
        fs::write(dir.join("A.json"), good).unwrap();
        fs::write(dir.join("B.json"), good.replace("#224aaa", "url(bad)")).unwrap();
        fs::write(dir.join("C.json"), "a".repeat(65537)).unwrap();
        fs::write(dir.join("D.json"), good.replace("Lake", "")).unwrap();
        fs::write(root.join("outside.json"), good).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("outside.json"), dir.join("link.json")).unwrap();
            let other = root.join("link");
            std::os::unix::fs::symlink(&dir, &other).unwrap();
            assert!(scan(&other).is_err());
        }
        let found = scan(&dir).unwrap();
        assert_eq!(found.palettes.len(), 1);
        assert!(found.skipped >= 3);
        assert!(!serde_json::to_string(&found).unwrap().contains("do not return"));
        for x in 0..40 {
            fs::write(dir.join(format!("n{x}.json")), good).unwrap()
        }
        let capped = scan(&dir).unwrap();
        assert!(capped.limited);
        assert_eq!(capped.palettes.len(), 32);
        fs::remove_dir_all(&root).unwrap();
    }
}
