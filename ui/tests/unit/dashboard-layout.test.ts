import { describe, it, expect } from "vitest";
import type { Widget } from "@/contracts";
import {
  pack,
  type Draft,
  movePage,
  reorder,
  setCard,
  toPage,
  addNote,
} from "../../src/features/dashboards/layout";

function item(i: number, w: number, h: number): Widget {
  return {
    id: String(i),
    title: "Item " + i,
    kind: "records",
    query: { records: { type: "lead", search: String(i) } },
    options: { columns: ["name"] },
    layout: { x: 0, y: 0, w, h },
  };
}

describe("Dashboard editor", () => {
  it("keeps narrow reading order and places different sizes without overlaps", () => {
    const original = Array.from({ length: 40 }, (_, i) => item(i, 1 + ((i * 5) % 12), 1 + ((i * 7) % 24)));
    const placed = pack(original);
    expect(placed.map((w) => w.id)).toEqual(original.map((w) => w.id));
    const used = new Set<string>();
    let previous = -1;
    for (const [i, c] of placed.entries()) {
      const { x, y, w, h } = c.layout!;
      expect(w).toEqual(original[i]!.layout!.w);
      expect(x + w).toBeLessThanOrEqual(12);
      expect(y * 12 + x).toBeGreaterThan(previous);
      previous = y * 12 + x;
      for (let j = y; j < y + h; j++)
        for (let k = x; k < x + w; k++) {
          expect(used.has(j + "," + k)).toBe(false);
          used.add(j + "," + k);
        }
    }
    expect(pack(placed)).toEqual(placed);
  });
  it("preserves identities and queries while moving cards and pages without altering history", () => {
    const first = item(1, 12, 5);
    const second = item(2, 6, 3);
    const original: Draft = {
      title: "Report",
      pages: [{ title: "Leads", widgets: [first, second] }, { title: "Notes" }],
      page: 0,
      card: 1,
    };
    const sorted = reorder(original, 1, 0);
    const resized = setCard(sorted, { layout: { x: 0, y: 0, w: 12, h: 4 } });
    const target = movePage(toPage(resized, 1), 0);
    expect(target.pages[0]?.widgets?.[0]).toEqual({ ...second, layout: { x: 0, y: 0, w: 12, h: 4 } });
    expect(target.pages[1]?.widgets).toEqual([first]);
    expect(original.pages[0]?.widgets).toEqual([first, second]);
    expect(second.layout?.w).toBe(6);
    const full = {
      ...original,
      pages: [original.pages[0]!, { title: "Full", widgets: Array.from({ length: 40 }, () => first) }],
    };
    expect(toPage(full, 1)).toBe(full);
    const other = { ...full, page: 1 };
    expect(addNote(other, item(3, 4, 4))).toBe(other);
  });
});
