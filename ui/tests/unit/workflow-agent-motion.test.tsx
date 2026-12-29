import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { cursorStops, useAgentMotion } from "@/features/workflows/agent-cursor";
import { savedChanges } from "@/features/workflows/agent-review";
import { defOf } from "@/features/workflows/model";
import { prefs } from "@/kit/prefs";

vi.mock("@xyflow/react", () => ({
  useReactFlow: () => ({ getViewport: () => ({ x: 12, y: 48, zoom: 0.8 }) }),
}));
const original = prefs.get();
afterEach(() => {
  vi.unstubAllGlobals();
  prefs.set(original);
});

const def = defOf({
  nodes: [
    { id: "start", kind: "trigger", title: "Start", position: { x: 0, y: 0 } },
    { id: "proof", kind: "human", title: "Check proof", position: { x: 0, y: 180 } },
    { id: "finish", kind: "end", title: "Finish", position: { x: 0, y: 360 } },
  ],
  edges: [{ from: "start", to: "proof" }],
});

it("reviews the actual before and after, including removed steps and changed settings", () => {
  const after = defOf({
    nodes: [
      def.nodes[0]!,
      { ...def.nodes[1]!, title: "Read proof", paused: true },
      { id: "new", kind: "end" },
    ],
    edges: [{ from: "proof", to: "new" }],
    settings: { timezone: "Asia/Kolkata" },
  });
  const compare = () => savedChanges(def, after, true);
  expect(compare()).toMatchObject([
    {
      kind: "changed",
      node: "proof",
      before: { title: "Check proof" },
      after: { title: "Read proof", paused: true },
    },
    { kind: "added", node: "new" },
    { kind: "removed", before: { id: "finish" } },
    { text: "Changed connections between steps", before: def.edges, after: after.edges },
    { kind: "settings", after: { settings: after.settings } },
  ]);
  expect(compare()[0]?.before).toEqual({ title: "Check proof" });
  prefs.set({ ...original, language: "hi" });
  expect(compare()[0]?.text).toBe("Check proof का नाम बदलकर Read proof किया");
});

it("follows only marked cards still present and visible, with a bounded tour", () => {
  const ids = ["gone", "finish", "proof"];
  expect(cursorStops(def, ids, (p) => p.y < 300)).toEqual([{ x: 0, y: 180 }]);
  const many = defOf({ nodes: Array.from({ length: 30 }, (_, i) => ({ id: "step_" + i, kind: "end" })) });
  expect(
    cursorStops(
      many,
      many.nodes.map((step) => step.id),
      () => true,
    ),
  ).toHaveLength(5);
});

it("moves once per fresh event, cancels on conflicts and respects system and app motion preferences", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", Object.assign(new EventTarget(), { hidden: false }));
  const system = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), { HTMLIFrameElement: class {}, matchMedia: () => system }),
  );
  const host = Object.assign(new EventTarget(), { nodeType: 1, tagName: "DIV", ownerDocument: document });
  const root = createRoot(host as unknown as HTMLElement);
  const cancel = vi.fn();
  const animate = vi.fn(() => ({ cancel }));
  const tip = vi.fn(() => ({ cancel: vi.fn() }));
  const cursor = {
    current: {
      closest: () => ({ getBoundingClientRect: () => ({ width: 800, height: 450 }) }),
      offsetLeft: 208,
      animate,
      firstElementChild: { animate: tip },
    } as unknown as HTMLDivElement,
  };
  type Props = Parameters<typeof useAgentMotion>[1];
  function Probe(props: Props) {
    useAgentMotion(cursor, props);
    return null;
  }
  const edits = new Map([
    ["proof", "changed"],
    ["finish", "added"],
  ] as const);
  const show = (props: Partial<Props>) =>
    act(() => root.render(<Probe def={def} edits={edits} {...props} />));
  try {
    await show({ revision: 1 });
    expect(animate).not.toHaveBeenCalled();
    await show({ revision: 2 });
    expect(animate).toHaveBeenCalledWith(
      expect.arrayContaining([
        expect.objectContaining({ transform: "translate3d(0px, 180px, 0)" }),
        expect.objectContaining({ transform: "translate3d(0px, 360px, 0)" }),
      ]),
      { duration: 1560 },
    );
    expect(tip).toHaveBeenCalledOnce();
    await show({ revision: 2, edits: new Map(edits) });
    expect(animate).toHaveBeenCalledOnce();
    await show({ revision: 3, edits: undefined });
    expect(cancel).toHaveBeenCalledOnce();
    await show({ revision: 3 });
    expect(animate).toHaveBeenCalledOnce();
    await show({ revision: 3, suggestion: "draft", proposed: ["proof"] });
    expect(animate).toHaveBeenCalledTimes(2);
    await act(() => {
      system.matches = true;
      system.dispatchEvent(new Event("change"));
    });
    expect(cancel).toHaveBeenCalledTimes(2);
    await show({ revision: 4 });
    await act(() => {
      system.matches = false;
      system.dispatchEvent(new Event("change"));
    });
    await act(() => prefs.set({ ...original, reduceMotion: true }));
    await show({ revision: 5 });
    expect(animate).toHaveBeenCalledTimes(2);
  } finally {
    await act(() => root.unmount());
  }
});
