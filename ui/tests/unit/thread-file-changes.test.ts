import { expect, test } from "vitest";
import type { Message, ToolPart } from "@/engine";
import { changeKind, chatItems, matchesChange } from "@/features/chat/results";

function answer(parts: Message["parts"], overrides: Partial<Message> = {}): Message {
  return {
    id: "answer",
    seq: 1,
    workspace_id: "shop",
    conversation_id: "sketch",
    sender: { kind: "agent", agent_id: "Riya" },
    state: "complete",
    parts,
    pinned: false,
    reactions: [],
    created_at: 1,
    updated_at: 2,
    ...overrides,
  };
}
const changes = (...messages: Message[]) => chatItems(messages, "shop", "sketch");
const step: ToolPart = {
  type: "tool",
  name: "files.mkdir",
  state: "done",
  call: "one",
  title: "Make folder",
  input: { path: "Orders" },
  output: { kind: "folder", path: "Orders" },
};

test("folder receipts need a matching safe path and a completed step in this chat", () => {
  expect(changes(answer([step]))).toMatchObject([{ kind: "change", path: "Orders", status: "folder" }]);
  for (const overrides of [
    { conversation_id: "other" },
    { workspace_id: "other" },
    { state: "writing" as const },
    { sender: { kind: "owner" as const } },
  ])
    expect(changes(answer([step], overrides))).toEqual([]);
  for (const output of [
    null,
    { kind: "folder", path: "Other" },
    { kind: "folder", path: "Orders", workspace_id: "other" },
    { kind: "file", path: "Orders" },
  ])
    expect(changes(answer([{ ...step, output }]))).toEqual([]);
  expect(changes(answer([{ ...step, state: "failed" }]))).toEqual([]);
  expect(
    changes(
      answer([{ ...step, name: "files.write", input: { path: "draft", attach_to_reply: true }, output: {} }]),
    ),
  ).toEqual([]);
});

test("filter by exact agent and operation, never infer a change from a repost or provider path", () => {
  const file = {
    id: "file_a",
    name: "Prices.md",
    path: "Orders/Prices.md",
    workspace_id: "shop",
    version: 3,
    size: 12,
    mime: "text/markdown",
  };
  const items = changes(
    answer([
      { ...step, name: "files.move", input: { from: "Old", to: "Orders" }, output: [file] },
      { type: "file", file_id: file.id, name: file.name, mime: file.mime, size: 12, version: 3 },
    ]),
    answer([{ ...step, name: "files.changed", output: ["Orders/Prices.md", "../unsafe"] }], {
      id: "report",
      sender: { kind: "agent", agent_id: "Riya Patel" },
    }),
  );
  expect(items.map(changeKind)).toEqual([undefined, "move", "reported"]);
  expect(items.filter((i) => matchesChange(i, "", "all"))).toHaveLength(2);
  expect(items.filter((i) => matchesChange(i, "Riya", "all"))).toMatchObject([
    { from: "Old", path: file.path, action: "move" },
  ]);
  expect(items.filter((i) => matchesChange(i, "Riya", "reported"))).toHaveLength(0);
  const paths = items.filter((i) => matchesChange(i, "", "reported"));
  expect(paths).toMatchObject([{ message: "report", path: file.path }]);
  expect(paths[0]).not.toHaveProperty("file");
});

test("stopped and failed replies link only to completed file operations, never to a download", () => {
  const file = {
    id: "file_shop",
    name: "Count.md",
    path: "Orders/Count.md",
    workspace_id: "shop",
    version: 2,
    size: 9,
    mime: "text/markdown",
  };
  const write = { ...step, name: "files.write", input: { path: file.path }, output: file };
  for (const state of ["stopped", "failed"] as const) {
    const items = changes(
      answer(
        [
          step,
          write,
          { ...write, state: "failed" },
          { ...write, input: { path: "Private.txt", attach_to_reply: true } },
          { ...write, output: { ...file, workspace_id: "other" } },
          { ...write, output: undefined },
          { ...step, name: "files.changed", output: ["../other", "Reported.md"] },
          { type: "file", file_id: "file_draft", name: "draft.txt", mime: "text/plain", size: 5, version: 1 },
        ],
        { state },
      ),
    );
    expect(items).toMatchObject([
      { kind: "change", ended: state, path: "Reported.md", message: "answer" },
      { kind: "change", ended: state, path: file.path, status: "save" },
      { kind: "change", ended: state, path: "Orders", status: "folder" },
    ]);
    expect(items.map(changeKind)).toEqual(["reported", "save", "folder"]);
    expect(JSON.stringify(items)).not.toMatch(/file_shop|file_draft|Private|version/);
    expect(changes(answer([write], { state, conversation_id: "elsewhere" }))).toEqual([]);
    expect(changes(answer([write], { state, workspace_id: "elsewhere" }))).toEqual([]);
  }
});
