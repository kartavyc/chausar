import { ToolQuestions } from "./tool-questions";
import { Plug } from "lucide-react";
import { defineFeature } from "@/shell/feature";

/** Accounts and services Chausar works through, found by what you want to do. */
export default defineFeature({
  id: "connections",
  title: "Connections",
  icon: Plug,
  group: "setup",
  path: "/connections",
  Always: ToolQuestions,
  keywords: ["connect", "account", "integration", "sign in", "gmail", "whatsapp", "mcp", "api key"],
  needs: ["connectors.list", "connections.start", "connections.finish"],
  routes: { "/connections": () => import("./screen") },
  panels: { connector: () => import("./connector-panel"), mcp: () => import("./server-panel") },
});
