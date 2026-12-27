import { Globe } from "lucide-react";
import { defineFeature, inUse } from "@/shell/feature";

/** Websites made from a client's records and approved words, checked, and handed over as a folder. */
export default defineFeature({
  id: "websites",
  title: "Websites",
  icon: Globe,
  group: "run",
  order: 52,
  path: "/websites",
  keywords: ["site", "real estate", "listings", "RERA", "handover", "web page"],
  needs: ["sites.list", "sites.get", "sites.build", "sites.handover"],
  inUse: inUse("sites.list", {}, (v) => v.length > 0),
  routes: {
    "/websites": () => import("./screen"),
    "/websites/:id": () => import("./site"),
  },
});
