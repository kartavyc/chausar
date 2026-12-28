import { LayoutDashboard } from "lucide-react";
import { t } from "@/i18n";
import { defineFeature, finder, inUse, type Hit } from "@/shell/feature";

/** Dashboards: pages of ordinary charts and lists, made by the owner, a template or an agent. */
export default defineFeature({
  id: "dashboards",
  title: "Dashboards",
  icon: LayoutDashboard,
  group: "run",
  order: 40,
  path: "/dashboards",
  keywords: ["reports", "charts", "numbers", "kpi", "analytics"],
  needs: ["dashboards.list", "dashboards.get", "dashboards.data"],
  inUse: inUse("dashboards.list", {}, (l) => l.length > 0),
  find: [
    finder({
      title: "Dashboards",
      op: "dashboards.list",
      input: () => ({}),
      hits: (boards, text) => {
        const normalize = (s: string) => s.normalize("NFKC").toLowerCase();
        const terms = normalize(text.trim()).split(/\s+/);
        const matches = (labels: string[]) => {
          const hay = normalize(labels.flatMap((s) => [s, t(s)]).join(" "));
          return terms.every((word) => hay.includes(word));
        };
        // Search labels, never the underlying records, notes or stored query.
        const titles: Hit[] = [];
        const pages: Hit[] = [];
        for (const d of boards) {
          const title = t(d.title);
          const to = "/dashboards/" + encodeURIComponent(d.id);
          if (matches([d.title])) {
            titles.push({ id: d.id, title, to });
            continue;
          }
          for (const p of d.pages) {
            if (!p.id) continue;
            const labels = [d.title, p.title];
            const pageMatches = matches(labels);
            const widget = pageMatches ? undefined : p.widgets?.find((w) => matches([...labels, w.title]));
            if (!pageMatches && !widget) continue;
            pages.push({
              id: JSON.stringify([d.id, p.id]),
              title: t(p.title),
              sub: widget ? title + " · " + t(widget.title) : title,
              to: to + "?page=" + encodeURIComponent(p.id),
            });
          }
        }
        return titles.concat(pages);
      },
    }),
  ],
  routes: {
    "/dashboards": () => import("./screen"),
    "/dashboards/:id": () => import("./dashboard"),
  },
});
