// Installed at document start in a disposable WKWebView. Seed a saved pairing,
// observe the actual RPC replies and click only the app's own switch action.
function observeNotice({ mode, local, remote, initial, workspace, chat, message, revision }) {
  if (location.protocol !== "tauri:" || location.host !== "localhost") return;
  const path = "/chat/" + chat;
  const direct = mode === "local";
  const denied = ["replay", "wrong-profile", "wrong-login"].includes(mode);
  const allowed = direct || mode === "joined";
  // A returning desk has already chosen to explore without connecting AI.
  localStorage.setItem("chausar.prefs", JSON.stringify({ lookedAround: [local, remote.url], language: "en" }));
  if (!direct)
    localStorage.setItem("chausar.servers", JSON.stringify({ servers: [remote], current: remote.id }));
  localStorage.setItem("chausar.workspace", JSON.stringify({ [remote.id]: initial }));
  localStorage.setItem("chausar.desktop.privateOnly", "on");

  let accepted = direct, failure, reader, space, notice, checked, opened, messages, missing;
  const fail = (why) => { failure ??= "fail: " + why; };
  // Correlate requests and replies per socket. Ignore background reads before
  // the switch, and never retain the authentication frame or change a reply.
  const pending = new WeakMap();
  const send = WebSocket.prototype.send;
  WebSocket.prototype.send = function (data) {
    if (typeof data === "string" && this.url.endsWith("/rpc")) {
      const destination = new URL(this.url).host === remote.id;
      const frame = JSON.parse(data);
      if (!pending.has(this)) {
        const calls = new Map();
        pending.set(this, calls);
        this.addEventListener("message", (event) => {
          const { id, ok } = JSON.parse(event.data);
          const call = calls.get(id);
          if (!call) return;
          calls.delete(id);
          if (!ok) return;
          const { op, input } = call;
          if (op === "workspaces.list") {
            space = ok.some((w) => w.id === workspace && w.state === "active");
          } else if (op === "people.me") {
            reader = direct ? ok.host_owner === true : ok.role === "owner" && !ok.host_owner;
          } else if (op === "notices.list" && ok.workspace_id === workspace && !ok.quiet) {
            const current = ok.list.some((n) => n.path === path && n.things.includes(revision));
            if (reader && space && current) notice = true;
            if (reader && space && !current) missing = true;
          } else if (op === "conversations.get" && input.id === chat) {
            if (notice && ok.id === chat && ok.workspace_id === workspace && ok.state === "open")
              checked = true;
          } else if (op === "messages.list" && input.conversation_id === chat) {
            messages = JSON.stringify(ok).includes(message);
          }
        });
      }
      if (frame.input?.id === chat || frame.input?.conversation_id === chat) {
        if (!destination || !accepted || !allowed || frame.workspace !== workspace)
          fail("unexpected chat lookup");
      }
      if (destination && accepted && frame.op && (frame.workspace === workspace || frame.op === "workspaces.list"))
        pending.get(this).set(frame.id, frame);
    }
    return send.call(this, data);
  };

  // A chat may fetch the same resources again after navigation. Require a
  // successful check before the very first visit, including transient visits.
  for (const name of ["pushState", "replaceState"]) {
    const original = history[name];
    history[name] = function (...args) {
      const result = original.apply(this, args);
      if (location.pathname.startsWith("/chat/")) {
        if (!allowed || location.pathname !== path || !checked)
          fail("wrong or unverified chat route");
        opened = true;
      }
      return result;
    };
  }

  window.noticeProof = (accept) => {
    if (failure) return failure;
    if (window.__TAURI__?.window?.getCurrentWindow?.().label !== "main") return;
    if (window.__CHAUSAR__?.url !== local || !document.body) return;
    const text = document.body.innerText;
    const unavailable = text.includes("This update is no longer available.");
    const offer = text.includes("This update is on another server.");
    if (direct && offer) return "fail: switch prompt for local click";
    if (denied) {
      if (offer || opened || text.includes(message)) return "fail: refused click disclosed its target";
      if (unavailable && location.pathname === "/") return "pass";
    } else if (!accepted && offer) {
      const button = [...document.querySelectorAll("button")].find((b) => b.innerText === "Switch server");
      if (!button || !button.getClientRects().length || button.disabled) return;
      if (!accept) return "offer";
      accepted = true;
      button.click();
    } else if (mode === "stale" && missing && unavailable && !opened && !text.includes(message)) {
      return "pass";
    } else if (allowed && opened && messages && location.pathname === path &&
               sessionStorage.getItem("chausar.window-workspace." + remote.id) === workspace &&
               document.querySelector("main")?.innerText.includes(message)) {
      return "pass";
    }
  };
}
