import { IndianRupee } from "lucide-react";
import { defineFeature, inUse } from "@/shell/feature";

/** What came in, what is owed, what went out, and the monthly goal as a slim bar. */
export default defineFeature({
  id: "money",
  title: "Money",
  icon: IndianRupee,
  group: "run",
  order: 30,
  path: "/money",
  keywords: ["invoices", "payments", "expenses", "owed", "goal", "profit", "gst"],
  needs: ["money.summary", "money.goal", "money.receivables", "objects.query"],
  inUse: inUse("objects.query", { type: "invoice", limit: 1 }, (r) => r.total > 0),
  routes: { "/money": () => import("./screen") },
  panels: { invoice: () => import("./invoice-panel"), doc: () => import("./doc-panel") },
});
