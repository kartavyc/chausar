import { expect, it } from "vitest";
import { type Def, type NewStep, addStep, connect, looseSteps } from "@/features/workflows/model";

const left = { from: "review", port: "yes", to: "offer" };
const right = { from: "review", port: "no", to: "stop" };
const def: Def = {
  nodes: [
    { id: "review", kind: "condition", position: { x: 0, y: 0 } },
    { id: "offer", kind: "end", position: { x: 300, y: 0 } },
    { id: "stop", kind: "end", position: { x: 300, y: 200 } },
    { id: "spare", kind: "wait", config: { for: "7d" }, timeout_secs: 3600, position: { x: 650, y: 360 } },
  ],
  edges: [left, right],
};
const step: NewStep = { kind: "condition", title: "Check terms", config: {} };
it("keeps the original line and exact object for stale, ambiguous or unsupported insertions", () => {
  for (const kind of ["trigger", "end", "condition", "each"] as const)
    expect(addStep(def, { ...step, kind }, { on: left }).def).toBe(def);
  expect(addStep(def, step, { on: left, via: "missing" }).def).toBe(def);
  expect(addStep(def, step, { on: { ...left, port: "no" }, via: "yes" }).def).toBe(def);
  expect(addStep(def, step, { on: { ...right, to: "missing" }, via: "no" }).def).toBe(def);
});
it("preserves the original condition and other branch, continuing via the chosen answer only", () => {
  const x = addStep(def, step, { on: left, via: "no" });
  expect(x.def.edges).toEqual([{ ...left, to: x.id }, { from: x.id, to: "offer", port: "no" }, right]);
  expect(x.def.nodes.find((n) => n.id === "stop")).toBe(def.nodes[2]);
  expect(def.edges).toEqual([left, right]);
  expect(def.nodes[1]?.position).toEqual({ x: 300, y: 0 });
});
it("only a loose step from this draft can be moved, retaining its identity, references and settings", () => {
  const [existing] = looseSteps(def);
  expect(existing?.id).toBe("spare");
  const reused: NewStep = { kind: "wait", title: "Wait", config: {}, existing };
  const x = addStep(def, reused, { on: left });
  expect(x.id).toBe("spare");
  expect(x.def.nodes).toHaveLength(4);
  expect(x.def.nodes[3]).toMatchObject({ id: "spare", config: { for: "7d" }, timeout_secs: 3600 });
  expect(looseSteps(x.def)).toEqual([]);
  expect(addStep(x.def, reused, { on: right }).def).toBe(x.def);
  const other = structuredClone(def);
  expect(addStep(other, reused, { on: left }).def).toBe(other);
});

it("only connects through an outlet the current step provides", () => {
  expect(connect(def, "spare", "yes", "stop")).toBe(def);
  expect(connect(def, "review", "out", "spare")).toBe(def);
  expect(connect(def, "review", "yes", "spare").edges).toContainEqual({
    from: "review",
    port: "yes",
    to: "spare",
  });
});
