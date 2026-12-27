import type { Approval } from "@/contracts";
import { expect, it } from "vitest";
import { batches, localText } from "@/features/approvals/batch";

function write(n: number, path = "note" + n + ".txt"): Approval {
  return {
    id: "r" + n,
    title: "Write",
    summary: "Save",
    created_at: 1,
    updated_at: 1,
    expires_at: Date.now() + 60000,
    state: "pending",
    effect: "write",
    tool: "files.write",
    workspace_id: "ws",
    actor: { kind: "agent", agent_id: "a", run_id: "one" },
    agents: ["a"],
    because: "No standing permission covers this yet.",
    input: { path, text: "Draft" },
    facts: {
      bound: "c".repeat(64),
      shown: [
        { label: "Where", text: path },
        { label: "It is", text: "New" },
        { label: "Written", text: path, digest: "d".repeat(64) },
        { label: "Text", text: "Draft" },
        { label: "After your yes", text: "Written" },
      ],
    },
  };
}
it("limits reviews to one run, agent, workspace, and ten unique names", () => {
  const a = write(0);
  const other = write(1);
  expect(
    batches(
      [
        a,
        write(2, "NOTE0.txt"),
        { ...other, workspace_id: "elsewhere" },
        { ...other, actor: { kind: "agent", agent_id: "a", run_id: "two" } },
        { ...other, actor: { kind: "agent", agent_id: "b", run_id: "one" }, agents: ["b"] },
      ],
      "ws",
    ),
  ).toEqual([]);
  expect(
    batches(
      Array.from({ length: 15 }, (_, i) => write(i)),
      "ws",
    )[0],
  ).toHaveLength(10);
});
it("keeps incomplete, shared, sensitive, or different requests on their own cards", () => {
  const a = write(0);
  const input = { path: "note0.txt", text: "Draft" };
  const bad: Partial<Approval>[] = [
    { agents: ["a", "b"] },
    { effect: "send" },
    { tool: "other.write" },
    { state: "declined" },
    { because: "Explicit ask" },
    { input: { ...input, base64: "x" } },
    { input: { ...input, attach_to_reply: true } },
    { facts: { ...a.facts, bound: null } },
    { facts: { ...a.facts, recipient: "other" } },
    {
      facts: {
        ...a.facts,
        shown: a.facts.shown!.map((x) =>
          x.label === "It is" ? { label: "Size", text: "2", before: "1" } : x,
        ),
      },
    },
  ];
  for (const change of bad) expect(localText({ ...a, ...change }, "ws")).toBeUndefined();
  for (const path of ["Linked/team/file.txt", "../old.txt", ".env", "/outside"])
    expect(localText(write(3, path), "ws")).toBeUndefined();
});
