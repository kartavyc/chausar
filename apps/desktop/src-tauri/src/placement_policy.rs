//! Do not restore stale global coordinates on Wayland. In tiling environments,
//! let the compositor arrange and size the desk and floating chat.
use tauri_plugin_window_state::StateFlags;

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub(crate) enum Placement {
    #[default]
    Desktop,
    #[cfg(any(target_os = "linux", test))]
    Wayland,
    Tiled,
}

#[cfg(any(target_os = "linux", test))]
fn detect(desktop: &str, hyprland: bool, sway: bool, backend: &str, wayland: bool) -> Placement {
    let tiled = desktop.split([':', ';']).any(|name| {
        matches!(
            name.trim().to_ascii_lowercase().as_str(),
            "hyprland" | "sway" | "i3" | "bspwm" | "niri" | "river"
        )
    });
    if tiled || hyprland || sway {
        Placement::Tiled
    } else if backend == "wayland" || (backend != "x11" && wayland) {
        Placement::Wayland
    } else {
        Placement::Desktop
    }
}

pub(crate) fn current() -> Placement {
    #[cfg(target_os = "linux")]
    {
        let env = |name| std::env::var(name).unwrap_or_default();
        detect(
            &env("XDG_CURRENT_DESKTOP"),
            !env("HYPRLAND_INSTANCE_SIGNATURE").is_empty(),
            !env("SWAYSOCK").is_empty(),
            &env("GDK_BACKEND"),
            !env("WAYLAND_DISPLAY").is_empty() || env("XDG_SESSION_TYPE") == "wayland",
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        Placement::Desktop
    }
}

impl Placement {
    pub(crate) fn restore(self) -> StateFlags {
        let mut flags = StateFlags::default();
        if self != Self::Desktop {
            flags.remove(StateFlags::POSITION);
        }
        if self == Self::Tiled {
            flags.remove(StateFlags::SIZE | StateFlags::MAXIMIZED | StateFlags::FULLSCREEN);
        }
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiling_sessions_keep_control_of_geometry_including_xwayland() {
        for p in [
            detect("GNOME:Hyprland", false, false, "x11", true),
            detect("", true, false, "", false),
            detect("", false, true, "", false),
            detect("i3", false, false, "x11", false),
            detect("niri", false, false, "", true),
        ] {
            assert_eq!(p, Placement::Tiled);
            let flags = p.restore();
            assert!(!flags.intersects(
                StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED | StateFlags::FULLSCREEN
            ));
            assert!(flags.contains(StateFlags::VISIBLE | StateFlags::DECORATIONS));
        }
    }

    #[test]
    fn wayland_only_restores_size_and_x11_keeps_normal_placement() {
        let flags = detect("GNOME", false, false, "", true).restore();
        assert!(flags.contains(StateFlags::SIZE));
        assert!(!flags.contains(StateFlags::POSITION));
        assert_eq!(detect("KDE", false, false, "wayland", false), Placement::Wayland);
        assert_eq!(detect("KDE", false, false, "x11", true).restore().bits(), StateFlags::all().bits());
        assert_eq!(detect("not-i3", false, false, "", false), Placement::Desktop);
    }
}
