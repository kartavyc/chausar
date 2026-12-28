/**
 * What the desktop window's shell tells its page: a place to open, from a `chausar://open/...` link
 * or the menu bar. Anyone can make such a link, so only a path inside this app is followed: one
 * leading "/", never "//" or "/\", which a browser reads as another site.
 */
import { go } from "./router";

type Listen = (
  event: string,
  f: (e: { payload: unknown }) => void,
  options?: { target: string },
) => Promise<() => void>;
declare global {
  interface Window {
    __TAURI__?: { event?: { listen?: Listen } };
  }
}

/** The path to open, or nothing when it could lead anywhere but a screen of this app. */
export function placeIn(path: unknown): string | null {
  if (typeof path !== "string" || !/^\/(?![/\\])/.test(path)) return null;
  // Tabs and line breaks are dropped by the address parser, so "/\t/elsewhere" would be "//elsewhere".
  // oxlint-disable-next-line no-control-regex
  if (/[\u0000-\u001f\u007f\\]/.test(path)) return null;
  // Read against a stand-in site: anything that would leave it is not a place in the app.
  const base = "http://app.invalid";
  if (!URL.canParse(path, base)) return null;
  const url = new URL(path, base);
  return url.origin === base ? url.pathname + url.search : null;
}

export function listenToDesktop(beforeNavigate?: (to: string) => void) {
  // Only the primary desk follows a shell link. Secondary windows keep their own chat.
  const api = window.__TAURI__ as { webview?: { getCurrentWebview(): { label: string } } } | undefined;
  const label = api?.webview?.getCurrentWebview().label;
  if (label && label !== "main") return;
  const listen = window.__TAURI__?.event?.listen;
  if (!listen) return;
  void listen(
    "navigate",
    ({ payload }) => {
      const to = placeIn(payload);
      if (!to) return;
      beforeNavigate?.(to);
      go(to);
    },
    { target: "main" },
  );
}
