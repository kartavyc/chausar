import { CountVisits } from "@/features/privacy/visits";
import { Settings } from "lucide-react";
import { defineFeature } from "@/shell/feature";

export default defineFeature({
  id: "settings",
  title: "Settings",
  icon: Settings,
  Always: CountVisits,
  path: "/settings",
  keywords: [
    "preferences",
    "options",
    "theme",
    "language",
    "backup",
    "devices",
    "ai",
    "model",
    "key",
    "server",
  ],
  needs: ["workspaces.list"],
  routes: { "/settings": () => import("./screen"), "/settings/:section": () => import("./screen") },
  commands: [
    {
      id: "settings.privacy",
      title: "Privacy",
      keywords: ["previews", "privacy", "screen", "local", "drafts", "meetings", "storage", "notices"],
      run: ({ go }) => go("/settings/privacy"),
    },
    {
      id: "settings.ai",
      title: "Connect an AI",
      keywords: ["provider", "model", "codex", "claude", "openai", "key"],
      needs: ["providers.list"],
      run: ({ go }) => go("/settings/ai"),
    },
    {
      id: "settings.device",
      title: "Connect a phone or another computer",
      keywords: ["pair", "qr", "device", "mobile"],
      needs: ["devices.pair_start"],
      run: ({ go }) => go("/settings/devices"),
    },
    {
      id: "settings.backup",
      title: "Back up or export",
      keywords: ["download", "data", "import", "move", "diagnostics"],
      needs: ["system.backup"],
      run: ({ go }) => go("/settings/data"),
    },
    {
      id: "settings.servers",
      title: "Add a server",
      keywords: ["server", "vps", "remote", "worker", "deploy"],
      needs: ["servers.list"],
      run: ({ go }) => go("/settings/servers"),
    },
  ],
});
