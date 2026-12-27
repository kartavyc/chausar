import { LayoutList } from "lucide-react";
import { defineFeature } from "@/shell/feature";

/** Every kind of record the business keeps, in one place: customers, invoices, and whatever is added. */
export default defineFeature({
  id: "records",
  title: "Records",
  icon: LayoutList,
  group: "run",
  order: 60,
  path: "/records",
  keywords: ["data", "things", "types", "fields", "objects", "database", "views", "filters"],
  needs: ["objects.types", "objects.query", "objects.get"],
  routes: { "/records": () => import("./screen"), "/records/files": () => import("./client-files") },
  panels: { entry: () => import("./entry-panel") },
});
