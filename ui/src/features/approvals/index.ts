import { ShieldQuestion } from "lucide-react";
import { defineFeature } from "@/shell/feature";

/** Everything waiting for a yes, in one place. Home shows the same cards. */
export default defineFeature({
  id: "approvals",
  title: "Needs you",
  icon: ShieldQuestion,
  path: "/approvals",
  keywords: ["approve", "approval", "permission", "yes", "no", "waiting"],
  needs: ["approvals.list", "approvals.answer"],
  routes: { "/approvals": () => import("./screen") },
  panels: { approval: () => import("./approval-panel") },
});
