import { BrowserDenied } from "./access";
import { BrowserNotices } from "./notices";
import { Globe } from "lucide-react";
import { useOp } from "@/engine";
import { defineFeature, inUse } from "@/shell/feature";

/** The browser Chausar uses for the web: watch an agent work, take over, hand back, leave notes. */
export default defineFeature({
  id: "browser",
  ownerOnly: true,
  PanelDenied: BrowserDenied,
  title: "Browser",
  icon: Globe,
  group: "run",
  order: 70,
  path: "/browser",
  keywords: [
    "web",
    "chrome",
    "tabs",
    "website",
    "take over",
    "watch",
    "history",
    "downloads",
    "recordings",
    "profiles",
    "sign-ins",
  ],
  needs: ["browser.tabs", "browser.watch", "browser.input", "browser.take", "browser.hand_back"],
  inUse: inUse("browser.tabs", {}, (tabs) => tabs.length > 0),
  useBadge,
  Always: BrowserNotices,
  routes: { "/browser": () => import("./screen") },
  panels: { "browser-tab": () => import("./tab-panel") },
});
function useBadge() {
  const tabs = useOp("browser.tabs", {}, { topics: ["browser_tabs"] });
  return (tabs.data ?? []).filter((t) => t.state === "asked").length;
}
