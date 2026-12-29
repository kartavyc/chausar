import { House } from "lucide-react";
import { defineFeature } from "@/shell/feature";
import { Always } from "./always";
import { useNeedsYou } from "./use-needs-you";

export default defineFeature({
  id: "home",
  title: globalThis.window?.__CHAUSAR__?.platform === "desktop" ? "Today" : "Home",
  icon: House,
  group: "top",
  order: 0,
  path: "/",
  keywords: ["home", "today", "start", "overview", "goal"],
  needs: ["approvals.list"],
  useBadge: () => useNeedsYou().count,
  Always,
  routes: { "/": () => import("./screen") },
  panels: { record: () => import("./record-panel"), enquiries: () => import("./enquiries-panel") },
});
