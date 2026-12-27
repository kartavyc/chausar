import { MessagesSquare, Keyboard, Languages, Moon, Plus, Sun } from "lucide-react";
import { useOperations } from "@/engine";
import { isMac } from "@/kit/format";
import { typing, useShortcut } from "@/kit/keys";
import { prefs } from "@/kit/prefs";
import { useStore } from "@/kit/store";
import type { Command } from "./feature";
import { bindCommands, editingKey } from "./shortcuts";
import { useCan } from "./role";
import { features } from "./features";
import { openSearch, showActivity, ui } from "./layout";
import { back, forward, go } from "./router";

const own: Command[] = [
  {
    id: "search",
    title: "Search",
    shortcut: "mod+k",
    run: () => ui.set((v) => ({ ...v, search: v.search === false ? " " : false })),
  },
  { id: "do", title: "Find something to do", shortcut: "mod+shift+p", run: () => openSearch(">") },
  {
    id: "keys",
    title: "Keyboard shortcuts",
    icon: Keyboard,
    shortcut: "mod+/",
    run: () => ui.set((v) => ({ ...v, keys: true })),
  },
  {
    id: "sidebar",
    title: "Show or hide the sidebar",
    shortcut: "mod+b",
    run: () => prefs.set((p) => ({ ...p, sidebar: p.sidebar === "rail" ? "open" : "rail" })),
  },
  {
    id: "activity",
    title: "Quick switch",
    icon: MessagesSquare,
    keywords: ["agents and chats", "resume", "working", "active", "pinned", "recent", "waiting"],
    needs: ["runs.list", "agents.list", "conversations.list", "conversations.get", "messages.list"],
    run: showActivity,
  },
  { id: "back", title: "Back", shortcut: "mod+[", run: back },
  { id: "forward", title: "Forward", shortcut: "mod+]", run: forward },
  { id: "settings", title: "Settings", shortcut: "mod+,", run: () => go("/settings") },
  {
    id: "window",
    title: "Open this screen in a new window",
    icon: Plus,
    run: () => window.open(window.location.href, "_blank"),
  },
  {
    id: "light",
    title: "Light appearance",
    icon: Sun,
    keywords: ["theme"],
    run: () => prefs.set((p) => ({ ...p, theme: "light" })),
  },
  {
    id: "dark",
    title: "Dark appearance",
    icon: Moon,
    keywords: ["theme", "night"],
    run: () => prefs.set((p) => ({ ...p, theme: "dark" })),
  },
  {
    id: "language",
    title: "हिन्दी / English",
    icon: Languages,
    keywords: ["language", "hindi", "bhasha"],
    run: () => prefs.set((p) => ({ ...p, language: p.language === "hi" ? "en" : "hi" })),
  },
];

/** Everything that can be done from anywhere, with the person's own shortcuts applied. */
export function useCommands() {
  const { data: ops } = useOperations();
  const custom = useStore(prefs, (p) => p.shortcuts);
  const can = useCan();
  const all = [
    ...own,
    ...features.filter((f) => f.needs.every((n) => ops?.has(n))).flatMap((f) => f.commands ?? []),
  ];
  return bindCommands(
    all.filter((c) => !c.needs || c.needs.every((n) => ops?.has(n) && can(n))),
    custom,
    { mac: isMac, desktop: !!window.__CHAUSAR__ },
  );
}

/** Mount one per command so each shortcut is a hook of its own. */
export function CommandKey({ command }: { command: ReturnType<typeof useCommands>[number] }) {
  useShortcut(
    command.shortcut,
    (event) => command.run({ go, event }),
    true,
    (event) => {
      if (event.repeat || document.hidden) return false;
      // Only commands designed for an editor may interrupt it. Leave text
      // navigation, Option characters, AltGr and terminal input alone.
      if (typing(event.target)) {
        if (command.changed && command.shortcut && editingKey(command.shortcut, isMac)) return false;
        const composer =
          event.target instanceof Element &&
          event.target.matches("textarea[data-message], input[data-chat-find-input]");
        const palette = ["search", "do", "keys"].includes(command.id);
        if (
          !command.acceptsKey &&
          command.id !== "chat.screen" &&
          command.id !== "voice.field" &&
          !(palette && composer) &&
          !(command.id === "search" && ui.get().search !== false)
        )
          return false;
      }
      // A dialog owns its keystrokes, including sign-in, voice mode and shortcut recording.
      if (
        document.querySelector(
          '[role="dialog"]:not([data-state="closed"]), [role="alertdialog"], [role="menu"][data-state="open"], [data-shortcut-recording]',
        ) &&
        !(command.id === "search" && ui.get().search !== false)
      )
        return false;
      return (command.acceptsKey?.(event) ?? true) && (command.available?.() ?? true);
    },
  );
  return null;
}
