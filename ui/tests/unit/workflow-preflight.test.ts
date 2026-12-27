import { describe, it, expect } from "vitest";
import type { WorkflowChecked } from "@/contracts";
import type { Def, Step } from "@/features/workflows/model";
import { routes, effectOf } from "@/features/workflows/preflight";

const ask: Step = { id: "ask", kind: "human", config: { deadline: "2h" } };
const draft: Def = {
  nodes: [
    { id: "first", kind: "trigger" },
    ask,
    { id: "send", kind: "http" },
    { id: "other", kind: "trigger" },
  ],
  edges: [
    { from: "first", to: "ask" },
    { from: "ask", port: "yes", to: "send" },
    { from: "other", to: "send" },
  ],
};
describe("paths before a workflow runs", () => {
  it("tracks both ways into a shared action and selects an unanswered path if there is one", () => {
    const all = routes(draft);
    expect(all.steps.map((n) => n.id)).toEqual(["first", "other", "ask", "send"]);
    expect(all.unanswered.has("send")).toBe(true);
    expect(all.path("send")[0]?.step.id).toBe("other");
    const one = routes(draft, "first");
    expect(one.unanswered.has("send")).toBe(false);
    expect(one.path("send").map(({ step, via }) => [step.id, via?.port])).toEqual([
      ["first", undefined],
      ["ask", "yes"],
      ["send", undefined],
    ]);
  });
  it.each([
    ["timeout", "stop", true],
    ["error", "branch", true],
    ["out", "continue", true],
    ["out", "stop", false],
    ["yes", "continue", false],
  ] as const)("checks %s when failure policy is %s", (port, on_error, expected) => {
    const def: Def = {
      nodes: draft.nodes.map((n) => (n === ask ? { ...n, on_error } : n)),
      edges: [...draft.edges, { from: "ask", to: "send", port }],
    };
    expect(routes(def, "first").unanswered.has("send")).toBe(expected);
  });
  it("terminates on cycles, flags missing steps and avoids invented starts", () => {
    const r = routes(
      { ...draft, edges: [...draft.edges, { from: "send", to: "ask" }, { from: "ask", to: "gone" }] },
      "first",
    );
    expect(r.broken).toBe(true);
    expect(r.path("send")).toHaveLength(3);
    expect(r.steps).toHaveLength(3);
    expect(routes(draft, "unknown").steps).toEqual([]);
    expect(routes({ nodes: [ask], edges: [] }).starts).toEqual([]);
  });
  it("does not assign the engine's conservative default effect to a missing tool", () => {
    const check: WorkflowChecked = {
      ok: false,
      starts: [],
      reads: [],
      effects: { x: "admin" },
      problems: [
        { node: "x", severity: "error", code: "unknown_tool", message: "Unknown", fix: "Check name" },
      ],
    };
    const step: Step = { id: "x", kind: "tool", config: { tool: "missing.search" } };
    expect(effectOf(step, check)).toBe("unknown");
    expect(effectOf({ ...step, id: "y" }, check)).toBe("unknown");
    expect(effectOf({ ...step, kind: "agent" }, check)).toBe("dynamic");
    expect(effectOf(step, { ...check, ok: true, effects: { x: "spend" }, problems: [] })).toBe("spend");
  });
});
