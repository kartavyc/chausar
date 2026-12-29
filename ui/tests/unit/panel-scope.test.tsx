import { act, use } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { PanelRestoreTarget, PanelSlot } from "@/shell/panel-scope";
import type { PanelMemory } from "@/shell/panel-layout";
import { Document } from "./fake-dom";

let workspace: string;
let reader: string;
let place: { path: string; query: URLSearchParams };
let memory: PanelMemory;
let restore: HTMLSpanElement | null;
let root: ReturnType<typeof createRoot>;
const close = vi.fn();
const go = vi.fn();
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ url: "https://workshop.example" }),
  useWorkspace: () => ({ id: workspace }),
  useOp: () => ({ data: { role: "member", device_id: reader } }),
  useStatus: () => ({ state: "online" }),
}));
vi.mock("@/shell/router", () => ({
  usePlace: () => place,
  go: (...args: unknown[]) => go(...args),
}));
vi.mock("@/shell/panel", () => ({
  closePanel: () => close(),
  WindowPanels: (props: { memory: PanelMemory; restoreTarget: HTMLSpanElement | null }) => {
    memory = props.memory;
    restore = props.restoreTarget;
    return null;
  },
}));
function Page() {
  return <span ref={use(PanelRestoreTarget)} data-header="" />;
}
async function visit(address: string, room?: string) {
  const url = new URL(address, "https://workshop.example");
  place = { path: url.pathname, query: url.searchParams };
  await act(() =>
    root.render(
      <PanelSlot room={room}>
        <Page />
      </PanelSlot>,
    ),
  );
}
beforeEach(() => {
  workspace = "workshop";
  reader = "member-1";
  go.mockReset();
  close.mockReset();
  const doc = new Document();
  const view = Object.assign(new EventTarget(), {
    document: doc,
    HTMLIFrameElement: class {},
    location: { search: "" },
  });
  doc.defaultView = view;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", doc);
  const node = doc.createElement("div");
  doc.body.appendChild(node);
  root = createRoot(node as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

it("keeps each chat's tabs available to its header without writing a panel into the next address", async () => {
  const key = "file:paper";
  await visit("/chat/first?panel=file:paper");
  expect(restore?.getAttribute("data-header")).toBe("");
  const first = memory;
  first.save({ key, groups: [{ id: 0, active: key, tabs: [{ key, kept: true }] }] });
  await visit("/chat/second");
  expect(memory.load()).toBeUndefined();
  expect(go).not.toHaveBeenCalled();
  await visit("/chat/second?panel=run:print");
  await visit("/chat/first");
  expect(memory.load()?.groups[0]?.active).toBe(key);
  expect(go).not.toHaveBeenCalled();
  await visit("/chat/first?panel=file:paper");
  expect(close).not.toHaveBeenCalled();
  reader = "member-2";
  await visit("/chat/first");
  expect(memory.load()).toBeUndefined();
  expect(memory).not.toBe(first);
});

it("drops the previous selection when a dock switches rooms at the same URL", async () => {
  const url = "/chat?compact=1&panel=run:ink";
  await visit(url, "one");
  expect(close).not.toHaveBeenCalled();
  await visit(url, "two");
  expect(close).toHaveBeenCalledTimes(1);
  workspace = "warehouse";
  await visit(url, "one");
  expect(close).toHaveBeenCalledTimes(1);
});
