//! The menu bar item is the two-tile logo (docs/design/brand.md). Idle: still. Working: the second
//! tile steps round the square, at most twice a second, and not at all with reduced motion.
//! Needs you: three tiles and one open place. On the Mac it is a template image, so the
//! arrangement alone carries the state.

use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;
use tauri::AppHandle;
use tauri::image::Image;

pub const IDLE: u8 = 0;
pub const WORKING: u8 = 1;
pub const NEEDS: u8 = 2;
pub static STATE: AtomicU8 = AtomicU8::new(IDLE);

const IDLE_PNG: &[u8] = include_bytes!("../icons/tray/idle.png");
const NEEDS_PNG: &[u8] = include_bytes!("../icons/tray/needs.png");
const STEPS: [&[u8]; 4] = [
    include_bytes!("../icons/tray/work-1.png"),
    include_bytes!("../icons/tray/work-2.png"),
    include_bytes!("../icons/tray/work-3.png"),
    include_bytes!("../icons/tray/idle.png"),
];
/// 320 ms move plus a rest: about two steps a second.
const STEP: Duration = Duration::from_millis(500);

pub fn idle_icon() -> Image<'static> {
    Image::from_bytes(IDLE_PNG).expect("tray icon")
}

fn reduced_motion() -> bool {
    if std::env::var_os("CHAUSAR_REDUCED_MOTION").is_some() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("defaults")
            .args(["read", "com.apple.universalaccess", "reduceMotion"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim() == "1")
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "macos"))]
    false
}

pub fn run(app: AppHandle) {
    let mut shown: Option<(u8, usize)> = None;
    #[cfg(target_os = "macos")]
    let mut tick = 0;
    let mut step = 0usize;
    let mut reduced = reduced_motion();
    let mut checked = std::time::Instant::now();
    loop {
        if checked.elapsed() > Duration::from_secs(10) {
            reduced = reduced_motion();
            checked = std::time::Instant::now();
        }
        #[cfg(target_os = "macos")]
        {
            // Also expire stale readings if the engine is delayed or offline.
            if tick == 0 {
                crate::activity::mac::tick(&app);
            }
            tick = (tick + 1) % 6;
        }
        let state = STATE.load(Ordering::Relaxed);
        let (bytes, key) = match state {
            NEEDS => (NEEDS_PNG, (NEEDS, 0)),
            WORKING if reduced => (STEPS[1], (WORKING, 99)), // still, and still reads as the logo
            WORKING => {
                step = (step + 1) % STEPS.len();
                (STEPS[step], (WORKING, step))
            }
            _ => (IDLE_PNG, (IDLE, 0)),
        };
        if shown != Some(key)
            && let Some(tray) = app.tray_by_id("chausar")
            && let Ok(img) = Image::from_bytes(bytes)
        {
            let _ = tray.set_icon_templated(Some(img));
            shown = Some(key);
        }
        std::thread::sleep(STEP);
    }
}
