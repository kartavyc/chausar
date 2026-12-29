import { Briefcase } from "lucide-react";
import { useOp } from "@/engine";
import { defineFeature, finder, inUse } from "@/shell/feature";
import { useMay } from "@/shell/role";
import { OWNER_WORK, TOPICS, openDecisions } from "./words";

/** The job-search service: the people looking for work, the jobs found for them, and what needs a yes. */
export default defineFeature({
  id: "careers",
  title: "Job search",
  icon: Briefcase,
  group: "run",
  order: 22,
  path: "/careers",
  keywords: ["switchkar", "candidates", "job seekers", "applications", "jobs", "interviews", "shortlist"],
  needs: ["careers.candidates", "careers.todos", "careers.candidate"],
  inUse: inUse("careers.candidates", {}, (v) => v.length > 0),
  useBadge: () => {
    // Flags are read only where this device may; elsewhere they are never asked for.
    const flagged = useMay("careers.flags");
    const todos = useOp("careers.todos", {}, { topics: TOPICS });
    const flags = useOp("careers.flags", {}, { topics: TOPICS, enabled: flagged });
    const open = openDecisions(flags.data, todos.data).length;
    return open + (todos.data?.filter((x) => OWNER_WORK.has(x.kind)).length ?? 0);
  },
  routes: {
    "/careers": () => import("./today"),
    "/careers/people": () => import("./people"),
    "/careers/people/:id": () => import("./person"),
    "/careers/jobs": () => import("./jobs"),
    "/careers/messages": () => import("./messages"),
    "/careers/terms": () => import("./terms"),
    "/careers/moving": () => import("./moving"),
    "/careers/numbers": () => import("./numbers"),
  },
  panels: {
    "job-application": () => import("./application-panel"),
    "job-approach": () => import("./approach-panel"),
    "job-email": () => import("./email-panel"),
    "job-fit": () => import("./fit-panel"),
    "job-interview": () => import("./interview-panel"),
    "job-numbers": () => import("./numbers-panel"),
    "job-posting": () => import("./posting-panel"),
    "job-report": () => import("./report-panel"),
  },
  find: [
    finder({
      title: "Job seekers",
      op: "careers.candidates",
      input: () => ({}),
      hits: (out, text) =>
        out
          .filter((c) => c.name.toLowerCase().includes(text.toLowerCase()) || c.ref === text.trim())
          .slice(0, 8)
          .map((c) => ({ id: c.id, title: c.name, sub: c.ref, to: `/careers/people/${c.id}` })),
    }),
  ],
});
