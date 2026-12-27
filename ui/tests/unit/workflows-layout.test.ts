import { describe, expect, it } from "vitest";
import type { WorkflowDefinition } from "@/contracts";
import { ACROSS, WIDTH, defOf, addStep, verticalLinks } from "@/features/workflows/model";

describe("Opening workflows without coordinates", () => {
  it("places parents before children without reordering, mutating or reconnecting steps", () => {
    const original: WorkflowDefinition = {
      nodes: [
        { id: "finish", kind: "end" },
        { id: "start", kind: "trigger", config: { on: "manual" } },
        { id: "branch", kind: "condition" },
      ],
      edges: [
        { from: "branch", to: "finish", port: "yes" },
        { from: "start", to: "branch" },
      ],
    };
    const supplied = structuredClone(original);
    const drawing = defOf(original);
    expect(drawing.nodes.map((n) => n.id)).toEqual(["finish", "start", "branch"]);
    expect(drawing.nodes.map((n) => n.position?.x ?? 0)).toEqual([2 * ACROSS, 0, ACROSS]);
    expect(original).toEqual(supplied);
    expect(drawing.edges).toBe(original.edges);
    expect(defOf(drawing)).toEqual(drawing);
  });
  it("keeps deliberate positions and leaves room for long lists of choices", () => {
    const where = { x: ACROSS + 20, y: 5 };
    const original: WorkflowDefinition = {
      nodes: [
        { id: "start", kind: "trigger", position: { x: 0, y: 0 } },
        {
          id: "a",
          kind: "human",
          position: { x: 0, y: 0 },
          config: { choices: Array.from({ length: 10 }, (_, i) => ({ id: String(i) })) },
        },
        { id: "b", kind: "end", position: { x: 0, y: 0 } },
        { id: "kept", kind: "end", position: where },
      ],
      edges: [
        { from: "start", to: "a" },
        { from: "start", to: "b" },
      ],
    };
    const drawing = defOf(original);
    expect(drawing.nodes.at(-1)?.position).toBe(where);
    const [a, b] = drawing.nodes.slice(1, 3).map((n) => n.position!);
    expect(Math.abs(a!.x - where.x)).toBeLessThan(WIDTH);
    expect(a!.y).toBeGreaterThan(where.y + 90);
    expect(b!.y - a!.y).toBeGreaterThan(10 * 24 + 90);
    expect(defOf(drawing).nodes).toBe(drawing.nodes);
  });
  it("does not depend on a valid workflow to make every card reachable", () => {
    const nodes: WorkflowDefinition["nodes"] = ["a", "b", "c"].map((id) => ({
      id,
      kind: "tool",
      position: { x: 100, y: 200 },
    }));
    const original = {
      nodes,
      edges: [
        { from: "c", to: "b" },
        { from: "b", to: "c" },
      ],
    };
    const drawing = defOf(original);
    expect(defOf(original)).toEqual(drawing);
    expect(new Set(drawing.nodes.map((n) => JSON.stringify(n.position))).size).toBe(3);
  });
});

it("keeps a vertical chain aligned when inserting a step, and avoids branch outlets", () => {
  const d = defOf({
    nodes: [
      { id: "a", kind: "trigger", position: { x: 0, y: 0 } },
      { id: "b", kind: "end", position: { x: 0, y: 120 } },
      { id: "x", kind: "condition", position: { x: 400, y: 100 } },
      { id: "y", kind: "end", position: { x: 400, y: 270 } },
    ],
    edges: [
      { from: "a", to: "b" },
      { from: "x", to: "y", port: "yes" },
    ],
  });
  expect([...verticalLinks(d).down]).toEqual(["a"]);
  const { id, def } = addStep(d, { kind: "wait", title: "Wait", config: {} }, { on: { from: "a", to: "b" } });
  expect([...verticalLinks(def).top].sort()).toEqual([id, "b"].sort());
  expect(def.nodes.find((n) => n.id === "y")?.position).toEqual({ x: 400, y: 270 });
  expect(def.nodes.find((n) => n.id === "b")?.position?.y).toBeGreaterThan(220);
  expect(d.nodes[1]?.position?.y).toBe(120);
});
