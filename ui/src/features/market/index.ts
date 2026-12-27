import { MarketWatch, useUpdates } from "./updates";
import { Store } from "lucide-react";
import { defineFeature, finder } from "@/shell/feature";

/** Everything that can be added: playbooks, agents, skills, tool servers, connections, workflows, dashboards and creative tools. */
export default defineFeature({
  id: "market",
  title: "Marketplace",
  icon: Store,
  group: "setup",
  order: 5,
  Always: MarketWatch,
  useBadge: useUpdates,
  path: "/market",
  keywords: [
    "add",
    "install",
    "playbook",
    "business",
    "agent",
    "skill",
    "mcp",
    "server",
    "template",
    "update",
    "catalogue",
  ],
  needs: ["market.search", "market.get", "market.install"],
  routes: { "/market": () => import("./screen"), "/market/business/:id": () => import("./business") },
  panels: { package: () => import("./package-panel") },
  commands: [
    {
      id: "market.business",
      title: "Find a business to start",
      keywords: ["playbook", "start", "business"],
      icon: Store,
      needs: ["market.search"],
      run: ({ go }) => go("/playbooks"),
    },
  ],
  find: [
    finder({
      title: "Marketplace",
      op: "market.search",
      input: (text) => ({ query: text }),
      hits: (out) =>
        out.items.slice(0, 8).map((x) => ({
          id: packageRef(x),
          title: x.title,
          sub: x.summary,
          to: `${x.kind === "playbook" ? "/playbooks" : "/market"}?panel=package:${encodeURIComponent(packageRef(x))}`,
        })),
    }),
  ],
});

/** What the side panel needs to find one package again: kind, id and where it came from. */
export function packageRef(x: { kind: string; id: string; source: { id: string } }): string {
  return `${x.kind}/${x.id}@${x.source.id}`;
}
