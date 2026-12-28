import { expect, it } from "vitest";
import agents from "@/features/agents";
import dashboards from "@/features/dashboards";
import { score } from "@/shell/search";

it("finds agents by their description and shows it as the preview", () => {
  const finder = agents.find![0]!;
  const hits = finder.hits(
    [
      { id: "a", name: "Mira", role: "Assistant", description: "Reviews sample invoices" },
      { id: "b", name: "Nila", role: "Writer", description: "Drafts articles" },
    ],
    "INVOICES",
  );
  expect(hits).toEqual([{ id: "a", title: "Mira", sub: "Reviews sample invoices", to: "/agents/a" }]);
});

it("ranks title prefixes above descriptions and engine-only matches", () => {
  const prefix = score("hit a", "invoice", ["Invoice helper", "Assistant"]);
  expect(prefix).toBeGreaterThan(score("hit b", "invoice", ["Mira", "Reviews invoices"]));
  expect(score("hit b", "invoice", ["Mira", "Reviews invoices"])).toBeGreaterThan(
    score("hit c", "invoice", ["Other", ""]),
  );
});

it("finds later dashboard pages by page and widget labels without searching widget data", () => {
  const finder = dashboards.find![0]!;
  const boards = Array.from({ length: 9 }, (_, n) => ({
    id: `board-${n}`,
    title: `Board ${n}`,
    pages: [
      {
        id: `page-${n}`,
        title: "Monthly review",
        widgets: [{ title: "Sales chart", query: "secret needle" }],
      },
    ],
  }));
  const hits = finder.hits(boards, "monthly review");
  expect(hits).toHaveLength(9);
  expect(hits[8]?.to).toBe("/dashboards/board-8?page=page-8");
  expect(finder.hits(boards, "sales chart")).toHaveLength(9);
  expect(finder.hits(boards, "secret needle")).toEqual([]);
});
