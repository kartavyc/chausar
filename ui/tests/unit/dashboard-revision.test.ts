import { describe, it, expect } from "vitest";
import type { Dashboard, Comment, Page } from "@/contracts";
import { group, pickedRevision } from "@/features/dashboards/picked-revision";
import { selection, readEdits, revise, stillCurrent } from "../../src/features/dashboards/revision";

const page: Page = {
  title: "Private page",
  widgets: [
    {
      id: "real",
      title: "Leads",
      kind: "line",
      query: { type: "lead", search: "private filter" },
      options: { hint: "private hint" },
      layout: { x: 0, y: 0, w: 6, h: 3 },
    },
    {
      id: "memo",
      title: "Actions",
      kind: "text",
      options: { text: "private body" },
      layout: { x: 6, y: 0, w: 6, h: 3 },
    },
    {
      id: "pin",
      title: "Saved copy",
      kind: "bar",
      query: { op: "dashboards.chat_data", input: { id: "hidden source" } },
      layout: { x: 0, y: 3, w: 6, h: 3 },
    },
  ],
};
const chosen: Comment = {
  id: "unique",
  text: "Discuss on Friday",
  widget_id: "real",
  actor: "Jane",
  at: 13,
  state: "open",
  stamp: 0,
  current: true,
  may_resolve: true,
};
const ids = new Set(["real", "memo", "pin"]);
const scope = selection(page, ids, [chosen], false, "  Update  ");
const title = { card: 1, field: "title", value: "Weekly leads" };
const note = { id: "new", title: "Next steps" };

describe("Dashboard suggestions", () => {
  it("minimizes AI input and checks stale board, edited, removed and unrelated comments", () => {
    const raw = JSON.stringify(scope.context);
    for (const hidden of ["private", "unique", "Jane", "hidden source", "real", "memo", "pin"])
      expect(raw.toLowerCase()).not.toContain(hidden.toLowerCase());
    expect(scope.context.request).toBe("Update");
    expect(scope.context.comments).toEqual([{ card: 1, text: chosen.text }]);
    const d = {
      id: "board",
      version: 4,
      title: "Private title",
      pages: [page],
      created_by: "owner",
      created_at: 1,
      updated_at: 2,
      published: false,
    } satisfies Dashboard;
    expect(stillCurrent(d, d, [chosen], [chosen, { ...chosen, id: "other" }])).toBe(true);
    expect(stillCurrent(d, d, [chosen], [])).toBe(false);
    expect(stillCurrent(d, d, [chosen], [{ ...chosen, text: "changed" }])).toBe(false);
    expect(stillCurrent(d, d, [chosen], [{ ...chosen, widget_id: "memo" }])).toBe(false);
    expect(stillCurrent(d, d, [chosen], [{ ...chosen, state: "resolved" }])).toBe(false);
    expect(stillCurrent(d, d, [chosen], [{ ...chosen, stamp: 2 }])).toBe(false);
    expect(stillCurrent(d, d, [chosen], [{ ...chosen, current: false }])).toBe(false);
    expect(stillCurrent(d, { ...d, published: true }, [chosen], [chosen])).toBe(false);
    expect(stillCurrent(d, { ...d, version: 5 }, [chosen], [chosen])).toBe(false);
    expect(stillCurrent(d, { ...d, pages: [] }, [chosen], [chosen])).toBe(false);
  });
  it("never applies changes to a data source, hidden note, unsupported chart or unselected card", () => {
    for (const bad of [
      title,
      { ...title, extra: "field" },
      { ...title, card: 4 },
      { ...title, field: "query" },
      { ...title, field: "add_note" },
      { card: 2, field: "note", value: "Replacement" },
      { card: 3, field: "chart", value: "area" },
      { card: 1, field: "chart", value: "text" },
      { card: 2, field: "height", value: "99" },
      { card: 1, field: "width", value: "02" },
      { card: 0, field: "add_note", value: "[follow](https://example.com)" },
      { card: 0, field: "add_note", value: "<script>" },
      { card: 0, field: "add_note", value: "abc\u202edef" },
    ]) {
      expect(readEdits({ changes: [title, bad] }, scope)).toBeNull();
    }
    expect(readEdits({ changes: [title] }, selection(page, new Set(), [], false, ""))).toBeNull();
    expect(readEdits({ changes: [title], pages: [] }, scope)).toBeNull();
    expect(readEdits({ changes: [{ ...title, value: "Leads" }] }, scope)).toEqual([]);
  });
  it("permits reviewed text only, preserves queries, pins and ids, and places a note without collisions", () => {
    const shared = selection(page, ids, [], true, "");
    expect(shared.context.cards[1]?.note).toBe("private body");
    const edits = readEdits(
      {
        changes: [
          title,
          { card: 1, field: "chart", value: "bar" },
          { card: 1, field: "width", value: "12" },
          { card: 2, field: "note", value: "Schedule call" },
          { card: 0, field: "add_note", value: "Ask for feedback" },
        ],
      },
      shared,
    )!;
    const widgets = revise(page, shared, edits, note).widgets!;
    expect(widgets[0]).toEqual({
      ...page.widgets![0],
      kind: "bar",
      title: title.value,
      layout: { x: 0, y: 0, w: 12, h: 3 },
    });
    expect(widgets[1]?.layout?.y).toBe(3);
    expect(widgets[1]?.options?.text).toBe("Schedule call");
    expect(widgets[2]?.query).toEqual(page.widgets![2]?.query);
    expect(widgets[3]).toMatchObject({
      id: "new",
      kind: "text",
      options: { text: "Ask for feedback" },
      layout: { y: 6 },
    });
    expect(page.widgets![1]?.options?.text).toBe("private body");
    expect(revise(page, shared, [edits[0]!], note).widgets?.slice(1)).toEqual(page.widgets!.slice(1));
  });
});

it("keeps layout changes together, places the new note last and preserves private sources", () => {
  const original = { ...page, id: "first" };
  const d = {
    id: "board",
    version: 2,
    title: "Leads",
    pages: [original, { id: "other", title: "Other" }],
    created_by: "owner",
    created_at: 1,
    updated_at: 2,
    published: false,
  };
  const request = {
    id: "r",
    state: "ready" as const,
    agent_id: "maker",
    at: 2,
    left_out: 0,
    scope: {
      id: d.id,
      comment: chosen.id,
      stamp: 0,
      version: d.version,
      page: "first",
      cards: ["real"],
      notes: false,
      request: "",
    },
  };
  const width = { widget_id: "real", field: "width" as const, card: "Leads", before: "6", after: "12" };
  const move = { widget_id: "memo", field: "place" as const, card: "Actions", before: "7, 1", after: "1, 4" };
  const add = {
    widget_id: "new",
    field: "add_note" as const,
    card: "Next steps",
    before: "",
    after: "Call on Friday",
  };
  expect(group(width)).toBe(group(move));
  expect(group(add)).not.toBe(group(move));
  const picked = pickedRevision(d, request, [width, move, add])!;
  expect(picked.pages[1]).toEqual(d.pages[1]);
  const widgets = picked.pages[0]!.widgets!;
  expect(widgets[0]?.query).toEqual(page.widgets![0]!.query);
  expect(widgets[1]).toMatchObject({ layout: { y: 3 }, options: { text: "private body" } });
  expect(widgets[2]?.query).toEqual(page.widgets![2]!.query);
  expect(widgets[3]).toMatchObject({ id: "new", layout: { y: 6 }, options: { text: add.after } });
  expect(pickedRevision({ ...d, version: 3 }, request, [width])).toBeUndefined();
  expect(pickedRevision(d, request, [{ ...width, widget_id: "memo" }])).toBeUndefined();
});
