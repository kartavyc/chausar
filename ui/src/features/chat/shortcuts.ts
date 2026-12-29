import { ArrowDown, ArrowUp, Search, SquarePen } from "lucide-react";
import { canPickScreen } from "@/shell/screen-picker";
import { isMac } from "@/kit/format";
import { typing } from "@/kit/keys";
import type { Command } from "@/shell/feature";

// Use the same links as the on-screen list, so pins, filters, access and ordering
// cannot diverge. A side-panel conversation is never a keyboard target here.
const ready = () =>
  !new URLSearchParams(location.search).has("panel") && !document.querySelector("[data-chat-recording]");
const editor = () =>
  document.querySelector<HTMLTextAreaElement>("#main [data-chat-main] textarea[data-message]");
const find = () => document.querySelector<HTMLButtonElement>("#main [data-find-chat]");
export function focusList() {
  const link =
    document.querySelector<HTMLElement>('#main [data-chat-link][aria-current="page"]') ??
    document.querySelector<HTMLElement>("#main [data-chat-link]");
  if (!ready()) return false;
  if (!link?.getClientRects().length) {
    const toggle = document.querySelector<HTMLButtonElement>(
      '#main [data-chat-history][aria-expanded="false"]',
    );
    if (!toggle?.getClientRects().length) return false;
    toggle.click();
    return true;
  }
  link.focus();
  return true;
}
const outsideText = (e: KeyboardEvent) => !typing(e.target);
// Home also has a draft-preserving composer. Leave unrelated inputs alone.
export const newKey = (e: KeyboardEvent) =>
  ready() &&
  (outsideText(e) ||
    (e.target instanceof HTMLTextAreaElement && e.target.matches("#main textarea[data-message]")));
function beside(direction: 1 | -1) {
  const rows = Array.from(document.querySelectorAll<HTMLAnchorElement>("#main a[data-chat-link]")).filter(
    (el) => el.getClientRects().length,
  );
  const i = rows.findIndex((row) => row.hasAttribute("aria-current"));
  if (!rows.length || (rows.length === 1 && i === 0)) return;
  return rows[
    i === -1 ? (direction === 1 ? 0 : rows.length - 1) : (i + direction + rows.length) % rows.length
  ];
}
const step = (direction: 1 | -1): Command => ({
  id: direction === 1 ? "chat.next" : "chat.previous",
  title: direction === 1 ? "Next conversation" : "Previous conversation",
  scope: "In Chat",
  keywords: ["chat", "switch", "thread"],
  icon: direction === 1 ? ArrowDown : ArrowUp,
  shortcut: direction === 1 ? "alt+shift+down" : "alt+shift+up",
  available: () => ready() && !!beside(direction),
  acceptsKey: outsideText,
  run: () => beside(direction)?.click(),
});
export const recentEvent = "chausar:recent-chats";
export const showRecent = (step: 1 | -1 = 1, event?: KeyboardEvent) => {
  const held = !!event?.ctrlKey && event.key === "Tab" && !event.metaKey && !event.altKey;
  window.dispatchEvent(new CustomEvent(recentEvent, { detail: { step, held } }));
};
const recent = (step: 1 | -1): Command => ({
  id: step === 1 ? "chat.recent" : "chat.recentReverse",
  title: step === 1 ? "Recent chats" : "Recent chats in reverse",
  keywords: ["switch", "last chat", "conversation"],
  needs: ["conversations.list", "conversations.get", "messages.list"],
  // Browser tabs keep their native bindings. On Mac, use physical Control, never Command.
  shortcut:
    typeof window !== "undefined" && window.__CHAUSAR__
      ? [isMac ? "ctrl" : "mod", ...(step === -1 ? ["shift"] : []), "tab"].join("+")
      : undefined,
  available: () => ready() && !document.querySelector("[data-draft-busy]"),
  acceptsKey: newKey,
  run: ({ event }) => showRecent(step, event),
});
// Only first-party plain editors opt in. Never infer eligibility from labels or values.
export function dictationHere(el: Element | null = document.activeElement) {
  if (
    !(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) ||
    !el.hasAttribute("data-voice-editor") ||
    !el.isConnected ||
    el.readOnly ||
    el.disabled ||
    (el.autocomplete && el.autocomplete !== "off") ||
    (el.type !== "text" && el.type !== "textarea")
  )
    return;
  return el.parentElement?.querySelector<HTMLButtonElement>("[data-voice-field]");
}
// Screen selection is a focused-composer command only. The global desktop
// opt-in lives in Settings and opens an independent, blank local window.
function screenSelection() {
  const field = document.activeElement;
  if (
    !(field instanceof HTMLTextAreaElement) ||
    !field.matches("textarea[data-message]:not([data-draft-busy]):not([data-chat-recording])")
  )
    return;
  return field
    .closest("[data-screen-composer]")
    ?.querySelector<HTMLButtonElement>("button[data-screen-selection]:not(:disabled)");
}
const screenCommand: Command = {
  id: "chat.screen",
  title: "Ask about screen",
  scope: "In Chat",
  shortcut: "mod+shift+s",
  available: () => !!screenSelection(),
  run: () => screenSelection()?.click(),
};
export const chatActions: Command[] = [
  ...(canPickScreen() ? [screenCommand] : []),
  {
    id: "voice.field",
    title: "Dictate into this field",
    shortcut: "mod+shift+y",
    keywords: ["speech", "microphone", "voice"],
    needs: ["voice.local_status", "voice.hear_local"],
    available: () => !!dictationHere(),
    run: () => dictationHere()?.click(),
  },
  recent(1),
  recent(-1),
  step(-1),
  step(1),
  {
    id: "chat.focus",
    title: "Focus message box",
    scope: "In Chat",
    keywords: ["chat", "composer", "reply", "write"],
    icon: SquarePen,
    shortcut: "mod+i",
    available: () => ready() && !!editor(),
    acceptsKey: outsideText,
    run: () => editor()?.focus(),
  },
  {
    id: "chat.find",
    title: "Find in this conversation",
    scope: "In Chat",
    keywords: ["chat", "messages", "search"],
    icon: Search,
    shortcut: typeof window !== "undefined" && window.__CHAUSAR__ ? "mod+f" : "alt+shift+f",
    needs: ["messages.search"],
    available: () => ready() && !!find(),
    acceptsKey: (e) =>
      newKey(e) ||
      (ready() && e.target instanceof HTMLInputElement && e.target.hasAttribute("data-chat-find-input")),
    run: () => find()?.click(),
  },
];
