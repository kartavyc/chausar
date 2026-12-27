import { expect, test } from "vitest";
import { backup, notebookKey, restore, valid, type Note } from "../../src/features/work/notebook";

const note: Note = {
  title: "Sample",
  text: "Check with the office.",
  state: "open",
  id: "local",
  modified: 1,
  shared: { origin: "note:123", task: "task-123" },
};

test("backups carry only plain text and state, and restore cannot recreate handoffs", () => {
  const raw = backup([note]);
  expect(JSON.parse(raw)).toEqual({
    format: "chausar-notes-1",
    notes: [{ title: note.title, text: note.text, state: note.state }],
  });
  expect(restore(raw, [note])).toEqual([]);
  expect(
    restore(JSON.stringify({ format: "chausar-notes-1", notes: [note, { ...note, state: "done" }] }), []),
  ).toEqual(JSON.parse(raw).notes);
});

test("private notes refuse malformed, oversized or obviously sensitive imports", () => {
  for (const text of [" ", "null", "{}", backup([]), backup(Array(201).fill(note)), "ह".repeat(3000000)])
    expect(restore(text, [])).toBeNull();
  for (const text of [
    "secret=example",
    "password is hello",
    "token:abc",
    "direction\u202e",
    "x".repeat(4001),
  ]) {
    expect(restore(backup([note, { ...note, text }]), [])).toBeNull();
  }
  expect(valid({ ...note, title: " " })).toBe(false);
  expect(valid({ ...note, title: "a\nb" })).toBe(false);
});

test("each server, workspace and paired identity gets its own notebook, never a shared guest", () => {
  const url = "https://localhost:9000";
  const owner = { role: "owner" } as const;
  const a = { role: "member", device_id: "a" } as const;
  expect(notebookKey(url, "x")).toBeNull();
  expect(notebookKey(url, "x", { role: "viewer" })).toBeNull();
  expect(notebookKey(url, "", owner)).toBeNull();
  const keys = [
    notebookKey(url, "x", owner),
    notebookKey(url, "x", a),
    notebookKey(url, "y", a),
    notebookKey(url, "x", { ...a, device_id: "b" }),
    notebookKey("http://localhost:9000", "x", a),
  ];
  expect(new Set(keys).size).toBe(keys.length);
  expect(keys).not.toContain(null);
  expect(notebookKey(url + "/?token=demo", "x", owner)).toBe(keys[0]);
});
