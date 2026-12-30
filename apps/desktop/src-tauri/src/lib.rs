//! Chausar's desktop shell. The UI is a client of the engine like any browser or phone (ADR 0003);
//! the shell only does native things: the engine process, windows, the menu bar item, a global
//! shortcut, notifications, deep links, file drops, the dock badge and starting at login.

mod account_browser;
mod account_passkey;
mod activity;
mod app_menu;
mod appearance;
mod awake;
mod badge;
mod chat_drop;
mod computer;
mod computer_windows;
mod database_recovery;
mod deep_link;
mod dock;
mod element_picker;
mod engine;
mod joined_notices;
mod local_picker;
mod locale;
mod notify;
mod organization_sign_in;
mod page_apps;
mod palettes;
mod permissions;
mod picture;
mod placement_policy;
#[cfg(target_os = "macos")]
mod quit_guard;
mod recovery;
mod rendering;
mod saved_signins;
mod screen;
mod screen_key;
mod secure_key;
#[cfg(target_os = "macos")]
mod selection_reader;
mod startup;
mod tray;
mod updates;
mod voice_model;

use deep_link::{PageRequest, app_path, page_request};
use engine::{Conn, Engine, Problem, local_engines};
use locale::{menu, text};
use serde_json::{Value, json};
use startup::{Launch, Milestone, Startup};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{
    AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};
#[cfg(any(windows, target_os = "linux"))]
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tray::status::Status;

const SHORTCUT: &str = "CmdOrCtrl+Shift+Space";

/// The connection for this app's own pages. Pages loaded from anywhere else have no access to
/// commands (see capabilities/default.json), so the token never reaches a website.
#[tauri::command]
fn engine(state: tauri::State<'_, Arc<Engine>>) -> Result<Conn, String> {
    state.conn().ok_or_else(|| "Chausar's engine is starting. Try again in a moment.".into())
}

fn desktop_link(engine: &Engine, conn: Conn) -> Value {
    // Bind chat-site trust to the shell's home even if a copy shares its owner token.
    // The UI uses these bytes as input to its trust-scope digest.
    let home = engine.home.canonicalize().ok();
    json!({
        "url": conn.url, "token": conn.token, "name": "This computer", "platform": "desktop",
        "chatTrustHome": home.as_ref().map(|path| path.as_os_str().as_encoded_bytes()),
    })
}

/// Runs before any page script in the app's own pages: hands the UI its engine. Pages from
/// anywhere else (the webview never should show one) get nothing. After an engine change the
/// shell updates the connection in place, without replaying the launch route.
fn init_script(app: &AppHandle) -> String {
    let engine = app.state::<Arc<Engine>>();
    let link = engine.conn().map(|c| desktop_link(&engine, c));
    permissions::local_script(&format!(
        "window.__CHAUSAR_GRAPHICS_RECOVERY__={};window.__CHAUSAR_NATIVE__=true;window.__CHAUSAR_COMPUTER_WINDOWS__=true;var l={};if(l)window.__CHAUSAR__=l;window.__CHAUSAR_ELEMENT_PICKER__={};window.__CHAUSAR_SCREEN_PICKER__={};",
        rendering::recovery(),
        link.map(|l| l.to_string()).unwrap_or_else(|| "null".into()),
        cfg!(target_os = "macos"),
        screen::available()
    ))
}
// Keep isolated page windows on the same rendering policy without giving
// them the main window's initialization script or permission handlers.
fn webview<'a>(
    app: &'a AppHandle,
    label: &str,
    url: WebviewUrl,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let builder = WebviewWindowBuilder::new(app, label, url);
    #[cfg(windows)]
    if let Some(args) = rendering::webview2(std::env::args_os().skip(1)) {
        return builder.additional_browser_args(args);
    }
    builder
}

fn window<'a>(
    app: &'a AppHandle,
    label: &str,
    url: WebviewUrl,
) -> tauri::WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let builder = webview(app, label, url);
    // On Windows a global menu would also appear over the dock and published apps.
    #[cfg(windows)]
    let builder = builder.menu(app.state::<tauri::menu::Menu<tauri::Wry>>().inner().clone());
    builder
        .title("Chausar")
        .initialization_script(init_script(app))
        .on_page_load(|window, page| {
            if page.event() == tauri::webview::PageLoadEvent::Started {
                computer_windows::clear(window.app_handle(), window.label(), true);
                badge::clear(window.app_handle(), window.label());
                tray::recent::clear(window.app_handle(), window.label());
                if window.label() == "main" {
                    joined_notices::clear(window.app_handle());
                }
            }
            if page.event() == tauri::webview::PageLoadEvent::Finished {
                window.state::<Startup>().record(Milestone::Navigation {
                    label: window.label(),
                    local: permissions::local(window.label(), page.url()),
                });
            }
        })
        .on_permission_request(permissions::microphone_only)
        .on_new_window({
            let app = app.clone();
            move |url, _| {
                leave(&app, &url);
                tauri::webview::NewWindowResponse::Deny
            }
        })
        .on_download({
            // The webview says where a file went only before it is written, so that is kept until it is.
            let going = std::sync::Mutex::new(std::collections::HashMap::<String, std::path::PathBuf>::new());
            move |_, event| {
                let mut going = going.lock().unwrap_or_else(|e| e.into_inner());
                match event {
                    // Into the person's downloads folder, under a name nothing there has yet.
                    tauri::webview::DownloadEvent::Requested { url, destination } => {
                        let ours = matches!(url.scheme(), "blob" | "http" | "https");
                        if ours {
                            going.insert(url.to_string(), destination.clone());
                        }
                        ours
                    }
                    tauri::webview::DownloadEvent::Finished { url, path, success } => {
                        if let Some(file) =
                            path.or(going.remove(url.as_str())).filter(|f| success && f.exists())
                        {
                            show_file(&file);
                        }
                        true
                    }
                    _ => true,
                }
            }
        })
}
/// A saved file, shown in its folder: otherwise nothing says that or where it was saved.
fn show_file(file: &std::path::Path) {
    #[cfg(target_os = "macos")]
    hand_over(std::process::Command::new("/usr/bin/open").arg("-R").arg(file));
    #[cfg(target_os = "windows")]
    hand_over(std::process::Command::new("explorer.exe").arg(format!("/select,{}", file.display())));
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    if let Some(folder) = file.parent() {
        hand_over(rendering::external("xdg-open").arg(folder));
    }
}
/// Where a link that asks for a window of its own goes. The webview does nothing with one by itself.
#[derive(Debug, PartialEq)]
enum Goes {
    /// To the browser, mail or phone program the person uses.
    Outside,
    /// One of Chausar's own pages, in another Chausar window.
    Here(String),
    Nowhere,
}
fn goes(url: &tauri::Url) -> Goes {
    if permissions::app_link(url) {
        let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
        return Goes::Here(format!("{}{query}", url.path().trim_start_matches('/')));
    }
    match url.scheme() {
        "http" | "https" | "mailto" | "tel" => Goes::Outside,
        _ => Goes::Nowhere,
    }
}
fn leave(app: &AppHandle, url: &tauri::Url) {
    match goes(url) {
        Goes::Outside => outside(url.as_str()),
        Goes::Here(path) => {
            let app = app.clone();
            // Not from inside the webview's own callback, which waits for an answer.
            tauri::async_runtime::spawn(async move { new_window(&app, WebviewUrl::App(path.into())) });
        }
        Goes::Nowhere => {}
    }
}
/// The address is handed over as one argument, never through a shell.
fn outside(url: &str) {
    hand_over(&mut outside_command(url));
}
fn outside_command(url: &str) -> std::process::Command {
    #[cfg(target_os = "macos")]
    let mut c = std::process::Command::new("/usr/bin/open");
    #[cfg(target_os = "windows")]
    let mut c = std::process::Command::new("explorer.exe");
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut c = rendering::external("xdg-open");
    c.arg(url);
    c
}
fn hand_over(c: &mut std::process::Command) {
    match c.spawn() {
        // Waited for, so that it does not stay behind as a finished process nobody collected.
        Ok(mut child) => drop(std::thread::spawn(move || child.wait())),
        Err(e) => eprintln!("{} could not be started: {e}", c.get_program().to_string_lossy()),
    }
}
/// After the engine moved (restart on another port, new version): every window gets the new link.
fn relink(app: &AppHandle) {
    let engine = app.state::<Arc<Engine>>();
    let Some(c) = engine.conn() else { return };
    let link = desktop_link(&engine, c);
    let script = permissions::local_script(&format!("window.__CHAUSAR_RELINK__?.({link});"));
    for w in app.webview_windows().values() {
        if w.url().is_ok_and(|url| permissions::local(w.label(), &url)) {
            let _ = w.eval(&script);
        }
    }
}

#[derive(Default)]
struct LaunchLink(Mutex<Option<String>>);

// Available even if the webview never draws. No engine call or automatic restart.
#[cfg(any(windows, target_os = "linux"))]
fn graphics_help(app: &AppHandle, failed: bool) {
    let dialog = app.dialog().message(rendering::help());
    if failed {
        dialog
            .title("Chausar could not open the window · चौसर विंडो नहीं खोल सका")
            .kind(MessageDialogKind::Error)
            .show(|_| {});
    } else {
        dialog.title("Chausar").show(|_| {});
    }
}

fn ready_to_open(app: &AppHandle) -> bool {
    if app.state::<Arc<Engine>>().connection().is_some() {
        return true;
    }
    if app.try_state::<database_recovery::Recovery>().is_some_and(|r| r.paused()) {
        database_recovery::reopen(app);
    }
    false
}

fn show_main(app: &AppHandle) {
    let main = app.get_webview_window("main");
    if !ready_to_open(app) {
        return;
    }
    let pending = app.state::<LaunchLink>();
    let path = pending.0.lock().unwrap().take();
    let w = match main {
        Some(w) => {
            if let Some(path) = path {
                let _ = w.emit_to("main", "navigate", path);
            }
            w
        }
        None => {
            // Keep the leading slash so the app URL cannot interpret a path segment as a scheme.
            let url = path.map(|path| WebviewUrl::App(path.into()));
            match window(app, "main", url.unwrap_or_default())
                .inner_size(1200.0, 800.0)
                .min_inner_size(380.0, 480.0)
                .build()
            {
                Ok(w) => w,
                Err(_) => {
                    #[cfg(any(windows, target_os = "linux"))]
                    {
                        static NOTICE: std::sync::Once = std::sync::Once::new();
                        NOTICE.call_once(|| graphics_help(app, true));
                    }
                    return;
                }
            }
        }
    };
    let main = w.clone();
    let _ = w.run_on_main_thread(move || {
        if main.show().is_ok() {
            badge::main_visible(main.app_handle(), true);
            account_passkey::reopen_window(&main.as_ref().window());
        }
        let _ = main.unminimize();
        let _ = main.set_focus();
    });
}
fn navigate(app: &AppHandle, path: String) {
    // On a cold launch there is no webview listening yet. Start it at the link once the engine is ready.
    *app.state::<LaunchLink>().0.lock().unwrap() = Some(path);
    if app.state::<Arc<Engine>>().conn().is_some() {
        show_main(app);
    }
}
static WINDOWS: AtomicU32 = AtomicU32::new(1);
fn new_window(app: &AppHandle, url: WebviewUrl) {
    if !ready_to_open(app) {
        return;
    }
    let n = WINDOWS.fetch_add(1, Ordering::Relaxed);
    let _ =
        window(app, &format!("main-{n}"), url).inner_size(1100.0, 760.0).min_inner_size(380.0, 480.0).build();
}
#[derive(Default)]
struct QuitPrompt(AtomicBool);

impl QuitPrompt {
    fn begin(&self) -> bool {
        !self.0.swap(true, Ordering::AcqRel)
    }
    fn cancel(&self) {
        self.0.store(false, Ordering::Release);
    }
}

fn quit(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    quit_guard::clear();
    if !app.state::<QuitPrompt>().begin() {
        return;
    }
    let app = app.clone();
    let hindi = locale::hindi(&app);
    std::thread::spawn(move || {
        let engine = app.state::<Arc<Engine>>();
        if engine.confirm_quit(hindi, |prompt| prompt.ask(&app)) {
            recovery::stop(&app);
            app.exit(0);
        } else {
            app.state::<QuitPrompt>().cancel();
        }
    });
}

/// Shows what is new in `notices.list` of every workspace. What was already open when the app
/// started is on Home, not news; in the quiet hours nothing is shown and it waits until they end; a
/// briefing or subscription warning is shown only by the device that claims it first.
fn tell(app: &AppHandle, e: &Engine, history: &mut HashMap<String, HashSet<String>>) {
    let Some(connection) = e.connection() else { return };
    let Some(Value::Array(spaces)) = e.call("workspaces.list", json!({})) else { return };
    let preferences = notify::current(app);
    let several = spaces.len() > 1;
    for w in spaces.iter().filter(|w| w["state"] == "active") {
        let Some(ws) = w["id"].as_str() else { continue };
        let input = if preferences.allows_reply_titles(notify::now()) {
            json!({"reply_titles": true})
        } else {
            json!({})
        };
        let Some(now) = e.call_in("notices.list", input, Some(ws)) else { continue };
        if now["workspace_id"] != ws || e.while_connected(&connection, || ()).is_none() {
            continue;
        }
        #[cfg(target_os = "macos")]
        notify::mac::refresh(app, w, &now["list"]);
        // A transient error on the first poll must not turn old work into new alerts.
        let Some(lines) = now["list"].as_array() else { continue };
        let first = !history.contains_key(ws);
        let told = history.entry(ws.to_owned()).or_default();
        let quiet = now["quiet"] != false;
        for n in lines {
            let Some(click) = notify::Click::from_notice(w, n) else { continue };
            let things: Vec<String> = n["things"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str().map(str::to_owned))
                .collect();
            let briefing = n["kind"] == "briefing";
            let sign_in = n["kind"] == "ai_sign_in";
            if things.iter().all(|t| told.contains(t)) || (first && !briefing && !sign_in) {
                told.extend(things);
                continue;
            }
            // Disabled notices should not build up. While muted, wait until it ends.
            // A device that will not display a briefing must not claim it from another.
            if !preferences.enabled {
                if !briefing && !sign_in {
                    told.extend(things);
                }
                continue;
            }
            if quiet || !preferences.allows(notify::now()) {
                continue;
            }
            if briefing {
                let id = n["key"].as_str().unwrap_or_default();
                let mine = e
                    .call_in("briefings.notice_shown", json!({ "id": id }), Some(ws))
                    .is_some_and(|m| m["shown"] == true);
                told.extend(things);
                if !mine {
                    continue;
                }
            } else if sign_in {
                let Some(id) = n["things"].get(0).and_then(Value::as_str) else { continue };
                let Some(claim) = e.call_in("notices.claim", json!({ "id": id }), Some(ws)) else { continue };
                if !claim.is_null() {
                    told.extend(things);
                }
                if claim["shown"] != true {
                    continue;
                }
            } else {
                told.extend(things);
            }
            let title = n["title"].as_str().unwrap_or_default();
            // With several workspaces, the notice says whose it is.
            let title = match (several, now["workspace"].as_str()) {
                (true, Some(name)) => format!("{title} · {name}"),
                _ => title.to_string(),
            };
            if e.while_connected(&connection, || ()).is_some() {
                notify::workspace(
                    app,
                    &title,
                    n["body"].as_str().unwrap_or_default(),
                    click,
                    n["kind"] == "agent_done",
                );
            }
        }
    }
}

fn supervise(app: AppHandle, launch_page: Option<String>) {
    let e = app.state::<Arc<Engine>>().inner().clone();
    let mut told = HashMap::new();
    let mut launch = Launch::Open(launch_page);
    let recovery = app.state::<database_recovery::Recovery>();
    let mut round: u32 = 0;
    let mut use_of_computer = computer::Monitor::default();
    loop {
        #[cfg(target_os = "macos")]
        awake::mac::poll(&app);
        local_engines::reap(&app);
        let connection = recovery.poll(&e);
        let offline = match &connection {
            Err(Problem::Other(message)) => Some(*message),
            Ok(_) if !recovery.paused() => Some("Activity unavailable"),
            _ => None,
        };
        match launch.route(connection) {
            Ok(Some((Launch::Open(page), _))) => {
                #[cfg(desktop)]
                updates::start(&app);
                // The first window opens once there is an engine to talk to.
                let a = app.clone();
                let target = page.as_deref().map(page_apps::label).unwrap_or_else(|| "main".into());
                app.state::<Startup>().record(Milestone::Connected(target));
                let _ = app.run_on_main_thread(move || match page {
                    Some(id) => page_apps::open(&a, &id),
                    None => show_main(&a),
                });
            }
            Ok(Some((Launch::Relink, c))) => {
                let _ = app.emit("engine-changed", json!({ "url": c.url, "version": c.version }));
                let a = app.clone();
                let _ = app.run_on_main_thread(move || {
                    relink(&a);
                    if a.state::<LaunchLink>().0.lock().unwrap().is_some() {
                        show_main(&a);
                    }
                });
            }
            Ok(None) | Err(Problem::Other(_)) => {}
            Err(Problem::Damaged) => database_recovery::damaged(&app),
        }
        let health_checked = std::time::Instant::now();
        if !recovery.paused()
            && let Some(h) = e.call("system.health", json!({}))
        {
            let jobs = &h["jobs"];
            let running = jobs["running"].as_u64().unwrap_or(0);
            let queued =
                jobs["queued"].as_u64().unwrap_or(0).saturating_add(jobs["waiting"].as_u64().unwrap_or(0));
            let needs = h["pending_approvals"].as_u64().unwrap_or(0);
            let hindi = locale::hindi(&app);
            let checked = std::time::Instant::now();
            let connection = e.connection();
            let sessions =
                connection.as_ref().and_then(|c| e.call_on(c, "computer.sessions", json!({}), None));
            tray::observe(&app, connection, sessions.as_ref(), checked);
            #[cfg(target_os = "macos")]
            if let Some(reading) = sessions.as_ref() {
                activity::mac::sharing(&app, reading);
            }
            let control = use_of_computer.observe(sessions);
            #[cfg(target_os = "macos")]
            activity::mac::publish(&app, Some((&h, &control)));
            if control.notify {
                notify::deliver(
                    &app,
                    text(hindi, "Chausar used this computer", "Chausar ने इस कंप्यूटर का इस्तेमाल किया"),
                    text(
                        hindi,
                        "Check Computer control in Settings. You can stop it from the menu bar.",
                        "सेटिंग में कंप्यूटर नियंत्रण जाँचें। इसे मेन्यू बार से रोक सकते हैं।",
                    ),
                    "/settings/computer",
                );
            }
            if let Some(heading) = control.view_notice {
                notify::deliver(
                    &app,
                    menu::t(hindi, heading),
                    text(
                        hindi,
                        "Review window sharing in Computer control. You can stop it from the menu bar.",
                        "कंप्यूटर नियंत्रण में विंडो साझा करने की जाँच करें। इसे मेन्यू बार से रोक सकते हैं।",
                    ),
                    "/settings/computer",
                );
            }
            Status::Work { control: control.label, running, waiting: queued, needs }.publish(&app);
            tray::STATE.store(
                if needs > 0 || control.handover || control.waiting {
                    tray::NEEDS
                } else if running > 0 || control.busy || control.sharing {
                    tray::WORKING
                } else {
                    tray::IDLE
                },
                Ordering::Relaxed,
            );
            badge::needs(&app, needs.try_into().unwrap_or(i64::MAX));
            // What the computer says by itself, every fifteen seconds, for every workspace this
            // engine holds: the engine lists one notice per open thing in each workspace's language
            // (several requests at once are one notice) and says whether it is the quiet hours.
            if round.is_multiple_of(5) {
                tell(&app, &e, &mut told);
            }
            round = round.wrapping_add(1);
        } else {
            if let Some(message) = offline {
                Status::Message(message).publish(&app);
            }
            badge::needs(&app, 0);
            tray::observe(&app, None, None, health_checked);
            #[cfg(target_os = "macos")]
            activity::mac::publish(&app, None);
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "linux")]
    rendering::linux::prepare();
    #[cfg(target_os = "macos")]
    notify::mac::install();
    let startup = Startup::new();
    let context = tauri::generate_context!();
    let shared = Arc::new(Engine::new());
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_single_instance::init(|app, argv, _| {
                // A second launch (or a deep link while running) comes here.
                match page_request(argv.get(1..).unwrap_or_default()) {
                    PageRequest::Open(link) => return page_apps::open_link(app, link),
                    PageRequest::Refuse => return,
                    PageRequest::None => {}
                }
                if let Some(id) = page_apps::launched(argv.iter().cloned()) {
                    let a = app.clone();
                    let _ = app.run_on_main_thread(move || page_apps::open(&a, &id));
                    return;
                }
                for a in argv.iter().filter(|a| a.starts_with("chausar://")) {
                    open_link(app, a);
                }
                show_main(app);
            }))
            .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
            .plugin(tauri_plugin_global_shortcut::Builder::new().build());
        if updates::configured(context.config().plugins.0.get("updater")) {
            builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
        }
    }
    #[cfg(any(target_os = "macos", windows))]
    let builder = app_menu::native::install(builder);
    let builder = recovery::install(builder);
    builder
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(placement_policy::current().restore())
                .build(),
        )
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_deep_link::init())
        .register_uri_scheme_protocol("chausar-page", page_apps::protocol)
        .manage(locale::Locale::load(&shared.home))
        .manage(shared)
        .manage(local_engines::Children::default())
        .manage(startup)
        .manage(LaunchLink::default())
        .manage(deep_link::Invites::default())
        .manage(page_apps::Windows::default())
        .manage(computer_windows::Desks::default())
        .manage(computer_windows::Returns::default())
        .manage(QuitPrompt::default())
        .manage(joined_notices::Notices::default())
        .manage(badge::Badge::default())
        .manage(chat_drop::Drops::default())
        .manage(updates::Updates::default())
        .manage(Arc::new(organization_sign_in::SignIn::default()))
        .manage(Arc::new(account_passkey::Passkeys::default()))
        .invoke_handler(account_passkey::invoke_handler(permissions::trusted(tauri::generate_handler![
            activity::activity_strip,
            app_menu::desktop_menu,
            deep_link::take_invitation,
            awake::keep_awake,
            badge::begin_badge,
            badge::report_badge,
            badge::end_badge,
            picture::browser_picture,
            chat_drop::take_chat_drop,
            appearance::window_backdrop,
            palettes::device_palettes,
            palettes::show_palettes,
            updates::desktop_update,
            computer_windows::computer_window,
            computer_windows::mcp_return,
            computer_windows::show_computer,
            dock::agent_dock,
            element_picker::pick_element,
            engine,
            local_engines::local_engines,
            screen::select_screen,
            screen::screen_access,
            screen::open_privacy,
            screen_key::screen_shortcut,
            screen_key::take_screen_selection,
            tray::recent::tray_recent_scope,
            tray::recent::tray_recent_report,
            secure_key::enter_connection_key,
            local_picker::choose_channel_folder,
            voice_model::choose_voice_model,
            voice_model::finish_voice_model,
            notify::take_notice,
            notify::notice_open_allowed,
            notify::notice_preferences,
            joined_notices::begin_joined_notices,
            joined_notices::update_joined_notices,
            joined_notices::end_joined_notices,
            joined_notices::take_joined_notice,
            organization_sign_in::desktop_organization_sign_in,
            page_apps::desktop_page_manage,
            page_apps::desktop_page_window
        ])))
        .setup(|app| {
            app.state::<Startup>().record(Milestone::Setup);
            #[cfg(windows)]
            app.manage(app_menu::native::build(app.handle())?);
            #[cfg(target_os = "macos")]
            notify::mac::ready(app.handle());
            #[cfg(not(target_os = "macos"))]
            joined_notices::listen(app.handle());
            #[cfg(target_os = "macos")]
            quit_guard::install(app.handle());
            let h = app.handle().clone();
            #[cfg(target_os = "macos")]
            app.manage(awake::mac::Control::new(app.state::<Arc<Engine>>().inner()));
            let labels = menu::Builder::default();
            let status = MenuItem::with_id(app, "status", "Starting", false, None::<&str>)?;
            app.manage(database_recovery::Recovery::new(status.clone()));
            let item = |id, name, enabled, key: Option<&str>| {
                MenuItem::with_id(app, id, name, enabled, key).map(|row| labels.bind(row, name))
            };
            let open = item("open", "Open Chausar", true, None)?;
            let screen = item("ask-screen", "Ask about screen…", screen::available(), None)?;
            let sessions = tray::install(app.handle(), screen.clone())?;
            let recent = tray::recent::install(app.handle())?;
            let new = item("new", "New window", true, None)?;
            let compact = item("compact", menu::DOCK, true, Some(SHORTCUT))?;
            #[cfg(desktop)]
            let login_on = {
                use tauri_plugin_autostart::ManagerExt;
                app.autolaunch().is_enabled().unwrap_or(false)
            };
            #[cfg(not(desktop))]
            let login_on = false;
            let login = labels.bind(
                CheckMenuItem::with_id(app, "login", "Start at login", true, login_on, None::<&str>)?,
                "Start at login",
            );
            let stop = item("stop-computer", menu::STOP, true, None)?;
            #[cfg(any(windows, target_os = "linux"))]
            let graphics = MenuItem::with_id(
                app,
                "graphics-help",
                "Graphics help… · ग्राफ़िक्स सहायता…",
                true,
                None::<&str>,
            )?;
            let quit_item = item("quit", menu::QUIT, true, None)?;
            #[cfg(target_os = "macos")]
            let reader = selection_reader::install(app.handle())?;
            let sep = || PredefinedMenuItem::separator(app);
            let menu = Menu::with_items(
                app,
                &[
                    &status,
                    &stop,
                    &sep()?,
                    &open,
                    &new,
                    &screen,
                    &recent,
                    &compact,
                    &sep()?,
                    &login,
                    #[cfg(any(windows, target_os = "linux"))]
                    &graphics,
                    #[cfg(target_os = "macos")]
                    &reader,
                    &sep()?,
                    &quit_item,
                ],
            )?;
            #[cfg(desktop)]
            screen_key::desktop::install(app.handle(), &menu)?;
            #[cfg(target_os = "macos")]
            activity::mac::install(app.handle(), &menu, &app.state::<Arc<Engine>>().home)?;
            menu.insert(&sessions, 2)?;
            tray::status::install(app.handle(), status, labels.finish());
            locale::apply(app.handle(), locale::hindi(app.handle()));
            let login2 = login.clone();
            TrayIconBuilder::with_id("chausar")
                .icon_templated(tray::idle_icon())
                .tooltip("Chausar")
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(move |app, ev| match ev.id().as_ref() {
                    #[cfg(desktop)]
                    "screen-key" => screen_key::desktop::toggle(app),
                    #[cfg(desktop)]
                    "ask-screen" => tray::ask(app),
                    #[cfg(target_os = "macos")]
                    "strip" => activity::mac::toggle(app),
                    "stop-computer" => computer::stop(app),
                    "status" => database_recovery::reopen(app),
                    "open" => show_main(app),
                    "new" => new_window(app, WebviewUrl::default()),
                    "compact" => dock::toggle(app),
                    #[cfg(any(windows, target_os = "linux"))]
                    "graphics-help" => graphics_help(app, false),
                    "quit" => quit(app),
                    "login" => {
                        #[cfg(desktop)]
                        {
                            use tauri_plugin_autostart::ManagerExt;
                            let a = app.autolaunch();
                            let on = a.is_enabled().unwrap_or(false);
                            let _ = if on { a.disable() } else { a.enable() };
                            let _ = login2.set_checked(a.is_enabled().unwrap_or(!on));
                        }
                    }
                    id => {
                        if !tray::open_session(app, id) && !tray::recent::open(app, id) {
                            #[cfg(target_os = "macos")]
                            selection_reader::menu_event(app, id);
                        }
                    }
                })
                .build(app)?;
            #[cfg(desktop)]
            {
                use tauri_plugin_global_shortcut::GlobalShortcutExt;
                if let Err(e) = app.global_shortcut().on_shortcut(SHORTCUT, |app, _, event| {
                    if event.state == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        dock::toggle(app);
                    }
                }) {
                    eprintln!("global shortcut unavailable: {e}");
                }
            }
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let h2 = h.clone();
                app.deep_link().on_open_url(move |event| {
                    let urls = event.urls();
                    match page_request(&urls) {
                        // The single-instance plugin also emits a normalized copy on
                        // Windows and Linux. Only admit the original argv there.
                        #[cfg(any(windows, target_os = "linux"))]
                        PageRequest::Open(_) => {}
                        #[cfg(not(any(windows, target_os = "linux")))]
                        PageRequest::Open(link) => page_apps::open_link(&h2, link),
                        PageRequest::Refuse => {}
                        PageRequest::None => {
                            for u in urls {
                                open_link(&h2, u.as_str());
                            }
                        }
                    }
                });
                if let Ok(Some(urls)) = app.deep_link().get_current() {
                    for url in urls {
                        if deep_link::offer(app.handle(), url.as_str()) {
                            continue;
                        }
                        if let Some(path) = app_path(url.as_str()) {
                            *app.state::<LaunchLink>().0.lock().unwrap() = Some(path);
                        }
                    }
                }
                #[cfg(any(target_os = "linux", windows))]
                let _ = app.deep_link().register_all();
            }
            let h3 = h.clone();
            std::thread::spawn(move || tray::run(h3));
            let page = page_apps::launched(std::env::args_os().map(|a| a.to_string_lossy().into_owned()));
            std::thread::spawn(move || supervise(h, page));
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::Focused(true) => tray::recent::focused(window.app_handle(), window.label()),
            // A shortcut preview can lose focus before its page finishes loading.
            #[cfg(any(target_os = "linux", windows))]
            WindowEvent::Focused(false) => screen_key::desktop::close(window),
            WindowEvent::Destroyed => {
                computer_windows::clear(window.app_handle(), window.label(), false);
                badge::clear(window.app_handle(), window.label());
                tray::recent::clear(window.app_handle(), window.label());
                if dock::is_dock(window.label()) {
                    window.state::<chat_drop::Drops>().closed(window.label());
                }
                if window.label() == "main" {
                    joined_notices::clear(window.app_handle());
                }
                account_passkey::close_window(window);
                organization_sign_in::close_window(window.app_handle(), window.label());
                page_apps::closed(window);
                #[cfg(target_os = "macos")]
                {
                    picture::mac::end_source(window.label());
                }
                #[cfg(desktop)]
                screen_key::desktop::close(window);
            }
            // Closing the main window hides it: work carries on and the menu bar item stays.
            WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                window.state::<computer_windows::Returns>().forget(window.label());
                account_passkey::close_window(window);
                organization_sign_in::close_window(window.app_handle(), window.label());
                #[cfg(target_os = "macos")]
                picture::mac::end_source(window.label());
                api.prevent_close();
                let _ = window.hide();
                badge::main_visible(window.app_handle(), false);
            }
            WindowEvent::CloseRequested { .. } => account_passkey::close_window(window),
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, position }) => {
                chat_drop::deliver(window, paths, *position);
            }
            _ => {}
        })
        .build(context)
        .expect("Chausar's window could not be created")
        .run(|app, event| match event {
            // Wry requests exit when the last window is destroyed. AppKit
            // sends an intentional Quit separately to the application delegate.
            RunEvent::ExitRequested { api, code: None, .. } => api.prevent_exit(),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_main(app),
            RunEvent::ExitRequested { code: Some(_), .. } => recovery::stop(app),
            RunEvent::Exit => {
                recovery::stop(app);
                app.state::<local_engines::Children>().shutdown();
                #[cfg(target_os = "macos")]
                {
                    quit_guard::close();
                    selection_reader::close();
                    awake::mac::close(app);
                }
            }
            _ => {
                let _ = app;
            }
        });
}

fn open_link(app: &AppHandle, link: &str) {
    if deep_link::offer(app, link) {
        show_main(app);
    } else if let Some(path) = app_path(link) {
        navigate(app, path);
    } else {
        show_main(app);
    }
}

#[cfg(test)]
mod tests {
    use super::{Goes, QuitPrompt, goes};

    #[test]
    fn quit_from_the_menu_and_held_keys_share_one_choice() {
        let prompt = QuitPrompt::default();
        assert!(prompt.begin());
        assert!(!prompt.begin());
        prompt.cancel();
        assert!(prompt.begin());
    }

    #[test]
    fn a_link_out_of_the_app_opens_where_the_person_reads_such_things() {
        let to = |u: &str| goes(&tauri::Url::parse(u).unwrap());
        assert_eq!(to("https://auth.openai.com/oauth/authorize?state=a&scope=b"), Goes::Outside);
        assert_eq!(to("mailto:asha@example.com"), Goes::Outside);
        assert_eq!(to("tauri://localhost/chat/cnv_1?view=files"), Goes::Here("chat/cnv_1?view=files".into()));
        assert_eq!(to("http://tauri.localhost/market"), Goes::Here("market".into()));
        for never in ["file:///Applications", "javascript:alert(1)", "data:text/html,x", "ssh://host"] {
            assert_eq!(to(never), Goes::Nowhere, "{never}");
        }
    }
}
