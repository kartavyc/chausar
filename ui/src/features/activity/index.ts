import { History } from "lucide-react";
import { defineFeature } from "@/shell/feature";

// The worked example from ui/README.md: small, complete, and a real screen.
export default defineFeature({
  id: "activity",
  title: "Activity",
  icon: History,
  path: "/activity",
  keywords: ["history", "log", "audit", "receipts", "proof", "runs", "failed", "waiting"],
  needs: ["runs.list"],
  routes: { "/activity": () => import("./screen") },
  panels: { receipt: () => import("./receipt-panel") },
});
