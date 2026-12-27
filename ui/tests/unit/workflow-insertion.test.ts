import { expect, it } from "vitest";
import { type Def, type NewStep, addStep, configure, connect, looseSteps } from "@/features/workflows/model";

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

it("preserves approval paths when choices change and replaces only the selected line", () => {
  const approval: Def = {
    nodes: [
      { id: "start", kind: "trigger" },
      {
        id: "approval",
        kind: "human",
        config: { question: "Continue?", choices: [{ id: "go", label: "Go" }] },
      },
      { id: "model", kind: "model" },
      { id: "finish", kind: "end" },
    ],
    edges: [
      { from: "start", to: "approval" },
      { from: "approval", to: "finish" },
      { from: "approval", port: "go", to: "model" },
    ],
  };
  const edited = configure(approval, "approval", { choices: [{ id: "later", label: "Later" }] });
  expect(edited.edges).toBe(approval.edges);
  const line = edited.edges[2]!;
  expect(connect(edited, "approval", "later", "start", line)).toBe(edited);
  expect(connect(edited, "model", "later", "finish", line)).toBe(edited);
  expect(connect(edited, "finish", "out", "model", line)).toBe(edited);
  expect(connect(edited, "approval", "out", "finish", line)).toBe(edited);
  expect(connect(edited, "approval", "later", "model", line).edges).toEqual([
    ...edited.edges.slice(0, 2),
    { ...line, port: "later" },
  ]);
});

it("allows a Repeat return and rejects paths across its boundary", () => {
  const loop: Def = {
    nodes: [
      { id: "start", kind: "trigger" },
      { id: "repeat", kind: "each" },
      { id: "model", kind: "model" },
      { id: "done", kind: "end" },
    ],
    edges: [
      { from: "start", to: "repeat" },
      { from: "repeat", port: "item", to: "model" },
      { from: "repeat", port: "done", to: "done" },
    ],
  };
  expect(connect(loop, "repeat", "out", "model")).toBe(loop);
  expect(connect(loop, "start", "out", "model")).toBe(loop);
  expect(connect(loop, "model", "out", "done")).toBe(loop);
  expect(connect(loop, "model", "out", "repeat").edges).toEqual([
    ...loop.edges,
    { from: "model", to: "repeat" },
  ]);
});

it("keeps the original line when inserting a Repeat would pull a merge into its body", () => {
  const other = { from: "review", port: "no", to: "offer" };
  const merge = { ...def, edges: [...def.edges, other] };
  const repeat: NewStep = { kind: "each", title: "Repeat", config: { items: [1, 2] } };
  expect(addStep(merge, repeat, { on: left, via: "item" })).toMatchObject({
    def: merge,
    issue: "crosses_loop",
  });
  const x = addStep(merge, repeat, { on: left, via: "done" });
  expect(x.def.edges).toContainEqual({ from: x.id, port: "done", to: "offer" });
  expect(x.def.edges).toContainEqual(other);
});
