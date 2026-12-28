import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Message, Part, ToolPart } from "@/engine";
import { Parts } from "@/features/chat/parts";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const { readRun, mayRead } = vi.hoisted(() => ({ readRun: vi.fn(), mayRead: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useOp: readRun,
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useMay: mayRead,
}));
vi.mock("@/features/approvals/by-id", () => ({
  ApprovalById: () => <button type="button">Review the sample order</button>,
}));

const reply: Message = {
  id: "fixture-reply",
  seq: 1,
  workspace_id: "fixture-workspace",
  conversation_id: "fixture-chat",
  sender: { kind: "agent", agent_id: "fixture-agent" },
  state: "writing",
  parts: [],
  run_id: "fixture-run",
  pinned: false,
  reactions: [],
  created_at: 6000,
  updated_at: 30_000,
};
const timing = {
  id: reply.run_id,
  workspace_id: reply.workspace_id,
  conversation_id: reply.conversation_id,
  agent_id: "fixture-agent",
  state: "done",
  started_at: 5000,
  ended_at: 12_000,
};
const calls = Array.from({ length: 8 }, (_, i): ToolPart => ({
  type: "tool",
  name: "files.list",
  call: `call-${i + 1}`,
  title: `Review shelf ${i + 1}`,
  input: { folder: "PRIVATE_ARGUMENT" },
  output: "Echoed PRIVATE_ARGUMENT in result",
  state: "done",
}));
const decision = { type: "card", kind: "approval", id: "approval-fixture" } as const;

let dom: Document;
let root: Root;
const initialPrefs = prefs.get();

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  readRun.mockReset().mockReturnValue({ data: timing });
  mayRead.mockReset().mockReturnValue(true);
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(initialPrefs);
  vi.unstubAllGlobals();
});

function render(parts: Part[], state: Message["state"], showSteps = false) {
  return act(async () =>
    root.render(<Parts parts={parts} activityMessage={{ ...reply, state }} showSteps={showSteps} />),
  );
}

const activity = () =>
  dom.body.find((el) => el.tagName === "BUTTON" && !!el.getAttribute("aria-controls"))[0]!;
const list = () => dom.body.find((el) => el.tagName === "OL")[0];
const click = (el: Element) => act(async () => dispatch(dom.body, el, "click"));

it.each([
  {
    language: "en",
    name: "Tool activity",
    earlier: "2 earlier steps",
    live: "Working · 8 tool calls",
    done: "8 tool calls · 7 s",
  },
  {
    language: "hi",
    name: "टूल की गतिविधि",
    earlier: "2 पिछले कदम",
    live: "चल रहा है · साधन का 8 बार उपयोग",
    done: "साधन का 8 बार उपयोग · 7 से.",
  },
] as const)("shows a six-call window and folds to the run duration in $language", async (copy) => {
  prefs.set({ ...initialPrefs, language: copy.language, showToolNames: false });
  const parts = [...calls.slice(0, 2), decision, ...calls.slice(2)];
  await render(parts, "writing");
  expect(activity().getAttribute("aria-expanded")).toBe("true");
  const regionId = activity().getAttribute("aria-controls");
  expect(list()?.parentNode?.parentNode?.getAttribute("id")).toBe(regionId);
  expect(activity().textContent).toContain(copy.live);
  expect(list()?.getAttribute("aria-label")).toBe(copy.name);
  expect(list()?.getAttribute("start")).toBe("3");
  expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(6);
  expect(list()?.textContent).toContain("Review shelf 3");
  expect(list()?.textContent).toContain("Review shelf 8");
  expect(dom.body.textContent).toContain(copy.earlier);
  expect(dom.body.textContent).toContain("Review the sample order");
  expect(dom.body.textContent).not.toMatch(/Review shelf [12]|files\.list|PRIVATE_ARGUMENT/);
  expect(readRun).toHaveBeenLastCalledWith("runs.get", { id: reply.run_id }, { enabled: false });

  await click(activity());
  expect(activity().getAttribute("aria-expanded")).toBe("false");
  expect(dom.body.textContent).toContain("Review the sample order");
  await render([...parts, { ...calls[7]!, state: "failed" }], "writing");
  expect(activity().getAttribute("aria-expanded")).toBe("false");
  await click(activity());
  expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(6);

  await render([...parts, { type: "text", text: "The shelf check is ready." }], "complete");
  expect(activity().getAttribute("aria-controls")).toBe(regionId);
  expect(activity().getAttribute("aria-expanded")).toBe("false");
  expect(activity().textContent).toContain(copy.done);
  expect(list()).toBeUndefined();
  expect(dom.body.textContent).toContain("The shelf check is ready.");
  expect(dom.body.textContent).toContain("Review the sample order");
  expect(readRun).toHaveBeenLastCalledWith("runs.get", { id: reply.run_id }, { enabled: true });

  await act(async () => prefs.set((p) => ({ ...p, showToolNames: true })));
  await click(activity());
  expect(list()?.getAttribute("start")).toBe("1");
  expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(8);
  expect(list()?.find((el) => el.tagName === "CODE" && el.textContent === "files.list")).toHaveLength(8);
  expect(list()?.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  expect(list()?.textContent).toContain("Review shelf 1");
  expect(dom.body.textContent).not.toContain("PRIVATE_ARGUMENT");
});

it("keeps older waiting decisions discoverable and withholds timing without permission", async () => {
  mayRead.mockReturnValue(false);
  const parts = [{ ...calls[0]!, state: "waiting" as const }, ...calls.slice(1)];
  await render(parts, "writing");
  expect(activity().textContent).toContain("Waiting for your answer: review shelf 1");
  expect(list()?.textContent).not.toContain("Review shelf 1");
  await render(parts, "complete", true);
  expect(activity().getAttribute("aria-expanded")).toBe("true");
  expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(8);
  expect(activity().textContent).not.toContain("7 s");
  expect(readRun).toHaveBeenLastCalledWith("runs.get", { id: reply.run_id }, { enabled: false });
});
