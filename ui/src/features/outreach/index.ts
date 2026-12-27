import { Send } from "lucide-react";
import { useOp } from "@/engine";
import { defineFeature, inUse } from "@/shell/feature";
import { TOPICS } from "./words";

/** Messages we start ourselves: what goes out, to whom and when, and who must never be written to. */
export default defineFeature({
  id: "outreach",
  title: "Outreach",
  icon: Send,
  group: "run",
  order: 25,
  path: "/outreach",
  keywords: [
    "sequences",
    "follow-up",
    "reminders",
    "approve messages",
    "unsubscribe",
    "do not contact",
    "consent",
    "bounces",
  ],
  needs: ["outreach.list", "outreach.prepared", "outreach.approve"],
  inUse: inUse("outreach.list", { limit: 1 }, (v) => v.total > 0),
  useBadge: () => {
    const prepared = useOp("outreach.prepared", { limit: 1 }, { topics: TOPICS });
    const unclear = useOp("outreach.replies", { state: "unclear", limit: 50 }, { topics: TOPICS });
    return (prepared.data?.total ?? 0) + (unclear.data?.length ?? 0);
  },
  routes: {
    "/outreach": () => import("./approve"),
    "/outreach/sequences": () => import("./sequences"),
    "/outreach/do-not-contact": () => import("./do-not-contact"),
    "/outreach/consent": () => import("./consent"),
    "/outreach/sending": () => import("./sending"),
  },
  panels: { sequence: () => import("./sequence-panel") },
});
