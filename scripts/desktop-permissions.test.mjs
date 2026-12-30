// Release checks. Adding or removing a native command, permission or origin
// needs a matching review here before any platform builds its installers.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { test } from "node:test";
import { runInNewContext } from "node:vm";

const root = new URL("../apps/desktop/src-tauri/", import.meta.url);
const read = (path) => readFileSync(new URL(path, root), "utf8");
const config = JSON.parse(read("tauri.conf.json"));
const shell = read("src/lib.rs");

test("only the app windows can subscribe, unsubscribe and read notification permission", () => {
  const files = readdirSync(new URL("capabilities/", root));
  assert.deepEqual(files, ["default.json"]);
  const { identifier, windows, permissions, description, $schema, ...extra } = JSON.parse(
    read("capabilities/default.json"),
  );
  assert.equal(identifier, "default");
  assert.deepEqual(windows.sort(), ["compact", "compact-*", "main", "main-*"]);
  // The notification plugin reads permission on startup. Native Rust code
  // handles delivery, dialogs, shortcut setup, opening links and updating.
  assert.deepEqual(permissions.sort(), [
    "core:event:allow-listen",
    "core:event:allow-unlisten",
    "core:window:allow-set-theme",
    "notification:allow-is-permission-granted",
  ]);
  assert.deepEqual(extra, {});
  assert.equal(config.app.withGlobalTauri, true);
  assert.deepEqual(config.app.windows, []);
  assert.deepEqual(config.plugins["deep-link"].desktop.schemes, ["chausar"]);
});

test("each bundled native command remains registered behind the same guard", () => {
  const commands = [
    "activity_strip",
    "agent_dock",
    "begin_badge",
    "begin_joined_notices",
    "browser_picture",
    "choose_channel_folder",
    "choose_voice_model",
    "computer_window",
    "desktop_menu",
    "desktop_organization_sign_in",
    "desktop_page_manage",
    "desktop_page_window",
    "desktop_update",
    "device_palettes",
    "end_badge",
    "end_joined_notices",
    "engine",
    "enter_connection_key",
    "finish_voice_model",
    "keep_awake",
    "local_engines",
    "mcp_return",
    "notice_open_allowed",
    "notice_preferences",
    "open_privacy",
    "pick_element",
    "report_badge",
    "screen_access",
    "screen_shortcut",
    "select_screen",
    "show_computer",
    "show_palettes",
    "take_chat_drop",
    "take_invitation",
    "take_joined_notice",
    "take_notice",
    "take_screen_selection",
    "tray_recent_report",
    "tray_recent_scope",
    "update_joined_notices",
    "window_backdrop",
  ];
  assert.match(
    read("src/notify.rs"),
    /fn notice_open_allowed\(window: WebviewWindow\) -> bool \{\s*window\.label\(\) == "main" && local\(&window\) && allowed\(window\.app_handle\(\)\)/,
  );
  // Passkeys capture the window lifetime synchronously before handing async work to Tauri.
  const passkey = read("src/account_passkey.rs");
  assert.match(
    passkey,
    /if invoke\.message\.command\(\) != "desktop_account_passkey" \{\s*return next\(invoke\);\s*\}\s*invoke_passkey\(invoke\);/,
  );
  assert.match(
    passkey,
    /if !view\.url\(\)\.is_ok_and\(\|url\| crate::permissions::local\(view\.label\(\), &url\)\) \{\s*resolver\.reject\("local"\);\s*return;/,
  );
  const registration =
    /\.invoke_handler\(account_passkey::invoke_handler\(permissions::trusted\(tauri::generate_handler!\[([^\]]+)\]\)\)\)/;
  const entries = registration.exec(shell)?.[1];
  assert.ok(entries, "Install the local-page check before dispatching application commands");
  assert.deepEqual(
    entries
      .split(",")
      .map((s) => s.trim().split("::").at(-1))
      .filter(Boolean)
      .sort(),
    commands,
  );
  assert.equal(shell.match(/\.invoke_handler\(/g)?.length, 1);
  assert.match(shell, /\.on_permission_request\(permissions::microphone_only\)/);
  assert.match(shell, /\.on_new_window\([\s\S]*?NewWindowResponse::Deny/);
  assert.equal(shell.match(/permissions::local_script\(/g)?.length, 2);
});

test("computer switches use only the calling desk and a focused local window", () => {
  const desks = read("src/computer_windows.rs");
  assert.ok(desks.includes("permissions::main_local(window.label(), window.as_ref().window().label(), &url)"));
  assert.match(desks, /fn computer_window\([^)]*\)[^{]*\{\s*if !desk\(&window\) \{\s*return None;/);
  assert.match(
    desks,
    /fn show_computer\([^)]*\)[^{]*\{\s*if !computer\.valid\(\) \|\| !desk\(&window\) \|\| !window\.is_focused\(\)\.unwrap_or\(false\)/,
  );
  assert.match(desks, /"close" if window.label\(\) != "main" => \{\s*window.destroy\(\)/);
  assert.ok(desks.includes("desks.take(window.label())"));
  assert.ok(desks.includes("return desk(&target)"));
  assert.ok(shell.includes("computer_windows::clear(window.app_handle(), window.label(), true)"));
  assert.ok(shell.includes("computer_windows::clear(window.app_handle(), window.label(), false)"));
});

test("a completed sign-in can return only to the visible desk that asked for it", () => {
  const desks = read("src/computer_windows.rs");
  const command = desks.match(/pub fn mcp_return\([\s\S]*?\n\}/)?.[0];
  assert.ok(command);
  assert.match(command, /^pub fn mcp_return\(window: WebviewWindow, action: String, request: String\) \{\s*if !desk\(&window\) \{\s*return;/);
  assert.match(command, /if !window\.is_visible\(\)\.unwrap_or\(false\) \{\s*pending\.forget\(window\.label\(\)\);\s*return;/);
  assert.ok(command.includes("pending.update(window.label(), &action, request, Instant::now())"));
  assert.ok(command.includes("matches!(window.is_minimized(), Ok(false))"));
  assert.ok(command.includes("!window.app_handle().webview_windows().values().any("));
  assert.ok(command.includes("window.set_focus()"));
  assert.ok(desks.includes("app.state::<Returns>().forget(label)"));
  assert.ok(shell.includes("window.state::<computer_windows::Returns>().forget(window.label())"));
});

test("badge counts and recent agents are scoped to the reporting app window", () => {
  const badge = read("src/badge.rs");
  const tray = read("src/tray/recent.rs");
  assert.ok(badge.includes("!crate::dock::is_dock(window.label())"));
  assert.ok(badge.includes("crate::permissions::local(window.label(), &url)"));
  assert.ok(tray.includes("crate::permissions::main_local(window.label(), window.as_ref().window().label(), &url)"));
  for (const [source, guard, commands] of [
    [badge, "server_window", ["begin_badge", "report_badge", "end_badge"]],
    [tray, "desk_window", ["tray_recent_scope", "tray_recent_report"]],
  ]) {
    for (const command of commands) {
      const body = source.split("pub fn " + command + "(")[1]?.split("\n}")[0];
      assert.ok(body?.includes(guard + "(&window)"), command);
      assert.ok(body.includes("window.label()"), command);
    }
  }
});

test("joined workspace notices are limited to the local main window", () => {
  const notices = read("src/joined_notices.rs");
  assert.match(
    notices,
    /window\.label\(\) == "main" && window\.url\(\)\.is_ok_and\(\|url\| crate::permissions::local\("main", &url\)\)/,
  );
  for (const command of [
    "begin_joined_notices",
    "end_joined_notices",
    "update_joined_notices",
    "take_joined_notice",
  ]) {
    const entry = notices.split("pub fn " + command + "(")[1];
    assert.ok(entry, command);
    assert.match(
      entry,
      /^[^{]*\{\s*main_window\(&window\)(?:\.ok\(\))?\?;/,
      command,
    );
  }
});

test("bundled pages receive the connection on each platform, servers and frames never do", () => {
  const guard = read("src/local.js");
  const check = (href, windows, frame = false) => {
    const window = {};
    window.top = frame ? {} : window;
    runInNewContext(
      "(function(){" + guard + "inChausar(" + windows + ",function(){window.ready = true;});})();",
      {
        window,
        URL,
        location: { href },
      },
    );
    return Boolean(window.ready);
  };
  for (const [url, windows] of [
    ["tauri://localhost/chat/new", false],
    ["http://tauri.localhost/index.html?compact=1", true],
    ["https://tauri.localhost/settings/devices", true],
  ]) {
    assert.ok(check(url, windows));
    assert.ok(!check(url, !windows));
    assert.ok(!check(url, windows, true));
  }
  for (const url of [
    "https://team.example.test/",
    "http://127.0.0.1:1234",
    "about:blank",
    "tauri://preview",
    "chausar-page://localhost/index.html",
    "http://chausar-page.localhost/index.html",
  ]) {
    assert.ok(!check(url, true) && !check(url, false));
  }
});

test("the packaged UI loads only app code while retaining local and paired engine connections", () => {
  const { csp, ...other } = config.app.security;
  assert.deepEqual(other, {});
  assert.deepEqual(
    csp.split(/;\s*/).sort(),
    [
      "default-src 'none'",
      "script-src 'self'",
      "style-src 'self' 'unsafe-inline'",
      "img-src 'self' data: blob:",
      "font-src 'self' data:",
      "media-src 'self' blob:",
      "frame-src blob:",
      "worker-src 'self'",
      "manifest-src 'self'",
      "object-src 'none'",
      "frame-ancestors 'none'",
      "base-uri 'none'",
      "form-action 'self'",
      "connect-src 'self' ipc: http://ipc.localhost http://127.0.0.1:* ws://127.0.0.1:* https: wss:",
    ].sort(),
  );
  assert.deepEqual(config.build, { frontendDist: "../frontend" });
});

test("the hardened Mac build has only the audio entitlement and explains voice use", () => {
  assert.equal(config.bundle.macOS.hardenedRuntime, true);
  assert.equal(config.bundle.macOS.entitlements, "./Entitlements.plist");
  const plist = read("Entitlements.plist");
  assert.match(
    plist,
    /<dict>\s*<key>com\.apple\.security\.device\.audio-input<\/key>\s*<true\/>\s*<\/dict>/,
  );
  assert.match(
    read("Info.plist"),
    /<key>NSMicrophoneUsageDescription<\/key>\s*<string>[^<]*voice[^<]*server/,
  );
});

test("the Mac menu preserves native editing and keeps the inspector out of releases", () => {
  const menu = read("src/app_menu.rs");
  for (const action of ["undo", "redo", "copy", "cut", "paste", "select_all", "close_window", "fullscreen"])
    assert.ok(menu.includes(`Native::${action}(app, None)`), action);
  assert.match(menu, /"mac-quit" => quit\(app\)/);
  // A native menu accelerator would bypass the two-press guard.
  assert.match(menu, /&item\("mac-quit", "Quit Chausar"\)/);
  assert.doesNotMatch(menu, /Cmd\+Q/);
  assert.match(read("src/lib.rs"), /quit_guard::install\(app\.handle\(\)\)/);
  const guard = read("src/quit_guard.m");
  assert.match(guard, /modifiers != NSEventModifierFlagCommand/);
  assert.match(guard, /event\.characters\.lowercaseString isEqualToString:@"q"/);
  assert.match(guard, /quit_guard_press\(&guard, .+, event\.isARepeat\)/);
  assert.match(guard, /case QuitGuardConfirm: confirm\(\); break;/);
  assert.doesNotMatch(menu, /Native::quit\(|Cmd\+\./);
  assert.match(menu, /#\[cfg\(debug_assertions\)\]\s+"mac-inspector" =>/);
  assert.match(menu, /#\[cfg\(debug_assertions\)\]\s+&item\("mac-inspector"/);
  assert.doesNotMatch(read("Cargo.toml"), /"devtools"/);
  assert.match(menu, /emit_to\(current\.label\(\), "app-menu", id\)/);
  assert.match(menu, /focused_desk\(app\.webview_windows\(\)\.into_values\(\), super::active\)/);
  assert.match(menu, /focused && visible && crate::permissions::main_local\(label, owner, url\)/);
  assert.match(
    read("src/permissions.rs"),
    /label == window_label && !crate::dock::is_dock\(label\) && local\(label, url\)/,
  );
});

test("only the active main window may check screen access or open a fixed privacy pane", () => {
  const screen = read("src/screen.rs");
  assert.match(screen, /label == "main" && crate::permissions::local\(label, url\) && focused && visible/);
  assert.match(screen, /fn screen_access\([^{]+\{\s*ensure_main\(&window\)\?/);
  assert.match(screen, /fn open_privacy\([^{]+\{\s*ensure_main\(&window\)\?/);
  assert.match(screen, /let url = pane\(&permission\)\?/);
  assert.match(screen, /CGPreflightScreenCaptureAccess\(\)/);
  assert.doesNotMatch(screen, /CGRequestScreenCaptureAccess|\.arg\(&?permission\)/);
  assert.deepEqual(
    [...screen.matchAll(/"([\w-]+)" => Ok\("x-apple\.systempreferences:[^"]+\?Privacy_(\w+)"\)/g)].map(
      ([, key, pane]) => [key, pane],
    ),
    [["microphone", "Microphone"], ["screen", "ScreenCapture"]],
  );
});

test("the optional Mac activity strip stays native, aggregate and outside the capture picker", () => {
  const panel = read("src/activity/panel.rs");
  const controls = read("src/activity/mac.rs");
  assert.match(panel, /Style::NonactivatingPanel/);
  assert.match(panel, /setCanBecomeVisibleWithoutLogin\(false\)/);
  assert.match(panel, /setSharingType\(NSWindowSharingType::None\)/);
  assert.match(panel, /NSWorkspaceScreensDidSleepNotification/);
  assert.match(panel, /NSWorkspaceSessionDidResignActiveNotification/);
  assert.match(read("src/screen.rs"), /without_strip\(app,\s*pick_area\)/);
  assert.doesNotMatch(panel + controls, /Webview|\.call(_in)?\(|token|microphone|\.eval\(/);
});

test("the floating browser picture has no webview, persistence, credentials or tab controls", () => {
  const panel = read("src/picture/mac.rs");
  assert.doesNotMatch(panel, /WebviewWindowBuilder|\.call(_in)?\(|token|\.eval\(|std::fs|setFrameAutosave/);
  assert.match(panel, /setRestorable\(false\)/);
  assert.match(panel, /setSharingType\(NSWindowSharingType::None\)/);
  assert.match(panel, /setAllowsCutCopyPaste\(false\)/);
  assert.match(panel, /NSWorkspaceScreensDidSleepNotification/);
  assert.match(panel, /NSWorkspaceSessionDidResignActiveNotification/);
  assert.match(panel, /emit_to\(\s*&p\.lease\.source,/);
  assert.match(read("src/activity/mac.rs"), /crate::picture::mac::end\(\);/);
});

test(
  "a session lock clears private previews including a delayed submission",
  { skip: process.platform !== "darwin" },
  () => {
    const dir = mkdtempSync(join(tmpdir(), "chausar-notice-lock-"));
    try {
      const check = join(dir, "notice-lock");
      execFileSync("clang", [
        "-Wall",
        "-Werror",
        "-fobjc-arc",
        "-fblocks",
        "-framework",
        "AppKit",
        "-framework",
        "UserNotifications",
        fileURLToPath(new URL("tests/notice_lock.m", root)),
        "-o",
        check,
      ]);
      execFileSync(check);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  },
);

test("Mac backdrops respect display settings and keep windows reachable", { skip: process.platform !== "darwin" }, () => {
  const dir = mkdtempSync(join(tmpdir(), "chausar-backdrop-"));
  try {
    const check = join(dir, "backdrop");
    execFileSync("clang", [
      "-mmacosx-version-min=12.0",
      "-Wall",
      "-Wextra",
      "-Werror",
      "-fobjc-arc",
      "-fblocks",
      "-framework",
      "AppKit",
      "-framework",
      "WebKit",
      fileURLToPath(new URL("tests/appearance.m", root)),
      "-o",
      check,
    ]);
    execFileSync(check, { env: { HOME: dir, CFFIXED_USER_HOME: dir, CHAUSAR_HOME: dir, CODEX_HOME: dir } });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
