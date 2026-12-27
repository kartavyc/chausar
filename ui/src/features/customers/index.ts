import { Users } from "lucide-react";
import { defineFeature, finder, inUse } from "@/shell/feature";

/** The people and businesses who buy from you. */
export default defineFeature({
  id: "customers",
  title: "Customers",
  icon: Users,
  group: "run",
  order: 20,
  path: "/customers",
  keywords: ["clients", "contacts", "buyers", "crm"],
  needs: ["objects.query", "objects.get"],
  inUse: inUse("objects.query", { type: "customer", limit: 1 }, (r) => r.total > 0),
  routes: { "/customers": () => import("./screen") },
  panels: { customer: () => import("./customer-panel") },
  find: [
    finder({
      title: "Customers",
      op: "objects.query",
      input: (text) => ({ type: "customer", search: text, limit: 8 }),
      hits: (out) =>
        (out.rows ?? []).map((r) => ({
          id: r.id,
          title: r.title,
          sub: typeof r.fields.city === "string" ? r.fields.city : null,
          to: `/customers?open=${r.id}`,
        })),
    }),
  ],
});
