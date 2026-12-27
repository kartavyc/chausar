import { useEffect, useEffectEvent } from "react";
import { useCurrentServer, useWorkspace } from "@/engine";
import { type Server, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { isMac } from "@/kit/format";
import { comboOf, typing } from "@/kit/keys";
import { prefs } from "@/kit/prefs";
import { useStore } from "@/kit/store";
import { openComputerAgents } from "./open-computer";

export const local = (s: Server) => window.__CHAUSAR__?.url === s.url;
export function locationName(s: Server) {
  return local(s) ? t("This computer") : new URL(s.url).host;
}

/** No tokens in the labels or the destination URL. Only saved, canonical
 * machine addresses from the desktop can be expanded. */
function known(s: Server) {
  try {
    const u = new URL(s.url);
    return (
      !!s.token &&
      s.url === u.origin &&
      u.host === s.id &&
      (u.protocol === "https:" ||
        (u.protocol === "http:" && ["127.0.0.1", "[::1]", "localhost"].includes(u.hostname)))
    );
  } catch {
    return false;
  }
}

const modifiers = isMac ? "mod+ctrl+" : "mod+shift+";

// Keep one order for the chooser, keyboard help and switching. Resolving
// these labels never pings another computer or opens a connection.
export function useComputerBindings() {
  const list = useStore(servers).servers;
  const custom = useStore(prefs, (p) => p.shortcuts);
  if (typeof window === "undefined" || !window.__CHAUSAR__) return [];
  const visible = list.filter(known);
  if (visible.length < 2) return [];
  const taken = Object.values(custom);
  return visible
    .sort((a, b) => Number(local(b)) - Number(local(a)))
    .map((server, i) => {
      const chord = modifiers + (i + 1);
      // Older recorded bindings may have stored the shifted punctuation instead.
      const legacy = !isMac && taken.includes("mod+" + "!@#$%^&*("[i]);
      return { server, combo: i < 9 && !legacy && !taken.includes(chord) ? chord : undefined };
    });
}

/** Only a desktop's main window. A free-form input, file editor, prompt,
 * terminal or open sheet always keeps its own shortcuts. */
export function ComputerKeys() {
  const bindings = useComputerBindings();
  const here = useCurrentServer();
  const workspace = useWorkspace();
  const active = !!bindings.length;
  const press = useEffectEvent((e: KeyboardEvent) => {
    if (
      !e.ctrlKey ||
      e.altKey ||
      e.metaKey !== isMac ||
      e.shiftKey === isMac ||
      e.defaultPrevented ||
      e.repeat ||
      e.isComposing ||
      e.keyCode === 229
    )
      return;
    const number = /^(?:Digit|Numpad)([1-9])$/.exec(e.code)?.[1];
    if (!number) return;
    const to = bindings[Number(number) - 1];
    if (!to?.combo || Object.values(prefs.get().shortcuts).includes(comboOf(e))) return;
    const writing =
      e.target instanceof HTMLTextAreaElement && e.target.matches("#main textarea[data-message]");
    if (
      (typing(e.target) && !writing) ||
      document.hidden ||
      new URLSearchParams(location.search).has("panel") ||
      document.querySelector(
        '[role="dialog"]:not([data-state="closed"]),[role="alertdialog"],[role="menu"][data-state="open"],[data-chat-recording],[data-draft-busy],[data-shortcut-recording]',
      )
    )
      return;
    if (
      to.server.url === here.url ||
      openComputerAgents({ server: here, workspace: workspace.id }, to.server)
    )
      e.preventDefault();
  });
  useEffect(() => {
    if (!active) return;
    const key = (e: KeyboardEvent) => press(e);
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [active]);
  return null;
}
