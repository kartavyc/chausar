// A blocking script from this app's origin can run under the desktop's script-src 'self'.
// Read only. The engine bootstrap alone decides whether to connect or ask for trust.
(function () {
  const root = document.documentElement.dataset;
  if (window.__CHAUSAR_GRAPHICS_RECOVERY__ === true) root.motion = "reduced";

  function read(key) {
    try {
      return JSON.parse(localStorage.getItem(key)) || {};
    } catch {
      return {};
    }
  }

  // Mirror servers.boot and appearanceKey without ever choosing a login from a link.
  function initialKey(shell) {
    const native = new URL(shell.url);
    const local = shell.platform === "desktop" ? "this-computer" : native.origin;
    if (window.__CHAUSAR_TRAY_WINDOW__) return local;
    const dock = new URLSearchParams(location.search).get("compact") === "1";
    let login;
    try {
      if (!dock) login = sessionStorage.getItem("chausar.window-login");
    } catch {
      // As in boot, a window without session storage cannot resume a login.
    }
    if (!login && !dock) return local;
    const saved = read("chausar.servers");
    const selected = saved.servers?.find((s) =>
      login ? s.login?.key === login : !s.login && s.id === saved.current,
    );
    if (!selected) return login ? null : local;
    const url = new URL(selected.url);
    if (url.host === native.host) return login ? null : local;
    if (url.origin !== selected.url || !/^https?:$/.test(url.protocol)) return null;
    // Leave restricted network addresses to the app's full routing check.
    const mode = localStorage.getItem("chausar.desktop.privateOnly");
    if (mode != null && mode !== "off" && !["127.0.0.1", "[::1]"].includes(url.hostname)) return null;
    return url.origin;
  }

  const p = read("chausar.prefs");
  if (p.font === "system") root.font = "system";
  if (p.codeFont === "system" || p.codeFont === "chausar") root.codeFont = p.codeFont;
  if (p.chatSpacing === "compact" || p.chatSpacing === "roomy") root.chatSpacing = p.chatSpacing;
  if (p.menuAnimation === false) root.menuAnimation = "off";
  if (p.reduceMotion === true) root.motion = "reduced";
  if (p.startupAnimation === false) root.startupAnimation = "off";
  let theme = p.theme;
  if (window.__CHAUSAR__) {
    try {
      const key = initialKey(window.__CHAUSAR__);
      const choice = key && p.themes?.[key];
      if (!key) theme = "system";
      else if (["dark", "light", "system"].includes(choice)) theme = choice;
    } catch {
      theme = "system";
    }
  }
  const dark = theme === "dark" || (theme !== "light" && matchMedia("(prefers-color-scheme: dark)").matches);
  root.theme = dark ? "dark" : "light";
})();
