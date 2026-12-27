import { Workflow } from "lucide-react";
import { useOp } from "@/engine";
import { defineFeature, finder, inUse } from "@/shell/feature";

/** Work in steps that goes on its own: draw it, describe it, try it, see what it did. */
export default defineFeature({
  id: "workflows",
  title: "Workflows",
  icon: Workflow,
  group: "run",
  order: 30,
  path: "/workflows",
  keywords: ["automation", "steps", "triggers", "process", "when this happens", "webhook"],
  needs: ["workflows.list", "workflows.get", "workflows.save", "workflows.run"],
  inUse: inUse("workflows.list", {}, (v) => v.workflows.length > 0),
  useBadge: () => {
    const q = useOp("workflows.list", {}, { topics: ["workflows", "workflow_runs", "workflow_steps"] });
    return q.data?.workflows.reduce((n, w) => n + w.needs_you, 0) ?? 0;
  },
  routes: {
    "/workflows": () => import("./screen"),
    "/workflows/new": () => import("./describe"),
    "/workflows/runs": () => import("./history"),
    "/workflows/runs/:id": () => import("./run"),
    "/workflows/:id": () => import("./editor"),
  },
  commands: [
    {
      id: "workflows.new",
      title: "New workflow",
      keywords: ["automate", "make a workflow"],
      icon: Workflow,
      needs: ["workflows.draft"],
      run: ({ go }) => go("/workflows/new"),
    },
  ],
  find: [
    finder({
      title: "Workflows",
      op: "workflows.list",
      input: (text) => ({ search: text }),
      hits: (out) =>
        out.workflows.map((w) => ({
          id: w.id,
          title: w.title,
          sub: w.starts[0] ?? w.description,
          to: `/workflows/${w.id}`,
        })),
    }),
  ],
});
