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

export type Server = {
  id: string;
  name: string;
  url: string;
  token: string;
  /** Only for a desktop address with explicitly separated logins. */
  login?: { key: string; number: number };
};
type Saved = { servers: Server[]; current: string | null };
declare global {
  interface Window {
    __CHAUSAR_NATIVE__?: boolean;
    __CHAUSAR_RELINK__?: (link: NonNullable<Window["__CHAUSAR__"]>) => void;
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

const savedKey = "chausar.servers";
const windowKey = "chausar.window-login";
export const servers = store<Saved>(savedKey, { servers: [], current: null });
const inShell = () => Boolean(window.__CHAUSAR__);
const same = (a: Server, b: Server) => a.id === b.id && a.url === b.url && a.token === b.token;

// An invitation may stay open across a change in another window. Check disk too,
// before the storage event has reached this window. Never restore a forgotten key.
export function savedUnchanged(saved: Saved) {
  try {
    const raw = localStorage.getItem(savedKey);
    if (!raw) {
      // The injected desktop login also works when storage is unavailable.
      const host = window.__CHAUSAR__;
      return saved.servers.every((s) => host?.url === s.url && host.token === s.token);
    }
    const other = JSON.parse(raw) as Saved;
    return other.current === saved.current && JSON.stringify(other.servers) === JSON.stringify(saved.servers);
  } catch {
    return false;
  }
}

// A chat can move just this desktop window to a saved computer. A history
// entry or a computer shortcut may never choose between separate logins.
export const windowComputer = store<{ selected?: Server; disconnected?: boolean }>(null, {});
export function selectComputer(server: Server) {
  const saved = servers.get();
  const target = saved.servers.find((s) => same(s, server));
  if (!inShell() || !target || !canConnect(target.url) || !savedUnchanged(saved)) return false;
  if (target.login) return currentServer(saved)?.login?.key === target.login.key;
  windowComputer.set({ selected: target });
  return true;
}

let previous = servers.get();
servers.subscribe(() => {
  const before = previous;
  const next = servers.get();
  previous = next;
  const choice = windowComputer.get();
  if (choice.disconnected) return;
  const prior = choice.selected ?? before.servers.find((s) => s.id === before.current);
  if (!prior) return;
  const live = next.servers.find((s) => same(s, prior));
  // Keep the original window on the exact login it already had when another
  // window adds a second one. Removal must not open a sibling or the host.
  if (live?.login && !choice.selected?.login) windowComputer.set({ selected: live });
  else if (prior.login && live?.login?.key !== prior.login.key) windowComputer.set({ disconnected: true });
  else if (choice.selected && !live) windowComputer.set({ disconnected: true });
});

export type Link = { url: string; token: string; name?: string };
export function isOwnComputer(url: string) {
  // Only our own engine is "This computer". Another one here could be anybody's program.
  const ours = url === here() || url === window.__CHAUSAR__?.url;
  return ours && /^(localhost|127\.0\.0\.1|\[::1\])$/.test(new URL(url).hostname);
}

export function loginsAt(saved: Saved, origin: string) {
  const host = idOf(origin);
  return saved.servers.filter((s) => URL.canParse(s.url) && idOf(s.url) === host);
}

export function canSeparate(origin: string, existing: Server[]) {
  const host = window.__CHAUSAR__;
  return (
    !!host &&
    host.platform === "desktop" &&
    !window.__CHAUSAR_TRAY_WINDOW__ &&
    new URLSearchParams(window.location.search).get("compact") !== "1" &&
    idOf(host.url) !== idOf(origin) &&
    existing.length > 0 &&
    existing.every((s) => s.url === origin && s.token !== host.token) &&
    canConnect(origin)
  );
}

function separate(link: Link, number: number, id?: string): Server {
  const key = crypto.randomUUID();
  return {
    id: id ?? "login/" + key,
    url: link.url,
    token: link.token,
    name: idOf(link.url),
    login: { key, number },
  };
}

/** Only an explicitly reviewed invitation can create another saved identity. */
export function addSeparateLogin(link: Link, reviewed: Saved) {
  const existing = loginsAt(reviewed, link.url);
  if (
    !savedUnchanged(reviewed) ||
    !canSeparate(link.url, existing) ||
    !link.token ||
    reviewed.servers.some((s) => s.token === link.token)
  )
    return false;
  const number = 1 + Math.max(...existing.map((s) => s.login?.number ?? 1));
  const added = separate(link, number);
  // Preserve the first login's workspace and drafts. Only the chooser can
  // activate these credentials, never the shared default or the computer rail.
  const list = reviewed.servers.map((s) => (existing.includes(s) && !s.login ? separate(s, 1, s.id) : s));
  const saved = {
    servers: [...list, added],
    current: existing.some((s) => s.id === reviewed.current) ? null : reviewed.current,
  };
  servers.set(saved);
  return openServer(added);
}

export function addServer(s: Link, open = true): Server {
  const url = new URL(s.url).origin;
  const host = idOf(url);
  const saved = servers.get();
  const group = loginsAt(saved, url).filter((x) => x.login);
  const native = window.__CHAUSAR__;
  const own = native?.url === url && native.token === s.token;
  const match = !own && group.find((x) => x.url === url && x.token === s.token);
  if (match) {
    if (open) openServer(match);
    return match;
  }
  const primary = group.find((x) => x.login?.number === 1);
  const server: Server =
    group.length && !own
      ? separate({ url, token: s.token }, 1)
      : {
          id: host,
          url,
          token: s.token,
          name: s.name || (isOwnComputer(url) ? "This computer" : host),
        };
  // A delayed ordinary update must not restore another window's removed login.
  if (saved.servers.some((x) => x.login) && !savedUnchanged(saved)) throw new Error("Saved logins changed");
  const replaced = primary?.id ?? host;
  servers.set({
    current: open && !server.login ? server.id : saved.current,
    // Reconnecting or renaming a saved computer must not renumber shortcuts.
    servers: saved.servers.some((x) => x.id === replaced)
      ? saved.servers.map((x) => (x.id === replaced ? server : x))
      : [...saved.servers, server],
  });
  if (open && server.login) openServer(server);
  else if (open) windowComputer.set({});
  return server;
}

export function loginStillSaved(server: Pick<Server, "url" | "id" | "token"> & { login?: { key: string } }) {
  const host = window.__CHAUSAR__;
  if (!host) return true;
  if (host.url === server.url) return !server.login && host.token === server.token;
  if (host.token === server.token) return false;
  try {
    const disk = JSON.parse(localStorage.getItem(savedKey) ?? "null") as Saved | null;
    return !!disk?.servers.some(
      (s) =>
        s.id === server.id &&
        s.url === server.url &&
        s.token === server.token &&
        s.login?.key === server.login?.key,
    );
  } catch {
    return false;
  }
}

function findSaved(target: string | Server) {
  const saved = servers.get();
  const server = saved.servers.find((s) => (typeof target === "string" ? s.id === target : same(s, target)));
  return server && (!inShell() || savedUnchanged(saved)) ? server : undefined;
}

export function removeServer(target: string | Server) {
  const removed = findSaved(target);
  if (!removed) return;
  servers.set((v) => {
    const left = v.servers.filter((s) => s.id !== removed.id);
    return {
      servers: left,
      current: v.current === removed.id ? (left.find((s) => !s.login)?.id ?? null) : v.current,
    };
  });
}

/** Use a fresh document for an identity change. Only a random, window-local
 * selection survives, never an old chat, action, search or approval. */
export function openServer(target: string | Server) {
  const s = findSaved(target);
  if (!s || !canConnect(s.url)) return false;
  if (s.login) {
    if (!canSeparate(s.url, [s])) return false;
    try {
      sessionStorage.setItem(windowKey, s.login.key);
      window.location.replace("/");
      return true;
    } catch {
      return false;
    }
  }
  visit(s);
  return true;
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

// The native initialization script lives for the lifetime of a webview. Its
// original port can belong to somebody else by the time the document returns.
export async function refreshDesktop() {
  if (!window.__CHAUSAR_NATIVE__) return;
  const bridge = window.__TAURI__ as { core: { invoke(name: "engine"): Promise<Link> } } | undefined;
  if (!bridge) throw new Error("Desktop connection unavailable");
  const { url, token } = await bridge.core.invoke("engine");
  window.__CHAUSAR__ = { ...window.__CHAUSAR__, url, token, platform: "desktop", name: "This computer" };
}

export function recovering() {
  const { pathname, search } = window.location;
  return (
    !!window.__CHAUSAR__ && pathname === "/" && (search === "?recover=1" || search === "?compact=1&recover=1")
  );
}

export function boot({ windowOnly = false } = {}) {
  // Earlier built-in pages kept private health and approval snapshots here.
  for (const key of ["health", "approvals"]) localStorage.removeItem("chausar.cache." + key);
  if (!inShell()) takePaired();
  if (window.__CHAUSAR__) {
    // Opening the dock must not move a remote workspace back to this computer.
    const dock = new URLSearchParams(window.location.search).get("compact") === "1";
    // A blocked choice still belongs to the other window. Opening the dock
    // must not make its workspace path resolve on a different engine.
    let login: string | null = null;
    try {
      if (!windowOnly && !dock) login = sessionStorage.getItem(windowKey);
    } catch {
      // No separate login can be selected without window storage.
    }
    const host = addServer(
      window.__CHAUSAR__,
      !recovering() && !login && !windowOnly && (!dock || !selectedServer(servers.get())),
    );
    // A shared default belongs to another window. A recovery URL never
    // chooses a remote login or inherits its route, even in the dock.
    if (recovering()) windowComputer.set({ disconnected: true });
    else if (windowOnly) selectComputer(host);
    if (login) {
      const selected = servers.get().servers.find((s) => s.login?.key === login);
      windowComputer.set(
        selected && idOf(selected.url) !== idOf(host.url) ? { selected } : { disconnected: true },
      );
    }
    window.__CHAUSAR_RELINK__ = (link) => {
      const prior = window.__CHAUSAR__;
      const saved = servers.get();
      const active = selectedServer(saved);
      if (!prior || (prior.url === link.url && prior.token === link.token)) return;
      const following = active?.url === prior.url && active.token === prior.token;
      window.__CHAUSAR__ = link;
      // Never reload a remote desk, change the shared default or write a
      // stale copy of a login removed in another window.
      if (!savedUnchanged(saved)) {
        if (following) windowComputer.set({ disconnected: true });
        return;
      }
      const replacement = addServer(link, false);
      if (following) selectComputer(replacement);
    };
    windowComputer.subscribe(() => {
      const { selected, disconnected } = windowComputer.get();
      // A reload after forgetting a login must not apply its address to the host.
      const key = disconnected ? "disconnected" : selected?.login?.key;
      try {
        if (key) sessionStorage.setItem(windowKey, key);
        else sessionStorage.removeItem(windowKey);
      } catch {
        // A window that cannot persist its choice can still disconnect.
      }
    });
    // A cached page can miss both storage events and a later choice in this window.
    window.addEventListener("pagehide", (event) => {
      if (event.persisted) document.documentElement.hidden = true;
    });
    window.addEventListener("pageshow", (event) => {
      if (!event.persisted) return;
      try {
        const { selected, disconnected } = windowComputer.get();
        const key = disconnected ? "disconnected" : (selected?.login?.key ?? null);
        if (sessionStorage.getItem(windowKey) !== key || !savedUnchanged(servers.get()))
          return window.location.replace("/");
        document.documentElement.hidden = false;
      } catch {
        window.location.replace("/");
      }
    });
    window.addEventListener("storage", (event) => {
      if (event.key === null && event.storageArea === localStorage) window.location.replace("/");
    });
  }
  if (recovering()) return;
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
  const own = v.servers.find((s) => !s.login && s.url === here()) ?? null;
  if (!inShell()) return own;
  const { selected, disconnected } = windowComputer.get();
  if (disconnected) return null;
  if (selected) return v.servers.find((s) => same(s, selected)) ?? null;
  return v.servers.find((s) => !s.login && s.id === v.current) ?? own;
}
