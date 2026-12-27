import { Signpost } from "lucide-react";
import { t } from "@/i18n";
import { defineFeature, finder, inUse } from "@/shell/feature";

export default defineFeature({
  id: "plans",
  title: "Plans",
  icon: Signpost,
  group: "run",
  order: 10,
  path: "/plans",
  keywords: ["earn", "income", "options", "goal", "about me", "what Chausar knows"],
  needs: ["plans.list", "plans.get", "options.list", "profile.get"],
  inUse: inUse("plans.list", {}, (l) => l.length > 0),
  routes: { "/plans": () => import("./screen"), "/plans/:id": () => import("./plan-screen") },
  panels: {
    about: () => import("./about-panel"),
    ways: () => import("./ways-panel"),
    plan: () => import("./plan-panel"),
  },
  commands: [
    {
      id: "plans.about",
      title: "What Chausar knows about me",
      keywords: ["profile", "facts", "privacy"],
      icon: Signpost,
      needs: ["profile.get"],
      run: ({ go }) => go("/plans?panel=about:me"),
    },
  ],
  find: [
    finder({
      title: "Plans",
      op: "plans.list",
      input: () => ({}),
      hits: (out, text) =>
        out
          .filter((p) => p.title.toLowerCase().includes(text.toLowerCase()))
          .map((p) => ({ id: p.id, title: p.title, sub: t("Plan"), to: `/plans/${p.id}` })),
    }),
  ],
});
