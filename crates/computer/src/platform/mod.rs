//! What native control needs from an operating system, behind one trait.

use chausar_kernel::{Error, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "macos")]
mod sys;

// These adapters are unverified. Their command builders also compile on other hosts.
pub mod linux;
pub mod windows;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Permissions {
    pub platform: String,
    /// This adapter has been driven for real on this kind of system.
    pub verified: bool,
    /// Reading other apps' controls and sending input.
    pub control: bool,
    /// Pictures of the screen.
    pub screen: bool,
    /// What the owner should do, in order, when something is missing.
    pub guidance: Vec<Guide>,
}
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Guide {
    pub permission: String,
    pub steps: String,
    /// A link that opens the right page of the system settings, where there is one.
    pub settings_url: Option<String>,
}

pub(crate) fn ax_guide() -> Guide {
    Guide {
        permission: "accessibility".into(),
        steps: "On the Mac running Chausar, open System Settings, then Privacy & Security, then Accessibility, and turn on Chausar. On macOS 27, look for System & App Protection Override. If Chausar is already on, turn it off and on again after an update.".into(),
        settings_url: Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility".into()),
    }
}

pub(crate) fn screen_guide() -> Guide {
    Guide {
        permission: "screen_recording".into(),
        steps: "On the Mac running Chausar, open System Settings, then Privacy & Security, then Screen & System Audio Recording, and turn on Chausar. Then quit and open Chausar again.".into(),
        settings_url: Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture".into()),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct App {
    pub pid: i32,
    pub name: String,
    pub bundle_id: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct Window {
    pub id: u32,
    pub pid: i32,
    pub app: String,
    pub title: Option<String>,
    /// x, y, width, height in screen points.
    pub bounds: [f64; 4],
    pub layer: i64,
}

impl Window {
    pub(crate) fn belongs_to(&self, app: &App) -> bool {
        let [x, y, w, h] = self.bounds;
        self.id != 0
            && self.layer == 0
            && app.pid > 0
            && self.pid == app.pid
            && !app.name.is_empty()
            && self.app == app.name
            && w > 0.0
            && h > 0.0
            && [x, y, x + w, y + h].into_iter().all(f64::is_finite)
    }

    pub(crate) fn unique_in(&self, windows: &[Window]) -> bool {
        windows.iter().filter(|w| w.id == self.id).eq([self])
    }
}

/// The only native source is one window. Regions are crops of screened pixels.
pub enum Capture<'a> {
    Window(&'a App, &'a Window),
}

/// One control in an app's accessibility tree.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Node {
    /// Stable while the app's window keeps its shape: the path of child positions from the app.
    #[serde(rename = "ref")]
    pub r#ref: String,
    pub role: String,
    /// A finer kind, such as `AXSearchField` for a text field that searches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subrole: Option<String>,
    pub title: Option<String>,
    pub value: Option<String>,
    pub description: Option<String>,
    pub frame: Option<[f64; 4]>,
    pub enabled: Option<bool>,
    pub depth: usize,
}

/// Every input event Chausar posts carries this in its source user data, so the watch on the owner's
/// keyboard and mouse can tell Chausar's own events from the owner's.
pub const MARK: i64 = 0x4348_5352;

/// A command in an app's menu bar, read without opening the menus.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct MenuCmd {
    /// From the menu bar down: `["File", "Export as PDF…"]`.
    pub path: Vec<String>,
    pub enabled: bool,
    /// Its keys as `cmd+shift+d`, when it has any.
    pub keys: Option<String>,
}

/// Opt in only with in-memory, window-only capture, complete privacy
/// inspection and a continuously attended local review surface. A generation
/// must never repeat after replacement, loss of foreground/visibility, lock,
/// sleep, a privacy gap or a change of identity, even between two samples.
/// The local sharing indicator and Stop must be visible from approval
/// through delivery. A PID and a window number do not suffice.
pub trait LiveView {
    /// Nonblocking, no prompts or capture. A failed observation retires the
    /// generation permanently, even if the same surface later becomes visible.
    fn generation(&self, app: &App, window: &Window, sharing: bool) -> Option<u64>;

    /// On the capture worker only. Revalidate the pinned generation at the
    /// native capture boundary. Never resolve a new source from an old ID or
    /// fall back to an ordinary screenshot, a region or a display.
    fn capture_window(&self, app: &App, window: &Window, generation: u64, sharing: bool) -> Result<Vec<u8>>;
}

/// One bounded scroll within a reviewed window. Native support must never
/// move the global pointer, send a key or redirect input to a different window.
#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WindowScroll {
    Up,
    Down,
}

/// A separate opt-in from window capture. Only expose this capability when
/// native dispatch can prove the same window, its current visibility, the OS
/// permission and an attended host indicator with a working Stop control.
pub trait WindowControl: Send + Sync {
    /// Nonblocking. A process or window replacement, permission loss, visibility
    /// interruption or loss of the active indicator permanently retires the
    /// generation, even if the PID and window ID are both reused.
    fn generation(&self, app: &App, window: &Window, attended: bool) -> Option<u64>;

    /// Dispatch one bounded scroll. Check the attended generation and
    /// `authorized` in the same native dispatch boundary. This must be bounded,
    /// with no queued or delayed input after returning and no fallback.
    fn scroll_window(
        &self,
        app: &App,
        window: &Window,
        generation: u64,
        direction: WindowScroll,
        authorized: &dyn Fn() -> bool,
    ) -> Result<()>;
}

/// A retained, read-only accessibility window. Never resolve a replacement
/// from a PID or the title alone, and never return the app-wide tree.
pub trait WindowReader: Send + Sync {
    fn current(&self) -> bool;
    fn nodes(&self) -> Result<Vec<Node>>;
}

pub trait Computer: Send + Sync {
    fn window_reader(&self, _window: &Window) -> Option<std::sync::Arc<dyn WindowReader>> {
        None
    }
    fn mac_session(&self) -> Option<windows::Session> {
        None
    }
    /// None on other platforms. Windows must positively identify an unlocked session.
    fn windows_session(&self) -> Option<windows::Session> {
        None
    }
    fn live_view(&self) -> Option<&dyn LiveView> {
        None
    }
    fn window_control(&self) -> Option<&dyn WindowControl> {
        None
    }
    /// A process birth stamp. A reused PID must not revive a previous selection.
    fn process_start(&self, _pid: i32) -> Option<u64> {
        None
    }
    /// True only when typing and keys are addressed directly to a PID.
    fn targets_keyboard(&self) -> bool {
        false
    }
    fn permissions(&self) -> Permissions;
    fn apps(&self) -> Result<Vec<App>>;
    /// Revalidate one process without inspecting other apps' controls.
    fn open_app(&self, pid: i32) -> Result<Option<App>> {
        let mut apps = self.apps()?.into_iter().filter(|a| a.pid == pid);
        let first = apps.next();
        Ok(first.filter(|_| apps.next().is_none()))
    }
    fn windows(&self) -> Result<Vec<Window>>;
    /// Start an app by bundle id or path; returns its process id when known.
    fn launch(&self, app: &str) -> Result<Option<i32>>;
    fn focus(&self, pid: i32) -> Result<()>;
    fn frontmost(&self) -> Result<Option<i32>>;
    fn tree(&self, pid: i32, max_nodes: usize) -> Result<Vec<Node>>;
    /// Press a control through accessibility, without moving the pointer.
    fn press(&self, pid: i32, r: &str) -> Result<()>;
    /// Put text into a control through accessibility.
    fn set_value(&self, pid: i32, r: &str, text: &str) -> Result<()>;
    /// A real click at a screen point.
    fn click(&self, x: f64, y: f64, right: bool, count: u32) -> Result<()>;
    /// Type text into the focused control of `pid`.
    fn type_text(&self, pid: i32, text: &str) -> Result<()>;
    /// A key or combination like `cmd+s`, `return`, `escape`.
    fn key(&self, pid: i32, combo: &str) -> Result<()>;
    fn scroll(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<()>;
    /// PNG of exactly the named window.
    fn screenshot(&self, target: Capture<'_>) -> Result<Vec<u8>>;
    /// The process owning the control at a screen point.
    fn owner_at(&self, x: f64, y: f64) -> Result<Option<i32>>;
    /// The control under a screen point, climbing from what is drawn there (a label, an icon) to
    /// the control around it, with the pid of its app. `Ok(None)` when nothing is there.
    fn control_at(&self, _x: f64, _y: f64) -> Result<Option<(i32, Node)>> {
        Err(Error::unavailable("Finding the control under a point is not available here."))
    }
    /// The control that has the keyboard in this app.
    fn focused(&self, _pid: i32) -> Result<Option<Node>> {
        Err(Error::unavailable("Finding the control in focus is not available here."))
    }
    /// One control by its ref, read now.
    fn node(&self, pid: i32, r: &str) -> Result<Option<Node>> {
        Ok(self.tree(pid, 4000)?.into_iter().find(|n| n.r#ref == r))
    }
    /// Put back what reading needed changed in apps (accessibility turned on in Electron and
    /// Chromium apps), as when control ends.
    fn put_back(&self) {}
    /// The app's menu bar commands, with their keys, read without opening any menu.
    fn menus(&self, _pid: i32) -> Result<Vec<MenuCmd>> {
        Ok(vec![])
    }
    /// Choose a menu command by its path, through accessibility.
    fn press_menu(&self, _pid: i32, _path: &[String]) -> Result<()> {
        Err(Error::unavailable("Choosing a menu command is not available here."))
    }
    /// Open a control's own menu (what a right click shows), through accessibility.
    fn show_menu(&self, _pid: i32, _r: &str) -> Result<()> {
        Err(Error::unavailable("Opening a control's menu is not available here."))
    }
    /// The text on the clipboard, for judging a paste. Never kept.
    fn clipboard_text(&self) -> Result<Option<String>> {
        Err(Error::unavailable("The clipboard cannot be read here."))
    }
    /// Whether the owner is holding Command or Control down right now.
    fn shortcut_held(&self) -> Result<bool> {
        Ok(false)
    }
}

pub fn native() -> Box<dyn Computer> {
    #[cfg(target_os = "macos")]
    return Box::new(mac::Mac);
    #[cfg(target_os = "windows")]
    return Box::new(windows::Windows);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    return Box::new(linux::Linux);
}

pub fn no_permission(what: &str, g: &Guide) -> Error {
    Error::missing("permission", format!("Chausar needs the {what} permission on this computer for that."))
        .recovery(&g.steps)
        .data(serde_json::json!({ "permission": g.permission, "settings_url": g.settings_url }))
}

/// Parse a ref (`a.0.3.1`) into child positions.
pub fn path_of(r: &str) -> Result<Vec<usize>> {
    let mut it = r.split('.');
    if it.next() != Some("a") {
        return Err(Error::invalid("That is not a control ref.").recovery("Use a ref from computer.tree."));
    }
    it.map(|p| p.parse::<usize>().map_err(|_| Error::invalid("That is not a control ref."))).collect()
}

/// What `launch` may open: an app, never a document or an address.
pub enum Launch {
    Bundle(String),
    Path(String),
}

/// An app's bundle id (`com.apple.TextEdit`) or the path of an `.app` folder that is there. Anything
/// else, such as a file, a link or a word with a colon, is refused.
pub fn launchable(app: &str) -> Result<Launch> {
    let refuse = || {
        Error::invalid("Only an app can be opened: its bundle id or the path of the app.")
            .recovery("Use the app's key from computer.apps.")
    };
    if app.starts_with('/') {
        let p = std::path::Path::new(app);
        let is_app = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
            && !p.components().any(|c| matches!(c, std::path::Component::ParentDir))
            && p.join("Contents").join("Info.plist").is_file();
        return if is_app { Ok(Launch::Path(app.to_string())) } else { Err(refuse()) };
    }
    let ok = app.contains('.')
        && !app.starts_with(['.', '-'])
        && app.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok { Ok(Launch::Bundle(app.to_string())) } else { Err(refuse()) }
}
