import { expect, test } from "vitest";
import { instructionRestore } from "@/features/agents/instruction-history";

const version = { id: "earlier", instructions: "", restored: false, created_at: 1760000000000 };
const history = { current: "Check the proofs.\nThen log the count.", revision: "one", versions: [version] };
const review = { current: history.current, revision: history.revision, version };

test("a reviewed empty version is restored using the exact revision and version id", () => {
  expect(instructionRestore("agent", history.current, history, review)).toEqual({
    id: "agent",
    version_id: "earlier",
    revision: "one",
  });
});

test("same text and a mismatch with the saved instructions prevent restore", () => {
  const same = { ...version, instructions: history.current };
  expect(
    instructionRestore(
      "agent",
      history.current,
      { ...history, versions: [same] },
      { ...review, version: same },
    ),
  ).toBeUndefined();
  expect(instructionRestore("agent", history.current + " ", history, review)).toBeUndefined();
});

test("a refreshed revision requires review even if the current text changed back", () => {
  expect(
    instructionRestore("agent", history.current, { ...history, revision: "two" }, review),
  ).toBeUndefined();
  expect(
    instructionRestore("agent", history.current, { ...history, current: "Newer" }, review),
  ).toBeUndefined();
  expect(instructionRestore("agent", history.current, { ...history, versions: [] }, review)).toBeUndefined();
  const changed = { ...version, instructions: "Another version at this id" };
  expect(
    instructionRestore("agent", history.current, { ...history, versions: [changed] }, review),
  ).toBeUndefined();
});
