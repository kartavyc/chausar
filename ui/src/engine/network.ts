import { useSyncExternalStore } from "react";

// Separate from general preferences. An old window saving its theme must never
// overwrite a newer routing decision. Read again at each send, even before the
// storage event from another desktop window has arrived.
const key = "chausar.desktop.privateOnly";
const desktop = () => typeof window !== "undefined" && !!window.__CHAUSAR__;

export function privateOnly() {
  if (!desktop()) return false;
  try {
    const mode = localStorage.getItem(key);
    return mode !== null && mode !== "off";
  } catch {
    return true;
  }
}

// Accept only a canonical origin. A name (even .local) may resolve differently
// on the next connection. A private address never relaxes TLS for a LAN peer.
export function privateOrigin(origin: string) {
  try {
    const url = new URL(origin);
    if (url.origin !== origin || !["http:", "https:"].includes(url.protocol)) return false;
    const ip = url.hostname;
    if (ip === "127.0.0.1" || ip === "[::1]") return true;
    if (url.protocol !== "https:") return false;
    if (ip.startsWith("[")) return /^\[f[cd][a-f0-9]{2}:/.test(ip);
    if (!/^\d+\.\d+\.\d+\.\d+$/.test(ip)) return false;
    const [a, b = 0] = ip.split(".").map(Number);
    return (
      a === 10 ||
      (a === 172 && b >= 16 && b <= 31) ||
      (a === 192 && b === 168) ||
      (a === 100 && b >= 64 && b <= 127) // Shared address space used by private overlays.
    );
  } catch {
    return false;
  }
}

export const canConnect = (origin: string) => !privateOnly() || privateOrigin(origin);

let publicRequests = new AbortController();
const listeners = new Set<() => void>();
export function onNetworkChange(listener: () => void) {
  listeners.add(listener);
  return () => void listeners.delete(listener);
}
function changed() {
  if (privateOnly()) {
    publicRequests.abort();
    publicRequests = new AbortController();
  }
  for (const listener of listeners) listener();
}
if (typeof window !== "undefined") {
  window.addEventListener("storage", (e) => {
    if (e.key === key || e.key === null) changed();
  });
  window.addEventListener("pageshow", changed);
}

export function usePrivateOnly() {
  return useSyncExternalStore(onNetworkChange, privateOnly, privateOnly);
}

export function setPrivateOnly(enabled: boolean) {
  if (!desktop()) return false;
  try {
    localStorage.setItem(key, enabled ? "on" : "off");
  } catch {
    return false;
  }
  changed();
  return privateOnly() === enabled;
}

// Private mode uses fetch even for uploads: XHR can follow a redirect with the
// original file body. A policy change also stops outstanding public requests.
export async function engineFetch(origin: string, path: string, options: RequestInit = {}) {
  if (!path.startsWith("/") || new URL(origin + path).origin !== origin || !canConnect(origin))
    throw new Error("route");
  if (!desktop()) return fetch(origin + path, options);
  const signal = privateOrigin(origin)
    ? options.signal
    : AbortSignal.any([publicRequests.signal, ...(options.signal ? [options.signal] : [])]);
  return fetch(origin + path, {
    ...options,
    signal,
    credentials: "omit",
    redirect: "error",
    referrerPolicy: "no-referrer",
  });
}
