import { canConnect } from "./network";
import { invitation } from "./invitation";
import { chatLinkParameter } from "./chat-link";
/**
 * Which engines this device knows and how it proves itself. A token reaches us three ways: the
 * desktop shell sets it on `window`, the engine's own link carries it in the URL fragment (never
 * sent to a server, removed from the address bar at once), or pairing returns it.
 *
 * Whoever runs an engine sees everything typed into it, so a link alone never switches to another.
 */
import { store } from "@/kit/store";

export type Server = { id: string; name: string; url: string; token: string };
type Saved = { servers: Server[]; current: string | null };
declare global {
  interface Window {
    __CHAUSAR__?: {
      url: string;
      token: string;
      name?: string;
      platform?: string;
      chatTrustHome?: readonly number[] | null;
    };
  }
}

const here = () => window.location.origin;
const idOf = (url: string) => new URL(url).host;

export const servers = store<Saved>("chausar.servers", { servers: [], current: null });

// A chat can move just this desktop window to a saved computer. Do not
// move the dock or another window that may have a different unsent draft.
export const windowComputer = store<{ selected?: Server }>(null, {});
export function selectComputer(server: Server) {
  if (
    !inShell() ||
    !canConnect(server.url) ||
    !servers.get().servers.some((s) => s.id === server.id && s.url === server.url && s.token === server.token)
  )
    return false;
  windowComputer.set({ selected: server });
  return true;
}
servers.subscribe(() => {
  const choice = windowComputer.get().selected;
  if (
    choice &&
    !servers.get().servers.some((s) => s.id === choice.id && s.url === choice.url && s.token === choice.token)
  )
    windowComputer.set({});
});

export type Link = { url: string; token: string; name?: string };
export function isOwnComputer(url: string) {
  // Only our own engine is "This computer". Another one here could be anybody's program.
  const ours = url === here() || url === window.__CHAUSAR__?.url;
  return ours && /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname);
}

export function addServer(s: Link, open = true): Server {
  const url = new URL(s.url).origin;
  const server = {
    id: idOf(url),
    url,
    token: s.token,
    name: s.name || (isOwnComputer(url) ? "This computer" : idOf(url)),
  };
  servers.set((v) => ({
    current: open ? server.id : v.current,
    // Reconnecting or renaming a saved computer must not renumber shortcuts.
    servers: v.servers.some((x) => x.id === server.id)
      ? v.servers.map((x) => (x.id === server.id ? server : x))
      : [...v.servers, server],
  }));
  if (open && windowComputer.get().selected) windowComputer.set({});
  return server;
}
export function removeServer(id: string) {
  servers.set((v) => {
    const left = v.servers.filter((s) => s.id !== id);
    return { servers: left, current: v.current === id ? (left[0]?.id ?? null) : v.current };
  });
}
/** The desktop window shows its own pages and may talk to several engines from there. */
const inShell = () => Boolean(window.__CHAUSAR__);
/**
 * Switch to another engine. A browser page only ever talks to the engine it came from, so there the
 * other one is opened at its own address, where the address bar says whose it is.
 */
export function openServer(id: string) {
  const s = servers.get().servers.find((x) => x.id === id);
  if (s) visit(s);
}
function visit(s: Link) {
  if (!canConnect(s.url)) return;
  const stay = inShell() || s.url === here();
  addServer(s, stay);
  if (!stay) window.location.assign(`${s.url}/#token=${encodeURIComponent(s.token)}`);
}

/** Another engine that a link asked for. Nothing is sent to it until the person agrees. */
export const asked = store<{ link: Link | { url: string; pair: string } | null }>(null, { link: null });

/** A link from "Add a device". Its page trades the code in it for this device's own key. */
export function takePairLink(url: URL): boolean {
  if (!invitation(url.href)) return false;
  if (!inShell() && url.origin === here()) window.location.assign(url);
  else asked.set({ link: { url: url.origin, pair: url.href } });
  return true;
}
/** The engine and key in a link, or nothing when it has no key or no web address. */
export function readLink(href: string): Link | null {
  const url = new URL(href);
  const p = new URLSearchParams(url.hash.slice(1));
  const token = p.get("token");
  const to = p.get("server") ?? url.origin;
  if (!token || !URL.canParse(to) || !/^https?:$/.test(new URL(to).protocol)) return null;
  return { url: new URL(to).origin, token };
}

/**
 * Take the key from a link such as `#token=...`. Anyone can send a link, so only one for the engine
 * this page came from is used as it is. A link to any other engine is put to the person first.
 */
export function takeLink(href = window.location.href): "taken" | "asks" | null {
  const link = readLink(href);
  if (!link) return null;
  if (canConnect(link.url) && (link.url === here() || link.url === window.__CHAUSAR__?.url)) {
    addServer(link);
    return "taken";
  }
  asked.set({ link });
  return "asks";
}
export function answerAsked(yes: boolean) {
  const { link } = asked.get();
  asked.set({ link: null });
  if (!link || !yes || !canConnect(link.url)) return;
  if ("pair" in link) {
    // Desktop opens the in-app review. Never navigate its webview to a pairing page.
    if (!inShell()) window.location.assign(link.pair);
  } else visit(link);
}

/** The engine's own pairing page (`/pair`) leaves the new device's key here and then opens the app. */
const PAIRED = "chausar.token";
function takePaired() {
  const token = localStorage.getItem(PAIRED);
  if (token) addServer({ url: here(), token });
  localStorage.removeItem(PAIRED);
}

export function boot({ windowOnly = false } = {}) {
  // Earlier built-in pages kept private health and approval snapshots here.
  for (const key of ["health", "approvals"]) localStorage.removeItem("chausar.cache." + key);
  takePaired();
  if (window.__CHAUSAR__) {
    // Opening the dock must not move a remote workspace back to this computer.
    const dock = new URLSearchParams(window.location.search).get("compact") === "1";
    // A blocked choice still belongs to the other window. Opening the dock
    // must not make its workspace path resolve on a different engine.
    const host = addServer(window.__CHAUSAR__, !windowOnly && (!dock || !selectedServer(servers.get())));
    if (windowOnly) selectComputer(host);
  }
  // Out of the address bar and the history at once, whatever comes of it.
  if (new URLSearchParams(window.location.search).has(chatLinkParameter)) {
    // A shared chat address can only refer to an existing login.
    if (window.location.hash)
      window.history.replaceState(
        window.history.state,
        "",
        window.location.pathname + window.location.search,
      );
  } else if (takeLink()) window.history.replaceState(window.history.state, "", window.location.pathname);
  if (!inShell()) protectOtherTabs();
}

/** Signing in on the same origin also replaces the login of every other tab. Do not reopen a
 * previous person's dashboard, chat, search term or confirmation under the new identity. */
function protectOtherTabs() {
  const first = currentServer(servers.get())?.token;
  if (!first) return;
  function leave() {
    document.documentElement.hidden = true;
    window.location.replace("/");
  }
  servers.subscribe(() => {
    if (currentServer(servers.get())?.token !== first) leave();
  });
  // A page restored by the browser may have missed storage events while it was frozen.
  window.addEventListener("pagehide", (event) => {
    if (event.persisted) document.documentElement.hidden = true;
  });
  window.addEventListener("pageshow", (event) => {
    if (!event.persisted) return;
    try {
      const current = JSON.parse(localStorage.getItem("chausar.servers") ?? "null") as Saved | null;
      if (!current || currentServer(current)?.token !== first) return leave();
      document.documentElement.hidden = false;
    } catch {
      leave();
    }
  });
  window.addEventListener("storage", (event) => {
    if (event.key === null && event.storageArea === localStorage) leave();
  });
}

/** In a browser, always the engine the page came from, whatever was saved or asked for. */
export function currentServer(v: Saved): Server | null {
  const selected = selectedServer(v);
  return selected && canConnect(selected.url) ? selected : null;
}

function selectedServer(v: Saved): Server | null {
  const own = v.servers.find((s) => s.url === here()) ?? null;
  if (!inShell()) return own;
  const choice = windowComputer.get().selected;
  const hereOnly =
    choice && v.servers.find((s) => s.id === choice.id && s.url === choice.url && s.token === choice.token);
  return hereOnly ?? v.servers.find((s) => s.id === v.current) ?? own;
}
