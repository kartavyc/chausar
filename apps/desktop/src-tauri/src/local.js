// Called on initial load and again when the engine moves. WebKit may assign
// custom schemes an opaque origin, so match protocol and host together.
function inChausar(windows, run) {
  if (window.top !== window) return;
  const url = new URL(location.href);
  if (url.username || url.password) return;
  const origins = windows ? ["http://tauri.localhost", "https://tauri.localhost"] : ["tauri://localhost"];
  if (origins.includes(url.protocol + "//" + url.host)) run();
}
