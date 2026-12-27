import { expect, test } from "vitest";
import type { RunCall, Source } from "../../src/contracts";
import { citedFile } from "../../src/features/chat/source-file";

const source: Source = {
  kind: "file",
  n: 1,
  title: "Offer.md",
  by: "chausar",
  id: "file_a",
  call_id: "read-a",
};
const file = {
  id: "file_a",
  workspace_id: "ws",
  state: "live",
  name: source.title,
  version: 3,
  sha256: "a".repeat(64),
  mime: "text/markdown",
  size: 42,
};
const call: RunCall = {
  run_id: "run",
  id: source.call_id,
  turn: 1,
  name: "files.read",
  title: "Read a file",
  effect: "read",
  input: { id: file.id, version: 1 },
  state: "done",
  output: { text: "Earlier offer", file },
  created_at: 1,
  updated_at: 1,
};

test("a citation keeps the bytes requested by its own call and never borrows a newer hash", () => {
  const other = { ...call, id: "read-b", input: { id: file.id } };
  expect(citedFile("ws", "run", source, [other, call])).toMatchObject({
    file_id: file.id,
    version: 1,
    sha256: undefined,
  });
  expect(citedFile("ws", "run", { ...source, call_id: other.id }, [call, other])).toMatchObject({
    version: 3,
    sha256: file.sha256,
  });
});

test("an unverified, missing or failed read cannot identify a file version", () => {
  const resolve = (overrides: Partial<RunCall>) =>
    citedFile("ws", "run", source, [{ ...call, ...overrides }]);
  expect(resolve({ name: "files.get" })).toBeUndefined();
  expect(resolve({ id: "different-call" })).toBeUndefined();
  expect(resolve({ run_id: "different-run" })).toBeUndefined();
  expect(resolve({ state: "failed" })).toBeUndefined();
  expect(resolve({ input: { id: "file_b" } })).toBeUndefined();
  expect(resolve({ input: { api: { query: "api" } } })).toBeUndefined();
  expect(resolve({ output: { file, note: "Not a text file" } })).toBeUndefined();
  expect(resolve({ output: { file: { ...file, id: "file_b" }, text: "Other" } })).toBeUndefined();
  expect(citedFile("elsewhere", "run", source, [call])).toBeUndefined();
  expect(citedFile("ws", "run", { ...source, by: "program" }, [call])).toBeUndefined();
  for (const version of [0, 4, 2.1, "2"]) expect(resolve({ input: { version } })).toBeUndefined();
});
