//! Only the native installation decides whether a signed feed may be used.
//! Neither renderer requests nor preferences supply paths or package names.
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use tauri::utils::{config::BundleType, platform};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum External {
    Nix,
    Package,
    ReadOnly,
    Manual,
}

pub(super) fn channel(app: &tauri::AppHandle) -> Result<&Value, External> {
    // Tauri caches the resolved starting binary before main. Use the same
    // path as the updater, even if a profile symlink later points elsewhere.
    let exe = platform::current_exe().map_err(|_| {
        // macOS may reject a symlink launch. Resolution here can identify
        // Nix for guidance but can never enable the updater.
        match std::env::current_exe().and_then(|p| p.canonicalize()) {
            Ok(path) if path.starts_with("/nix/store") => External::Nix,
            _ => External::Manual,
        }
    })?;
    #[cfg(target_os = "linux")]
    let image = {
        use tauri::Manager;
        app.env()
            .appimage
            .map(std::path::PathBuf::from)
            .filter(|path| platform::bundle_type() == Some(BundleType::AppImage) && mounted_image(&exe, path))
    };
    #[cfg(not(target_os = "linux"))]
    let image: Option<std::path::PathBuf> = None;
    eligible(&exe, platform::bundle_type(), image.as_deref(), writable)?;
    app.config().plugins.0.get("updater").filter(|c| super::configured(Some(c))).ok_or(External::Manual)
}

#[cfg(target_os = "linux")]
fn mounted_image(exe: &Path, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // An extracted AppDir or an inherited environment must not redirect
    // replacement to a file. Check for a separate mount at the app root.
    let Some(root) = mount_root(exe) else { return false };
    let Some(parent) = root.parent() else { return false };
    let (Ok(mount), Ok(host)) = (root.metadata(), parent.metadata()) else { return false };
    mount.dev() != host.dev() && path.is_absolute() && path.is_file()
}

fn mount_root(exe: &Path) -> Option<&Path> {
    exe.ancestors().find(|p| p.file_name().is_some_and(|s| s.as_encoded_bytes().starts_with(b".mount_")))
}

fn eligible(
    exe: &Path,
    bundle: Option<BundleType>,
    image: Option<&Path>,
    may_replace: impl Fn(&Path) -> bool,
) -> Result<(), External> {
    if exe.starts_with("/nix/store") {
        return Err(External::Nix);
    }
    let target = match bundle {
        Some(BundleType::Deb | BundleType::Rpm | BundleType::Pacman) => return Err(External::Package),
        Some(BundleType::AppImage) => {
            // APPIMAGE alone is not evidence of an AppImage. Require the
            // binary marker and a mounted executable. The mount is read-only,
            // but the updater actually replaces the outer file.
            let path = image.filter(|p| p.is_absolute()).ok_or(External::Manual)?;
            if mount_root(exe).is_none() {
                return Err(External::Manual);
            }
            if path.starts_with("/nix/store") {
                return Err(External::Nix);
            }
            path
        }
        Some(BundleType::App | BundleType::Dmg) => {
            let bin = exe.parent().filter(|p| p.ends_with("Contents/MacOS")).ok_or(External::Manual)?;
            bin.ancestors()
                .nth(2)
                .filter(|p| p.extension().is_some_and(|e| e == "app"))
                .ok_or(External::Manual)?
        }
        Some(BundleType::Msi | BundleType::Nsis) => exe,
        // In particular, never treat an unmarked Linux binary as an AppImage.
        _ => return Err(External::Manual),
    };
    if !may_replace(target) {
        return Err(External::ReadOnly);
    }
    Ok(())
}

#[cfg(unix)]
fn writable(target: &Path) -> bool {
    use std::ffi::{CString, c_char, c_int};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn access(path: *const c_char, mode: c_int) -> c_int;
    }
    // Check mount and user permissions without writing probe files. Refuse
    // links as the updater renames the path itself, not its destination.
    let can_write = |path: &Path| {
        let Ok(name) = CString::new(path.as_os_str().as_bytes()) else { return false };
        // SAFETY: name is a live, NUL-terminated path. W_OK is 2 on macOS and Linux.
        unsafe { access(name.as_ptr(), 2) == 0 }
    };
    target.canonicalize().is_ok_and(|resolved| resolved == target)
        && target.metadata().is_ok_and(|m| !m.permissions().readonly())
        && can_write(target)
        && target.parent().is_some_and(can_write)
}

#[cfg(windows)]
fn writable(target: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    // Query permission to add a file without creating one or opening the
    // running executable for writing. Directory read-only attributes on
    // Windows do not describe the user's actual permissions.
    const FILE_ADD_FILE: u32 = 2;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x02000000;
    target.metadata().is_ok_and(|m| !m.permissions().readonly())
        && target.parent().is_some_and(|dir| {
            std::fs::OpenOptions::new()
                .access_mode(FILE_ADD_FILE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir)
                .is_ok()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use BundleType::*;

    #[test]
    fn package_ownership_precedes_write_access_and_inherited_appimage_paths() {
        let image = Some(Path::new("/home/test/Chausar.AppImage"));
        for bundle in [None, Some(AppImage), Some(App), Some(Deb)] {
            assert_eq!(
                eligible(Path::new("/nix/store/hash-chausar/bin/.wrapped"), bundle, image, |_| true),
                Err(External::Nix)
            );
        }
        for bundle in [Deb, Rpm, Pacman] {
            assert_eq!(
                eligible(Path::new("/usr/bin/chausar-desktop"), Some(bundle), image, |_| true),
                Err(External::Package)
            );
        }
        for path in ["/nix/store-copy/chausar", "/home/me/nix/store/chausar", "/usr/bin/chausar"] {
            for bundle in [None, Some(AppImage)] {
                assert_eq!(eligible(Path::new(path), bundle, image, |_| true), Err(External::Manual));
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn reject_read_only_or_redirected_targets_without_a_write_probe() {
        use std::fs;
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("chausar-update-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("fixture");
        let link = dir.join("link");
        fs::write(&file, b"fixture").unwrap();
        symlink(&file, &link).unwrap();
        assert!(writable(&file));
        assert!(!writable(&link));
        fs::set_permissions(&file, fs::Permissions::from_mode(0o444)).unwrap();
        assert!(!writable(&file));
        assert_eq!(fs::read(&file).unwrap(), b"fixture");
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn check_the_actual_replacement_target_for_each_supported_bundle() {
        let mounted = Path::new("/tmp/.mount_Cha123/usr/bin/chausar-desktop");
        let image = Path::new("/home/test/Chausar.AppImage");
        let mac = Path::new("/Applications/Chausar.app/Contents/MacOS/chausar-desktop");
        let windows = Path::new("/Users/test/AppData/Local/Chausar/chausar-desktop.exe");
        for (exe, bundle, target) in [
            (mounted, AppImage, image),
            (mac, App, Path::new("/Applications/Chausar.app")),
            (windows, Nsis, windows),
            (windows, Msi, windows),
        ] {
            assert_eq!(eligible(exe, Some(bundle.clone()), Some(image), |p| p == target), Ok(()));
            assert_eq!(eligible(exe, Some(bundle), Some(image), |_| false), Err(External::ReadOnly));
        }
        assert_eq!(eligible(mounted, Some(AppImage), None, |_| true), Err(External::Manual));
        let managed = Some(Path::new("/nix/store/hash/image"));
        assert_eq!(eligible(mounted, Some(AppImage), managed, |_| true), Err(External::Nix));
    }
}
