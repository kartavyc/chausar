//! Full desks only. A window can report only its own selection. Neither
//! credentials nor user-facing labels, workspace names or routes enter this map.
use crate::{account_passkey, badge, permissions};
use std::collections::BTreeMap;
use std::sync::{Mutex, atomic::Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow};

#[derive(Clone, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Computer {
    key: String,
    access: String,
}

impl Computer {
    fn valid(&self) -> bool {
        [&self.key, &self.access]
            .iter()
            .all(|s| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
    }
}

struct Desk {
    computer: Computer,
    launch: bool,
}

#[derive(Default)]
pub struct Desks(Mutex<BTreeMap<String, Desk>>);

impl Desks {
    fn set(&self, label: &str, computer: Computer, launch: bool) {
        self.0.lock().unwrap().insert(label.to_owned(), Desk { computer, launch });
    }

    fn take(&self, label: &str) -> Option<String> {
        let mut desks = self.0.lock().unwrap();
        let desk = desks.get_mut(label)?;
        std::mem::take(&mut desk.launch).then(|| desk.computer.key.clone())
    }

    fn find(&self, source: &str, wanted: &Computer) -> Result<Option<String>, ()> {
        let desks = self.0.lock().unwrap();
        let mut changed = false;
        for (label, desk) in desks.iter() {
            if label == source || desk.computer.key != wanted.key {
                continue;
            }
            if desk.computer == *wanted {
                return Ok(Some(label.clone()));
            }
            changed = true;
        }
        if changed { Err(()) } else { Ok(None) }
    }

    fn clear(&self, label: &str, navigating: bool) {
        let mut desks = self.0.lock().unwrap();
        // Preserve the one-shot choice across the initial bundled page load.
        if !navigating || !desks.get(label).is_some_and(|d| d.launch) {
            desks.remove(label);
        }
    }
}

pub fn clear(app: &AppHandle, label: &str, navigating: bool) {
    app.state::<Desks>().clear(label, navigating);
    app.state::<Returns>().forget(label);
}

fn desk(window: &WebviewWindow) -> bool {
    window
        .url()
        .is_ok_and(|url| permissions::main_local(window.label(), window.as_ref().window().label(), &url))
}

// One outstanding browser handoff per full desk. A browser or a link never
// chooses a window. Hiding the primary desk also ends its request.
#[derive(Default)]
pub struct Returns(Mutex<BTreeMap<String, (String, Instant)>>);

impl Returns {
    pub fn forget(&self, label: &str) {
        self.0.lock().unwrap().remove(label);
    }

    fn update(&self, label: &str, action: &str, request: String, now: Instant) -> bool {
        let mut pending = self.0.lock().unwrap();
        match action {
            "arm"
                if request
                    .strip_prefix("return_")
                    .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())) =>
            {
                pending.insert(label.into(), (request, now));
            }
            "cancel" | "finish" if pending.get(label).is_some_and(|(id, _)| *id == request) => {
                let (_, start) = pending.remove(label).unwrap();
                return action == "finish" && now.duration_since(start) < Duration::from_secs(600);
            }
            _ => {}
        }
        false
    }
}

#[tauri::command]
pub fn mcp_return(window: WebviewWindow, action: String, request: String) {
    if !desk(&window) {
        return;
    }
    let pending = window.state::<Returns>();
    if !window.is_visible().unwrap_or(false) {
        pending.forget(window.label());
        return;
    }
    if pending.update(window.label(), &action, request, Instant::now())
        && matches!(window.is_minimized(), Ok(false))
        // The owner may already be working in a different Chausar window.
        && !window.app_handle().webview_windows().values().any(|view| view.is_focused().unwrap_or(false))
    {
        let _ = window.set_focus();
    }
}

#[tauri::command]
pub fn computer_window(window: WebviewWindow, action: String, computer: Option<Computer>) -> Option<String> {
    if !desk(&window) {
        return None;
    }
    let desks = window.state::<Desks>();
    match action.as_str() {
        // Only this secondary desk can finish its own approved close.
        // Main has a different lifecycle and stays available in the menu bar.
        "close" if window.label() != "main" => {
            window.destroy().ok()?;
            return Some("closed".into());
        }
        "take" => return desks.take(window.label()),
        "bind" => desks.set(window.label(), computer.filter(Computer::valid)?, false),
        "clear" => desks.clear(window.label(), false),
        _ => {}
    }
    None
}

fn focus(target: &WebviewWindow) -> tauri::Result<()> {
    target.show()?;
    if target.label() == "main" {
        badge::main_visible(target.app_handle(), true);
        account_passkey::reopen_window(&target.as_ref().window());
    }
    target.unminimize()?;
    target.set_focus()
}

#[tauri::command]
pub async fn show_computer(window: WebviewWindow, computer: Computer) -> bool {
    if !computer.valid() || !desk(&window) || !window.is_focused().unwrap_or(false) {
        return false;
    }
    // Do not hold the registry lock over build: page load callbacks also use it.
    static OPEN: Mutex<()> = Mutex::new(());
    let _opening = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    let app = window.app_handle();
    let desks = app.state::<Desks>();
    match desks.find(window.label(), &computer) {
        Err(()) => return false, // Wait for the destination to refresh its permissions.
        Ok(Some(label)) => {
            if let Some(target) = app.get_webview_window(&label) {
                return desk(&target)
                    && desks.find(window.label(), &computer).ok().flatten().as_ref() == Some(&label)
                    && focus(&target).is_ok();
            }
            desks.clear(&label, false);
        }
        Ok(None) => {}
    }
    let n = super::WINDOWS.fetch_add(1, Ordering::Relaxed);
    let label = format!("main-{n}");
    desks.set(&label, computer, true);
    // A missing or stale selection leaves the normal recovery chooser on screen.
    let built = super::window(app, &label, WebviewUrl::App("/?recover=1".into()))
        .inner_size(1100.0, 760.0)
        .min_inner_size(380.0, 480.0)
        .build();
    match built {
        Ok(target) => focus(&target).is_ok(),
        Err(_) => {
            desks.clear(&label, false);
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_returns_are_local_to_one_desk_and_consumed_once() {
        let pending = Returns::default();
        let a = format!("return_{}", "a".repeat(32));
        let b = format!("return_{}", "b".repeat(32));
        let now = Instant::now();
        let update = |label, action, request: &str| pending.update(label, action, request.to_owned(), now);
        assert!(!update("main", "arm", &a));
        assert!(!update("main-2", "arm", &b));
        assert!(!update("main", "finish", &b));
        assert!(update("main-2", "finish", &b));
        assert!(!update("main-2", "finish", &b));
        assert!(update("main", "finish", &a));

        update("main", "arm", &a);
        update("main", "arm", &b);
        assert!(!update("main", "finish", &a));
        update("main", "cancel", &b);
        assert!(!update("main", "finish", &b));
        update("main", "arm", &a);
        pending.forget("main");
        assert!(!update("main", "finish", &a));
        update("main", "arm", &a);
        assert!(!pending.update("main", "finish", a, now + Duration::from_secs(600)));
    }

    fn computer() -> Computer {
        Computer { key: "a".repeat(64), access: "b".repeat(64) }
    }

    #[test]
    fn only_the_destination_can_take_a_launch_and_it_stays_reserved_until_closed() {
        let desks = Desks::default();
        let remote = computer();
        desks.set("main-3", remote.clone(), true);
        desks.clear("main-3", true);
        assert_eq!(desks.take("main"), None);
        assert_eq!(desks.find("main", &remote).unwrap().as_deref(), Some("main-3"));
        assert_eq!(desks.take("main-3"), Some(remote.key.clone()));
        assert_eq!(desks.take("main-3"), None);
        assert_eq!(desks.find("main", &remote).unwrap().as_deref(), Some("main-3"));
        assert_eq!(desks.find("main-3", &remote), Ok(None));
        desks.clear("main-3", false);
        assert_eq!(desks.find("main", &remote), Ok(None));
    }

    #[test]
    fn permissions_login_and_navigation_invalidate_old_matches() {
        let desks = Desks::default();
        let remote = computer();
        assert!(remote.valid());
        assert!(!Computer { key: "main".into(), ..computer() }.valid());
        assert!(!Computer { access: "X".repeat(64), ..computer() }.valid());
        desks.set("main", remote.clone(), false);
        let changed = Computer { access: "c".repeat(64), ..computer() };
        assert_eq!(desks.find("main-1", &changed), Err(()));
        let other = Computer { key: "d".repeat(64), ..computer() };
        assert_eq!(desks.find("main-1", &other), Ok(None));
        desks.set("main", other.clone(), false);
        assert_eq!(desks.find("main-1", &remote), Ok(None));
        desks.clear("main", true);
        assert_eq!(desks.find("main-1", &other), Ok(None));
    }
}
