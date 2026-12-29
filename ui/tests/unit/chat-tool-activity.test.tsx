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
  useHas: () => true,
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useMay: mayRead,
  useOwner: () => true,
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

const button = (words: string) =>
  dom.body.find((el) => el.tagName === "BUTTON" && el.textContent === words)[0]!;

it.each(["complete", "failed", "stopped"] as const)(
  "keeps a legacy running call in a %s message without claiming an outcome or spinning",
  async (state) => {
    const stale = { ...calls[0]!, state: "running" as const };
    await render([stale, decision, { ...calls[1]!, state: "waiting" }], state);
    expect(activity().textContent).toContain("1 cut short");
    expect(activity().textContent).toContain("Decision requested for review shelf 2");
    expect(activity().textContent).not.toContain("Working");
    await click(activity());
    expect(list()?.textContent).toContain("Review shelf 1");
    expect(list()?.textContent).toContain("Cut short");
    expect(list()?.textContent).not.toMatch(/Working|Done|Waiting for you|PRIVATE_ARGUMENT/);
    expect(dom.body.find((el) => !!el.getAttribute("class")?.includes("spinner"))).toHaveLength(0);
    expect(dom.body.textContent).toContain("Review the sample order");
    expect(stale.state).toBe("running");
  },
);

it("stops presenting a superseded writer as live even before the final message refresh", async () => {
  const active = { ...calls[0]!, state: "running" as const };
  await render([active], "writing");
  expect(list()?.textContent).toContain("Working");
  await act(async () => root.render(<Parts parts={[active]} liveRun={false} activityMessage={reply} />));
  expect(activity().textContent).toContain("1 cut short");
  expect(dom.body.textContent).not.toContain("Working");
  expect(activity().getAttribute("aria-expanded")).toBe("false");
});

it.each([
  [
    "en",
    "88 earlier steps",
    "Show failed and interrupted steps",
    "Show all steps",
    "24 did not work",
    "2 sites requested",
  ],
  ["hi", "88 पिछले कदम", "असफल और अधूरे कदम दिखाएँ", "सभी चरण दिखाएँ", "24 नहीं हुए", "2 साइटों के लिए अनुरोध"],
] as const)(
  "reveals earlier attempts and filters failures in a long live chain in %s",
  async (language, earlier, problems, all, failed, sites) => {
    prefs.set({ ...initialPrefs, language });
    const chain = Array.from({ length: 94 }, (_, i): ToolPart => ({
      ...calls[0]!,
      call: "lookup-" + i,
      name: "web.fetch",
      input: {
        url: "https://" + (i % 2 ? "shop" : "notes") + ".example/PRIVATE_ARGUMENT?name=PRIVATE_ARGUMENT",
      },
      summary: "Read https://shop.example/PRIVATE_ARGUMENT",
      state: i < 24 ? "failed" : i === 93 ? "running" : "done",
    }));
    await render([chain[0]!, decision, ...chain.slice(1)], "writing");
    expect(activity().textContent).toContain(failed);
    expect(activity().textContent).toContain(sites);
    expect(list()?.textContent).toContain("https://shop.example");
    await click(button(earlier));
    expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(94);
    expect(button(problems).getAttribute("aria-controls")).toBe(list()?.getAttribute("id"));
    await click(button(problems));
    expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(24);
    expect(dom.body.textContent).not.toContain("PRIVATE_ARGUMENT");
    expect(dom.body.textContent).toContain("Review the sample order");
    await click(button(all));
    expect(list()?.find((el) => el.tagName === "LI")).toHaveLength(94);
  },
);

it("keeps snapshots of the same run independent even when its current plan differs", async () => {
  readRun.mockReturnValue({ data: { ...timing, plan: [{ text: "A later plan", state: "active" }] } });
  const parts: Part[] = [
    calls[0]!,
    { type: "plan", steps: [{ state: "active", text: "Compare **रंग** 🎨" }] },
  ];
  await render(parts, "complete");
  expect(dom.body.textContent).toContain("Plan at this point");
  expect(dom.body.textContent).toContain("Compare रंग 🎨");
  expect(dom.body.textContent).toContain("Last active step");
  expect(dom.body.textContent).not.toMatch(/A later plan|in progress|All 1 steps done/);
});

it("offers the matching recovery only and keeps uncertain actions away from retry", async () => {
  const error = { code: "missing" as const, message: "A missing record.", data: { need: "record" } };
  await render([{ type: "error", error }], "failed");
  expect(dom.body.textContent).not.toContain("AI settings");
  await render([{ type: "error", error: { ...error, data: { need: "provider" } } }], "failed");
  expect(dom.body.textContent).toContain("AI settings");
  mayRead.mockReturnValue(false);
  await render(
    [
      {
        type: "error",
        error: {
          ...error,
          code: "uncertain",
          recovery: "Try again",
          data: { provider: "demo", receipt_id: "rct_sample" },
        },
      },
    ],
    "failed",
  );
  expect(dom.body.textContent).toContain("Check whether this happened");
  expect(dom.body.textContent).not.toMatch(/AI settings|Try again|Check the receipt/);
});

it("never turns a credit error into a purchase or a link supplied by the error", async () => {
  readRun.mockReturnValue({ data: [] });
  const error = {
    code: "budget_exceeded" as const,
    message: "Limit reached",
    recovery: "Check https://outside.invalid/buy",
    data: { provider: "https://outside.invalid", url: "https://outside.invalid/buy" },
  };
  await render([{ type: "error", error }], "failed");
  expect(dom.body.find((e) => e.tagName === "A").map((e) => e.getAttribute("href"))).toEqual([
    "/settings/ai?show=ai-accounts",
  ]);
  expect(dom.body.textContent).not.toMatch(/Buy credits|Review AI plan/);
});
