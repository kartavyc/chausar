import { AppWindow } from "lucide-react";
import { defineFeature } from "@/shell/feature";

/**
 * Local App Studio for declarative mini apps: isolated project folders, safe non-executable
 * preview, dedicated per-project conversation, version history and bounded local interaction tests.
 * Omitting `group` keeps the sidebar untouched; opened from Files or command search.
 */
export default defineFeature({
  id: "app-studio",
  title: "App Studio",
  icon: AppWindow,
  path: "/app-studio",
  keywords: ["app", "studio", "mini app", "prototype", "preview", "blueprint", "versions", "interactive"],
  needs: [
    "files.list",
    "files.read",
    "files.write",
    "files.versions",
    "conversations.create",
    "conversations.get",
    "messages.list",
    "messages.send",
  ],
  commands: [
    {
      id: "app-studio.open",
      title: "App Studio",
      keywords: ["mini app", "studio", "prototype", "preview"],
      icon: AppWindow,
      needs: ["files.list", "files.read"],
      run: ({ go }) => go("/app-studio"),
    },
  ],
  routes: {
    "/app-studio": () => import("./screen"),
    "/app-studio/:slug": () => import("./project"),
  },
});
