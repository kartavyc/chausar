import { Monitor } from "lucide-react";
import { defineFeature } from "@/shell/feature";

/** Letting agents use apps on this computer: permissions, allowed apps, who is in control, and stop. */
export default defineFeature({
  id: "computer",
  title: "Computer control",
  icon: Monitor,
  ownerOnly: true,
  path: "/settings/computer",
  keywords: ["apps", "accessibility", "screen recording", "permissions", "stop", "desktop", "mac"],
  needs: ["computer.status", "computer.apps", "computer.allow_app", "computer.stop"],
  routes: { "/computer": () => import("./legacy") },
});
