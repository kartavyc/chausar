import { expect, test } from "vitest";
import type { ToolPart } from "../../src/engine";
import { toolTable } from "../../src/features/chat/tool-rows";
function step(structured: unknown): ToolPart {
  const name = "mcp.local.jobs";
  const json = JSON.stringify({ structured, untrusted: true, server: "Test jobs" });
  return {
    type: "tool",
    state: "done",
    name,
    title: name,
    call: "call",
    output: '<outside source="' + name + '">\n' + json + "\n</outside>",
  };
}
test("only complete, matching and unambiguous external results can be explored", () => {
  const a = [{ Role: "Writer" }];
  const good = step({ results: a });
  expect(toolTable(good)?.total).toBe(1);
  expect(toolTable({ ...good, state: "failed" })).toBeUndefined();
  expect(toolTable({ ...good, name: "mcp.other.jobs" })).toBeUndefined();
  expect(toolTable({ ...good, output: String(good.output).slice(0, -2) })).toBeUndefined();
  expect(toolTable({ ...good, output: good.output + "\n\n[Showing 30 of 500 characters.]" })).toBeUndefined();
  expect(toolTable(step({ results: a, other: a }))).toBeUndefined();
  expect(toolTable(step({ results: [null, ...a] }))).toBeUndefined();
  expect(
    toolTable(step([{ token: "abc", api_key: "def", Authorization: "g", password: "secret" }])),
  ).toBeUndefined();
  expect(toolTable(step({ results: [{ name: "X".repeat(9000) }] }))).toBeUndefined();
});
test("retain only bounded literal cells with internal column IDs, never instructions, markup or credentials", () => {
  const item = {
    name: "<a href='/'>Plain text</a>",
    apiKey: "secret",
    pin: "123",
    "!!!": "command",
    nested: { press: { op: "delete" } },
    bad: "X".repeat(513),
    huge: "a\u202E",
    auth: "Bearer ABC",
  };
  const result = toolTable(step([item]));
  expect(result?.omitted).toBe(true);
  expect(result?.table.columns).toEqual([{ key: "field0", label: "name" }]);
  expect(result?.table.rows).toEqual([{ field0: item.name }]);
  const wide = toolTable(step([Object.fromEntries(Array.from({ length: 10 }, (_, i) => ["field" + i, i]))]));
  expect(wide?.table.columns).toHaveLength(8);
  expect(wide?.omitted).toBe(true);
  const many = toolTable(step(Array.from({ length: 53 }, (_, i) => ({ n: i }))));
  expect(many?.table.rows).toHaveLength(50);
  expect(many?.total).toBe(53);
});
test("keeps Unicode labels, joiners and literal public links while dropping unsafe cells", () => {
  const result = toolTable(
    step([
      {
        कार्य: "क्‍षेत्र 👩🏽‍🎨",
        लिंक: "https://catalogue.example/नमूना",
        निजी: "https://catalogue.example/read?access_token=fixture",
        Direction: "abc\u200f",
        Control: "abc\u0000",
        Emoji: "🎨".repeat(300),
      },
    ]),
  );
  expect(result?.omitted).toBe(true);
  expect(result?.table.columns.map((c) => c.label)).toEqual(["कार्य", "लिंक", "Emoji"]);
  expect(result?.table.rows[0]).toEqual({
    field0: "क्‍षेत्र 👩🏽‍🎨",
    field1: "https://catalogue.example/नमूना",
    field2: "🎨".repeat(300),
  });
});
