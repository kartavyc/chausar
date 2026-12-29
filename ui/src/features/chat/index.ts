import { MessageSquare, SquarePen, Users } from "lucide-react";
import { isMemberChat } from "./member-memory";
import { RecentSwitcher } from "./recent-switcher";
import { chatActions, newKey } from "./shortcuts";
import { t } from "@/i18n";
import { cleanText } from "@/features/agents/names";
import { defineFeature, finder } from "@/shell/feature";

export default defineFeature({
  id: "chat",
  title: "Chat",
  icon: MessageSquare,
  group: "top",
  order: 10,
  path: "/chat",
  keywords: ["conversation", "message", "talk", "ask"],
  needs: ["conversations.list", "messages.list", "messages.send"],
  routes: { "/chat": () => import("./screen"), "/chat/:id": () => import("./screen") },
  panels: {
    "agent-terminal": () => import("./agent-terminal"),
    conversation: () => import("./conversation-panel"),
    helpers: () => import("./helpers").then((m) => ({ default: m.HelperPanel })),
    "chat-panes": () => import("./workspace-panes"),
    "channel-settings": () => import("./channel-settings-panel"),
    "provider-helper": () => import("./provider-help-panel"),
    "chat-threads": () => import("./threads-panel"),
    run: () => import("./run-panel"),
  },
  Always: RecentSwitcher,
  commands: [
    {
      id: "chat.new",
      title: "New conversation",
      keywords: ["chat", "ask", "message"],
      icon: SquarePen,
      shortcut: "mod+shift+o",
      needs: ["conversations.create"],
      acceptsKey: newKey,
      run: ({ go }) => go("/chat/new"),
    },
    ...chatActions,
  ],
  find: [
    finder({
      title: "Channels",
      icon: Users,
      op: "conversations.list",
      input: () => ({ limit: 1000 }),
      hits: (out, text) =>
        out.flatMap((c) => {
          if (c.kind !== "group" || c.channel_id || c.state === "archived") return [];
          const title = cleanText(c.title) || t("New team chat");
          return title.toLowerCase().includes(text.toLowerCase())
            ? [{ id: c.id, title, to: `/chat/${c.id}` }]
            : [];
        }),
    }),
    finder({
      title: "Conversations",
      op: "conversations.list",
      input: () => ({ limit: 200 }),
      hits: (out, text) =>
        out
          .filter(
            (c) =>
              !isMemberChat(c) &&
              (c.kind !== "group" || c.channel_id) &&
              c.title.toLowerCase().includes(text.toLowerCase()),
          )
          .map((c) => ({ id: c.id, title: c.title || t("Conversation"), to: `/chat/${c.id}` })),
    }),
    finder({
      title: "Messages",
      op: "messages.search",
      last: true,
      input: (query) => ({ query, limit: 6 }),
      hits: (out) =>
        out.map((h) => ({
          id: h.message_id,
          title: h.conversation_title || t("Conversation"),
          sub: h.snippet.replaceAll(/[[\]]/g, ""),
          to: `/chat/${h.conversation_id}?message=${h.message_id}`,
        })),
    }),
  ],
});
