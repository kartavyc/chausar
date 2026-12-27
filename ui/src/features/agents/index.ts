import { ComputerKeys } from "./computer-keys";
import { Bot, UserPlus } from "lucide-react";
import { typing } from "@/kit/keys";
import { t } from "@/i18n";
import { defineFeature, finder } from "@/shell/feature";

export default defineFeature({
  id: "agents",
  Always: ComputerKeys,
  title: "Agents",
  icon: Bot,
  group: "setup",
  order: 0,
  path: "/agents",
  keywords: ["team", "assistant", "employee", "hire", "skills", "memory", "autonomy"],
  needs: ["agents.list", "agents.create"],
  routes: {
    "/agents": () => import("./screen"),
    "/agents/known": () => import("./known"),
    "/agents/:id": () => import("./agent"),
  },
  panels: { agent: () => import("./agent-panel") },
  commands: [
    {
      id: "agents.new",
      title: "New agent",
      shortcut: "mod+shift+e",
      needs: ["agents.create"],
      acceptsKey: (e) =>
        !typing(e.target) && !document.querySelector("[data-chat-recording],[data-draft-busy]"),
      keywords: ["hire", "assistant", "create"],
      icon: UserPlus,
      run: ({ go }) => go("/agents?new=1"),
    },
    {
      id: "agents.stop_all",
      title: "Stop everything agents are doing",
      keywords: ["halt", "cancel", "emergency", "kill", "all"],
      needs: ["runs.stop", "runs.list"],
      shortcut: "alt+shift+s",
      acceptsKey: (e) => !typing(e.target) && !document.querySelector("[data-chat-recording]"),
      run: ({ go }) => go("/agents?stop=1"),
    },
  ],
  find: [
    finder({
      title: "Agents",
      op: "agents.list",
      input: () => ({}),
      hits: (out, text) =>
        out
          .filter((a) => `${a.name} ${a.role ?? ""}`.toLowerCase().includes(text.toLowerCase()))
          .map((a) => ({ id: a.id, title: a.name, sub: a.role ?? t("Agent"), to: `/agents/${a.id}` })),
    }),
  ],
});
