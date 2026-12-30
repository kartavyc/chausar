// Observe the packaged UI from document start. Forward the original calls
// unchanged. Observe command names only. Never log request or response data.
(() => {
  let captures = 0, engine = false, visits = 0;
  // A reload would otherwise erase the first document's counts.
  const reload = sessionStorage.getItem("tray-proof-loaded") !== null;
  sessionStorage.setItem("tray-proof-loaded", "1");
  function observe(cmd) {
    if (cmd === "engine") engine = true;
    if (cmd === "select_screen" || cmd === "take_screen_selection") captures++;
  }
  const fetch = window.fetch;
  window.fetch = function (input, ...args) {
    if (typeof input === "string" && input.startsWith("ipc://"))
      observe(decodeURIComponent(new URL(input).pathname.slice(1)));
    return fetch.call(this, input, ...args);
  };
  const ipc = window.webkit.messageHandlers.ipc;
  const post = ipc.postMessage;
  ipc.postMessage = function (body) {
    if (typeof body === "string") {
      try { observe(JSON.parse(body).cmd); } catch { /* Forward non-JSON messages too. */ }
    }
    return post.call(this, body);
  };
  for (const name of ["pushState", "replaceState"]) {
    const original = history[name];
    history[name] = function (...args) {
      const before = location.href;
      const result = original.apply(this, args);
      if (name === "pushState" || before !== location.href) visits++;
      return result;
    };
  }
  window.trayObservation = () => {
    const keys = Object.keys(sessionStorage).filter(k => k.startsWith("chausar.window-workspace."));
    const visible = (query, label) => [...document.querySelectorAll(query)].some(
      e => e.innerText.trim() === label && e.getClientRects().length > 0 && !e.disabled,
    );
    // Choose the packaged welcome option without editing preferences directly.
    if (!window.__CHAUSAR_TRAY_WINDOW__)
      [...document.querySelectorAll("button")].find(b => b.innerText.trim() === "Look around first")?.click();
    return {
      desk: !!document.getElementById("main"),
      engine, captures, visits, reload, path: location.pathname,
      paused: visible("button", "Hand back"),
      workspace: keys.length === 1 ? sessionStorage.getItem(keys[0]) : "",
      tray: !!window.__CHAUSAR_TRAY_WINDOW__,
      consumed: !("__CHAUSAR_TRAY__" in window),
      session: visible("h2", "Computer control") && document.body.innerText.includes("Fictional orchard"),
      question: visible("h2", "Ask about screen") && visible("[data-screen-selection]", "Select an area"),
    };
  };
})();
