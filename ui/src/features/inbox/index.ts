import { Inbox } from "lucide-react";
import { inUse } from "@/shell/feature";
import { defineFeature } from "@/shell/feature";

/** Conversations with customers and contacts across every connected channel. */
export default defineFeature({
  id: "inbox",
  title: "Inbox",
  icon: Inbox,
  group: "top",
  order: 20,
  path: "/inbox",
  keywords: ["messages", "email", "whatsapp", "telegram", "customers", "reply", "conversations"],
  needs: ["inbox.threads", "inbox.thread", "inbox.send"],
  inUse: inUse("inbox.threads", { limit: 1 }, (v) => v.length > 0),
  routes: { "/inbox": () => import("./screen") },
});
