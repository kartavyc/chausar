import { expect, it } from "vitest";
import { connectionFeedback, refusedLine } from "@/features/workflows/connection-feedback";
import { connect, connectionIssue, edge } from "@/features/workflows/connections";
import { addStep, copy, type Def, paste } from "@/features/workflows/model";

const def: Def = {
  nodes: [
    { id: "start", kind: "trigger", config: { on: "manual" } },
    { id: "picture", kind: "media", config: { tool: "content.image_edit", input: { export: "png" } } },
    { id: "write", kind: "tool", config: { tool: "files.write" } },
    { id: "read", kind: "tool", config: { tool: "files.read" } },
    { id: "check", kind: "condition", config: { expression: "true" } },
    { id: "finish", kind: "end", config: {} },
  ],
  edges: [edge("start", "out", "picture"), edge("picture", "out", "write"), edge("picture", "out", "check")],
};

it("matches the value type at both ends and still accepts legacy ordering lines", () => {
  expect(connectionIssue(def, edge("picture", "out", "finish", "image"))).toBeUndefined();
  expect(connectionIssue(def, edge("picture", "out", "finish", "file"))).toBe("source_data");
  const pdf: Def = {
    ...def,
    nodes: def.nodes.map((n) =>
      n.id === "picture" ? { ...n, config: { tool: "content.image_edit", input: { export: "pdf" } } } : n,
    ),
  };
  expect(connectionIssue(pdf, edge("picture", "out", "finish", "image"))).toBe("source_data");
  expect(connectionIssue(def, edge("picture", "out", "check", "image"))).toBe("target_data");
  expect(connectionIssue(def, edge("picture", "no", "check", "image"))).toBe("no_output");
  expect(connectionIssue(def, edge("check", "yes", "finish"))).toBeUndefined();
  expect(connectionIssue(def, edge("check", "out", "finish"))).toBe("no_output");
  expect(connectionIssue(def, edge("write", "out", "read", "file"))).toBeUndefined();
  expect(connectionIssue(def, edge("write", "out", "check", "file"))).toBe("target_data");
  expect(connectionIssue(def, edge("write", "out", "check"))).toBeUndefined();
});

it("preserves a selected type through reconnect, copying and explicit repair", () => {
  const file = edge("write", "out", "read", "file");
  const linked = connect(def, file.from, "out", file.to, undefined, file.type);
  expect(linked.edges).toContainEqual(file);
  expect(connect(linked, "write", "out", "check", file)).toBe(linked);
  expect(connect(linked, "write", "out", "read")).toBe(linked);
  expect(connect(linked, "write", "out", "finish", file).edges).toContainEqual({ ...file, to: "finish" });
  expect(paste(def, copy(linked, ["write", "read"])).def.edges.at(-1)?.type).toBe("file");
  expect(connect(linked, "write", "out", "read", file, null).edges.at(-1)).toEqual({
    from: "write",
    to: "read",
  });
  expect(addStep(linked, { kind: "wait", title: "Pause", config: {} }, { on: file })).toMatchObject({
    def: linked,
    id: "",
    issue: "target_data",
  });
});

it("refuses a reconnect or insertion started before another edit changed the line's data type", () => {
  const earlier = edge("write", "out", "read", "file");
  const current = edge("write", "out", "read");
  const graph = { ...def, edges: [...def.edges, current] };
  expect(connectionIssue(graph, edge("write", "out", "finish", "file"), earlier)).toBe("changed");
  expect(connect(graph, "write", "out", "finish", earlier)).toBe(graph);
  expect(addStep(graph, { kind: "wait", title: "Pause", config: {} }, { on: earlier })).toMatchObject({
    def: graph,
    id: "",
  });
  expect(connect(graph, "picture", "yes", "finish", current)).toBe(graph);
  expect(connect(graph, "check", "yes", "finish", current).edges).toContainEqual(
    edge("check", "yes", "finish"),
  );
});

it("does not let a typed line pull the step after a Repeat into its body", () => {
  const loop: Def = {
    nodes: [
      { id: "repeat", kind: "each", config: { items: [1] } },
      { id: "body", kind: "transform", config: { value: "A note" } },
      { id: "after", kind: "end", config: {} },
    ],
    edges: [edge("repeat", "item", "body"), edge("repeat", "done", "after")],
  };
  expect(connect(loop, "body", "out", "repeat").edges).toContainEqual(edge("body", "out", "repeat"));
  expect(connectionIssue(loop, edge("body", "out", "after", "text"))).toBe("crosses_loop");
  expect(connect(loop, "body", "out", "after", undefined, "text")).toBe(loop);
  const broken = edge("body", "out", "after", "text");
  const draft = { ...loop, edges: [...loop.edges, broken] };
  expect(connectionIssue(draft, broken, broken)).toBe("crosses_loop");
  expect(connect(draft, "body", "out", "after", broken, null)).toBe(draft);
});

it("offers text on the named paths where steps produce text", () => {
  const graph: Def = {
    inputs: [
      { id: "brief", kind: "text" },
      { id: "source", kind: "file" },
    ],
    nodes: [
      ...def.nodes,
      { id: "switch", kind: "switch", config: { value: "Route {{ item }}", cases: [{ id: "selected" }] } },
      { id: "repeat", kind: "each", config: { items: ["First", "Second"] } },
      { id: "approval", kind: "human", config: { question: "Continue?", choices: [{ id: "declined" }] } },
      { id: "render", kind: "transform", config: { value: "{{ trigger.brief }} / {{ item }}" } },
      { id: "value", kind: "transform", config: { value: " {{ trigger.brief }} " } },
    ],
    edges: [],
  };
  for (const [from, port, to, type] of [
    ["start", "out", "check", "text"],
    ["start", "out", "read", "file"],
    ["switch", "selected", "finish", "text"],
    ["switch", "other", "finish", "text"],
    ["repeat", "item", "switch", "text"],
    ["approval", "declined", "finish", "text"],
    ["approval", "out", "finish", "text"],
    ["render", "out", "finish", "text"],
  ] as const) {
    expect(connectionIssue(graph, edge(from, port, to, type)), `${from}:${port}`).toBeUndefined();
  }
  expect(connectionIssue(graph, edge("check", "no", "finish", "text"))).toBe("source_data");
  expect(connectionIssue(graph, edge("switch", "no", "finish", "text"))).toBe("no_output");
  expect(connectionIssue(graph, edge("repeat", "done", "finish", "text"))).toBe("source_data");
  expect(connectionIssue(graph, edge("value", "out", "finish", "text"))).toBe("source_data");
});

it("matches save feedback to the exact path even when two lines reach the same step", () => {
  const other = edge("check", "yes", "finish");
  const rejected = edge("check", "no", "finish", "text");
  const graph = {
    ...def,
    nodes: def.nodes.map((n) => ({
      ...n,
      title: n.id === "check" ? "Review" : n.id === "finish" ? "Close" : n.id,
    })),
    edges: [other, edge("check", "no", "finish"), rejected],
  };
  const failure = {
    node: "check",
    from: "check",
    port: "no",
    to: "finish",
    type: "text",
    reason: "source_data",
  };
  expect(refusedLine(graph, failure)).toBe(rejected);
  expect(connectionFeedback(graph, rejected, failure.reason)).toMatchObject({
    message: "Review does not provide Text on No for Close.",
    fix: expect.stringContaining("Order only"),
  });
});
