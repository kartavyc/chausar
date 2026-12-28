import { useEffect, useEffectEvent, useMemo } from "react";
import { workspaceHere } from "@/engine";
import { privateOnly, privateOrigin, usePrivateOnly } from "@/engine/network";
import { type Server, savedUnchanged, servers } from "@/engine/servers";
import { t } from "@/i18n";
import { isMac } from "@/kit/format";
import { typing } from "@/kit/keys";
import { computerPrefix } from "@/shell/shortcuts";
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
      // A host with separate logins requires an explicit choice. Never poll its other accounts.
      !s.login &&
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

const modifiers = computerPrefix(isMac);
export type ComputerBinding = { server: Server; combo?: string };

const available = (list: Server[], privateMode: boolean) =>
  list.filter((s) => known(s) && (!privateMode || privateOrigin(s.url)));

// Keep one order for the chooser, keyboard help and switching. Resolving
// these labels never pings another computer or opens a connection.
export function useComputerBindings(): ComputerBinding[] {
  const list = useStore(servers).servers;
  const privateMode = usePrivateOnly();
  return useMemo(() => {
    if (typeof window === "undefined" || !window.__CHAUSAR__) return [];
    const visible = available(list, privateMode);
    if (visible.length < 2) return [];
    return visible
      .sort((a, b) => Number(local(b)) - Number(local(a)))
      .map((server, i) => ({ server, combo: i < 9 ? modifiers + (i + 1) : undefined }));
  }, [list, privateMode]);
}

/** Move within the linked slots, keeping This computer first and leaving blocked entries in place. */
export function moveComputer(id: string, beside: string) {
  const saved = servers.get();
  if (!savedUnchanged(saved)) return false;
  const linked = available(saved.servers, privateOnly()).filter((s) => !local(s));
  const from = linked.findIndex((s) => s.id === id);
  const to = linked.findIndex((s) => s.id === beside);
  if (from < 0 || to < 0 || from === to) return false;
  const [moved] = linked.splice(from, 1);
  linked.splice(to, 0, moved!);
  const slots = new Set(linked);
  let index = 0;
  servers.set({ ...saved, servers: saved.servers.map((s) => (slots.has(s) ? linked[index++]! : s)) });
  return true;
}

export function switchComputer(here: Server, to: Server) {
  return here.url === to.url || openComputerAgents({ server: here, workspace: workspaceHere(here.id) }, to);
}

/** Only a desktop's main window. A free-form input, file editor, prompt,
 * terminal or open sheet always keeps its own shortcuts. */
export function useComputerKeys(here: Server | null, bindings: ComputerBinding[], enabled: boolean) {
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
    const to = bindings.find((item) => item.combo === modifiers + number);
    if (!to?.combo) return;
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
    if (here && switchComputer(here, to.server)) e.preventDefault();
  });
  useEffect(() => {
    if (!enabled) return;
    const key = (e: KeyboardEvent) => press(e);
    window.addEventListener("keydown", key);
    return () => window.removeEventListener("keydown", key);
  }, [enabled]);
}
