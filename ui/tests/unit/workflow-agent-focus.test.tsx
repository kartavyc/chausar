import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { WorkflowDraft } from "@/contracts";
import { agentFocus, latestDraft } from "@/features/workflows/agent-focus";
import { defOf } from "@/features/workflows/model";
import { Outline } from "@/features/workflows/outline";
import { prefs } from "@/kit/prefs";

const base = defOf({
  nodes: [
    { id: "a", kind: "trigger", title: "Start", config: { on: "manual" }, position: { x: 0, y: 0 } },
    { id: "b", kind: "end", title: "Finish", config: {}, position: { x: 200, y: 0 } },
  ],
  edges: [],
});
const result = (at: number, state: string, changes: unknown[] = []) =>
  ({
    id: "draft",
    updated_at: at,
    state,
    draft: { changes },
  }) as unknown as WorkflowDraft;
const initial = prefs.get();
afterEach(() => prefs.set(initial));

it("marks only existing steps from real changes while the reviewed base is still current", () => {
  const d = result(2, "writing", [
    { kind: "changed", node: "a" },
    { kind: "changed", node: "a" },
    { kind: "added", node: "new" },
    { kind: "settings" },
  ]);
  expect(agentFocus(base, base, d)).toEqual(["a"]);
  expect(agentFocus(base, { ...base, nodes: base.nodes.slice(1) }, d)).toEqual([]);
  expect(agentFocus(base, base, result(3, "cancelled", d.draft!.changes))).toEqual([]);
  expect(agentFocus(base, base, result(3, "ready", []))).toEqual([]);
});

it("ignores stale and unrelated events, including a late writing event after completion", () => {
  const writing = result(2, "writing");
  const ready = result(2, "ready");
  expect(latestDraft(writing, ready, "draft")).toBe(ready);
  expect(latestDraft(ready, writing, "draft")).toBe(ready);
  expect(latestDraft(ready, result(1, "writing"), "draft")).toBe(ready);
  expect(latestDraft(ready, { ...writing, id: "other", updated_at: 4 }, "draft")).toBe(ready);
});

it("labels the marked step in the list in English and Hindi without selecting it", () => {
  const view = () =>
    renderToStaticMarkup(
      <Outline def={base} names={{} as never} selected={[]} agentChanges={["a"]} onSelect={vi.fn()} />,
    );
  expect(view()).toContain("Agent suggests a change");
  expect(view()).toContain('aria-pressed="false"');
  prefs.set({ ...initial, language: "hi" });
  expect(view()).toContain("एजेंट ने बदलाव सुझाया है");
});
