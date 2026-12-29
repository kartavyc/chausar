import { expect, test } from "vitest";
import type { Message, Part } from "../../src/contracts";
import { results } from "../../src/features/chat/results";

function collect(parts: Part[], overrides: Partial<Message> = {}) {
  return results({
    id: "answer",
    seq: 2,
    workspace_id: "current",
    conversation_id: "chat",
    sender: { kind: "agent", agent_id: "Ada" },
    state: "complete",
    parts,
    pinned: false,
    reactions: [],
    created_at: 1,
    updated_at: 2,
    ...overrides,
  });
}

test("top-level charts in finished agent answers are searchable, unlike examples and partial fences", () => {
  const chart = "~~~bar\ntitle: Weekly\nDay,Visits\nTuesday,10\n~~~";
  const part = { type: "text", text: chart } as const;
  expect(collect([part])).toMatchObject([
    { kind: "chart", name: "Weekly", count: 1, columns: ["Day", "Visits"], message: "answer" },
  ]);
  expect(collect([part], { sender: { kind: "owner" } })).toEqual([]);
  expect(collect([part], { state: "writing" })).toEqual([]);
  for (const text of ["~~~~md\n" + chart + "\n~~~~", chart.slice(0, -1), chart.replace("10", "unknown")]) {
    expect(collect([{ type: "text", text }])).toEqual([]);
  }
});

test("top-level fenced tables appear as read-only snapshots, never forms or malformed tables", () => {
  const table =
    "```table\n" +
    JSON.stringify({
      title: "Vendors",
      columns: [
        { key: "name", label: "Vendor" },
        { key: "days", label: "Days", numeric: true },
      ],
      rows: [{ name: "Pine Press", days: 2 }],
    }) +
    "\n```";
  const form =
    "```form\n" +
    JSON.stringify({
      title: "Intake",
      fields: [{ id: "topic", label: "Topic", kind: "text", required: true }],
    }) +
    "\n```";
  expect(collect([{ type: "text", text: table + "\n\n" + form }])).toMatchObject([
    { kind: "table", name: "Vendors", count: 1, columns: ["Vendor", "Days"], view: { type: "table" } },
  ]);
  expect(collect([{ type: "text", text: table.replace("Pine Press", "Bearer secret") }])).toEqual([]);
});

test("snapshots expose individual tables, never the parent page's buttons or a sibling form", () => {
  const spec = {
    type: "stack",
    items: [
      { type: "text", size: "heading", text: "Leads" },
      {
        type: "row",
        items: [
          { type: "table", columns: [{ key: "territory", label: "Region" }], rows: [{ territory: "North" }] },
          { type: "button", label: "Remove", press: { op: "files.remove", input: { path: "never" } } },
        ],
      },
      { type: "form", fields: [], submit: { op: "files.write", input: { path: "never" } }, label: "Action" },
    ],
  };
  const data = collect([{ type: "view", spec } as Part]);
  expect(data).toMatchObject([
    { kind: "table", name: "Leads", count: 1, columns: ["Region"], view: { type: "table" } },
  ]);
  expect(JSON.stringify(data)).not.toContain("never");
});

test("workspace writes keep the exact version, failed operations and unsafe paths do not become downloads", () => {
  const file = {
    workspace_id: "current",
    id: "file_abc",
    name: "Brief.txt",
    mime: "text/plain",
    size: 5,
    version: 2,
  };
  const write = {
    type: "tool",
    name: "files.write",
    state: "done",
    call: "a",
    title: "Write",
    input: { path: "Brief.txt" },
    output: file,
  } as const;
  const expected = [{ kind: "file", file: { file_id: file.id, name: file.name, version: 2 } }];
  expect(collect([write])).toMatchObject(expected);
  for (const state of ["writing", "failed", "stopped"] as const) {
    expect(collect([write], { state })).toEqual([]);
  }
  expect(
    collect([
      { ...write, output: '<outside source="files.write">\n' + JSON.stringify(file) + "\n</outside>" },
    ]),
  ).toMatchObject(expected);
  expect(collect([{ ...write, state: "failed" }])).toEqual([]);
  for (const output of [{ ...file, workspace_id: "other" }, { ...file, version: 0 }, null]) {
    const items = collect([{ ...write, output }]);
    expect(items).toMatchObject([{ kind: "change", path: "Brief.txt" }]);
    expect(JSON.stringify(items)).not.toContain(file.id);
  }
  const names = [
    "/elsewhere",
    "../private",
    "nested/../private",
    "C:\\outside",
    "file:///external",
    " /spaces",
    "safe/note.md",
    "safe/note.md",
  ];
  expect(collect([{ ...write, name: "files.changed", output: names }])).toMatchObject([
    { kind: "change", path: "safe/note.md" },
  ]);
});

test("one reply links its exact written revision once without hiding a second version or conflicting receipt", () => {
  const file = {
    id: "file_abc",
    workspace_id: "current",
    path: "Design/Flyer.txt",
    name: "Flyer.txt",
    mime: "text/plain",
    size: 6,
    version: 2,
    sha256: "[redacted]",
  };
  const write = {
    type: "tool",
    name: "files.write",
    title: "Write",
    call: "a",
    state: "done",
    output: file,
  } as const;
  const attachment = {
    type: "file",
    file_id: file.id,
    name: file.name,
    version: file.version,
    mime: file.mime,
    size: file.size,
    sha256: "a".repeat(64),
  } as const;
  const saved = { ...write, output: { ...file, version: 1 } };
  const activity = { ...write, input: { path: file.path, attach_to_reply: true }, output: null };
  const host = { ...write, output: { ...file, sha256: attachment.sha256 } };
  expect(collect([activity])).toEqual([]);
  expect(collect([activity, attachment])).toEqual([
    expect.objectContaining({ file: attachment, attached: true }),
  ]);
  expect(collect([attachment, saved, host])).toMatchObject([
    { action: "save", file: { version: 1 } },
    { action: "save", attached: true, file: attachment },
  ]);
  expect(collect([saved, write, attachment])).toMatchObject([
    { action: "save", path: file.path, file: { version: 1 } },
    { action: "save", attached: true, file: attachment },
  ]);
  for (const change of [{ size: 7 }, { file_id: "file_new" }, { version: 1 }, { name: "old.txt" }]) {
    expect(collect([write, { ...attachment, ...change }])).toHaveLength(2);
  }
  expect(collect([{ ...write, output: { ...file, sha256: "b".repeat(64) } }, attachment])).toHaveLength(2);
  expect(
    collect([{ ...write, name: "files.move", input: { from: "Old", to: "Design" }, output: [file] }]),
  ).toMatchObject([{ action: "move", path: file.path, from: "Old" }]);
  expect(
    collect([
      {
        ...write,
        name: "files.copy",
        output: [file, { ...file, workspace_id: "wrong" }, { ...file, path: "../elsewhere" }],
      },
    ]),
  ).toMatchObject([{ action: "copy", path: file.path }]);
  expect(collect([{ ...write, name: "files.restore" }])).toMatchObject([
    { action: "restore", path: file.path },
  ]);
  for (const [fields, status] of [
    [{ withheld: "internal only" }, "withheld"],
    [{ state: "trash" }, "withheld"],
    [{ draft: true }, "draft"],
    [{ missing: ["signature"] }, "draft"],
  ] as const) {
    const items = collect([{ ...write, output: { ...file, ...fields } }]);
    expect(items).toMatchObject([{ kind: "change", path: file.path, status }]);
    expect(items[0]).not.toHaveProperty("file");
  }
  const remove = { ...write, name: "files.remove", input: { path: file.path }, output: { trashed: 1 } };
  expect(collect([remove])).toMatchObject([{ kind: "change", path: file.path, status: "removed" }]);
  expect(collect([{ ...remove, output: { trashed: 0 } }])).toEqual([]);
});
