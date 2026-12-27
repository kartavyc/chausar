import { expect, it } from "vitest";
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
  expect(connectionIssue(def, edge("picture", "out", "finish", "file"))).toBe("incompatible_data");
  const pdf: Def = {
    ...def,
    nodes: def.nodes.map((n) =>
      n.id === "picture" ? { ...n, config: { tool: "content.image_edit", input: { export: "pdf" } } } : n,
    ),
  };
  expect(connectionIssue(pdf, edge("picture", "out", "finish", "image"))).toBe("incompatible_data");
  expect(connectionIssue(def, edge("picture", "out", "check", "image"))).toBe("incompatible_data");
  expect(connectionIssue(def, edge("picture", "no", "check", "image"))).toBe("no_output");
  expect(connectionIssue(def, edge("check", "yes", "finish"))).toBeUndefined();
  expect(connectionIssue(def, edge("check", "out", "finish"))).toBe("no_output");
  expect(connectionIssue(def, edge("write", "out", "read", "file"))).toBeUndefined();
  expect(connectionIssue(def, edge("write", "out", "check", "file"))).toBe("incompatible_data");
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
    issue: "incompatible_data",
  });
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
});
