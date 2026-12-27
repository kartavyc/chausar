import { Repeat } from "lucide-react";
import { defineFeature, finder, inUse } from "@/shell/feature";

/** Things that happen again and again: a job for an agent or a workflow, at set times. */
export default defineFeature({
  id: "routines",
  title: "Routines",
  icon: Repeat,
  group: "run",
  order: 31,
  path: "/routines",
  keywords: ["schedule", "every day", "recurring", "cron", "webhook", "reminder", "repeat", "check"],
  needs: ["routines.list", "routines.save"],
  inUse: inUse("routines.list", {}, (v) => v.length > 0),
  routes: { "/routines": () => import("./screen") },
  panels: { routine: () => import("./routine-panel") },
  commands: [
    {
      id: "routines.new",
      title: "New routine",
      keywords: ["every day", "remind", "schedule"],
      icon: Repeat,
      needs: ["routines.save"],
      run: ({ go }) => go("/routines?new=1"),
    },
  ],
  find: [
    finder({
      title: "Routines",
      op: "routines.webhooks",
      input: () => ({}),
      hits: (out, text) =>
        out
          .filter((r) => r.draft.title.toLowerCase().includes(text.toLowerCase()))
          .map((r) => ({ id: r.id, title: r.draft.title, to: "/routines?show=apps&event=" + r.id })),
    }),
    finder({
      title: "Routines",
      op: "routines.list",
      input: () => ({}),
      hits: (out, text) =>
        out
          .filter((r) => r.title.toLowerCase().includes(text.toLowerCase()))
          .map((r) => ({ id: r.id, title: r.title, sub: r.when, to: `/routines?open=${r.id}` })),
    }),
  ],
});
