import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { MeetingVisit } from "@/contracts";
import { type MeetingSelection, OnlineMeetings } from "@/features/chat/meeting-online";
import { Document } from "./fake-dom";

type Props = { children?: ReactNode; [name: string]: unknown };
const { call, on, refetch } = vi.hoisted(() => ({
  call: vi.fn(),
  on: new Map<string, Props>(),
  refetch: vi.fn(),
}));
const visits: MeetingVisit[] = ["visit-one", "visit-two"].map((id) => ({
  id,
  bot: `bot-${id}`,
  platform: "Google Meet",
  requested_at: 0,
  connection_id: "recall",
}));
vi.mock("@/engine", () => ({
  useCall: () => call,
  useOp: (op: string) => ({ refetch, data: op === "meetings.list" ? visits : [] }),
  asError: (e: unknown) => e,
}));
vi.mock("@/i18n", () => ({ t: (s: string) => s }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/chat/meeting-excerpts", () => ({ PrivateNotes: () => null }));
vi.mock("@/features/chat/meeting-history", () => ({
  reference: (visit: MeetingVisit) => visit.id,
  VisitHistory: ({ show }: { show: (v: MeetingVisit) => void }) => {
    for (const visit of visits) on.set(visit.id, { onClick: () => show(visit) });
    return null;
  },
}));
vi.mock("@/kit", () => ({
  Button: (p: Props) => (on.set(String(p.children), p), null),
  Checkbox: (p: Props) => (on.set(String(p.label), p), null),
  Textarea: (p: Props) => (on.set("textarea", p), null),
  Input: (p: Props) => (on.set("input", p), null),
  Field: (p: Props) => p.children,
  ErrorNote: () => null,
  Load: ({ query, children }: { query: { data: unknown }; children: (v: unknown) => ReactNode }) =>
    children(query.data),
}));

const ready = {
  live: "ready",
  incomplete: true,
  lines: [{ recording: 1, seconds: 4, participant_id: 7, name: "Ira Example", text: "Paper planets." }],
};
const pending = { live: "pending", incomplete: false, lines: [] };
let root: ReturnType<typeof createRoot>;
let fake: Document;
let snapshot: unknown;

beforeEach(async () => {
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  fake = new Document();
  vi.stubGlobal("document", fake);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  fake.defaultView = window;
  root = createRoot(fake.body as never);
  on.clear();
  snapshot = ready;
  call.mockReset();
  call.mockImplementation(async (op: string, input: { id: string }) => {
    switch (op) {
      case "meetings.status":
        return { phase: "recording", captions: "pending", can_leave: true, reply_review: input.id };
      case "meetings.transcript":
        if (snapshot instanceof Error) throw snapshot;
        return snapshot;
      case "meetings.review_ai":
        return { provider: "Paper AI", words: "@Chausar, when are the planets due?", review: "ai-review" };
      case "meetings.draft_answer":
        return { message: "I will check.", participant: input.id, usage: {} };
      default:
        return {};
    }
  });
  await act(async () => root.render(<OnlineMeetings scope="owner-workspace" close={() => {}} />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function press(name: string, event = "onClick", value?: unknown) {
  const handle = on.get(name)?.[event];
  expect(handle).toBeTypeOf("function");
  await act(async () => (handle as (v?: unknown) => void)(value));
}

async function watch(id: string) {
  await press(id);
  await press("Check status");
  await press("Show live transcript");
}

const calls = (op: string) => call.mock.calls.filter(([name]) => name === op);

it("keeps one private draft for repeated addressed chat and never sends it", async () => {
  await watch("visit-one");
  expect(fake.body.textContent).toContain("Ira Example");
  expect(fake.body.textContent).toContain("Some captions are missing from this view.");
  await press("textarea", "onChange", { target: { value: "Chausarland opens tomorrow." } });
  expect(on.get("Use chat message for a private answer")?.disabled).toBe(true);
  const pasted = "@Chausar, when are the planets due?";
  for (let at = 0; at < 2; at++) {
    await press("textarea", "onChange", { target: { value: pasted } });
    await press("Use chat message for a private answer");
  }
  expect(fake.body.find((e) => e.tagName === "H4").map((e) => e.textContent)).toEqual([
    "Private answer draft",
  ]);
  await press("Review AI and cost");
  await press("Send these meeting words to this AI and approve its charge for one draft.", "onChange", true);
  const draft = on.get("Draft an answer")!.onClick as () => void;
  await act(async () => (draft(), draft()));
  expect(calls("meetings.draft_answer")).toEqual([
    ["meetings.draft_answer", { id: "visit-one", ai_review: "ai-review", confirm_cost: true, pasted }],
  ]);
  await press("Put in reply box");
  expect(on.get("input")?.value).toBe("I will check.");
  expect(on.get("Send to everyone")?.disabled).toBe(true);
  expect(calls("meetings.review_reply")).toHaveLength(0);
  expect(calls("meetings.reply")).toHaveLength(0);
});

it("drops a late result after Leave and opens the next visit with an empty buffer", async () => {
  await watch("visit-one");
  let arrive: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)));
  await act(async () => vi.advanceTimersByTimeAsync(10_000));
  const signal = calls("meetings.transcript").at(-1)?.[2] as AbortSignal;
  expect(signal.aborted).toBe(false);
  await press("Leave meeting");
  expect(signal.aborted).toBe(true);
  expect(fake.body.textContent).not.toContain("Paper planets.");
  await press("Online meetings");
  snapshot = pending;
  await watch("visit-two");
  await act(async () => arrive(ready));
  expect(fake.body.textContent).toContain("Recall.ai has no captions ready for this visit.");
  expect(fake.body.textContent).not.toContain("Paper planets.");
  expect(fake.body.textContent).not.toContain("Some captions are missing from this view.");
  expect(calls("meetings.transcript").at(-1)?.[1]).toEqual({ id: "visit-two", live_review: "visit-two" });
});

it.each([
  ["archived response", { lines: ready.lines, incomplete: false }],
  [
    "unknown request field",
    Object.assign(new Error("Unknown field"), {
      code: "invalid_input",
      data: { unknown_fields: ["live_review"] },
    }),
  ],
])("reports a missing live adapter for an %s", async (_name, result) => {
  snapshot = result;
  await watch("visit-one");
  expect(fake.body.textContent).toContain("This engine does not support the live transcript.");
  expect(fake.body.textContent).not.toContain("Paper planets.");
});

it("keeps one row per snapshot and discards a caption suggestion when the source disappears", async () => {
  snapshot = {
    live: "ready",
    incomplete: false,
    lines: [
      { recording: 1, seconds: 2, participant_id: 8, name: "Neel Example", text: "The previous question." },
      {
        recording: 1,
        seconds: 4,
        participant_id: 7,
        name: "Ira Example",
        text: "Chausar, when?",
        ask: "ask",
      },
    ],
  };
  await watch("visit-one");
  await act(async () => vi.advanceTimersByTimeAsync(10_000));
  const rows = fake.body.find((e) => e.tagName === "LI");
  expect(rows.map((e) => e.textContent)).toEqual([
    "Neel Example0:02The previous question.",
    "Ira Example0:04Chausar, when?",
  ]);
  await press("Review a private answer");
  await press("Review AI and cost");
  expect(calls("meetings.review_ai")).toEqual([["meetings.review_ai", { id: "visit-one", line: "ask" }]]);
  snapshot = pending;
  await act(async () => vi.advanceTimersByTimeAsync(10_000));
  expect(fake.body.textContent).not.toContain("Private answer draft");
  expect(fake.body.textContent).toContain("Some captions are missing from this view.");
  expect(calls("meetings.draft_answer")).toHaveLength(0);
  expect(calls("meetings.reply")).toHaveLength(0);
});

it("reopens the same visit and reads captions again only after the participant is verified", async () => {
  let selection: MeetingSelection | undefined;
  const remember = (next?: MeetingSelection) => (selection = next);
  const render = (open: boolean) =>
    act(async () =>
      root.render(
        open ? (
          <OnlineMeetings scope="owner-workspace" close={() => {}} resume={selection} remember={remember} />
        ) : null,
      ),
    );
  await render(false);
  await render(true);
  await watch("visit-one");
  await press("textarea", "onChange", { target: { value: "@Chausar, a private question?" } });
  await press("Use chat message for a private answer");
  expect(selection).toEqual({ visit: visits[0], liveReview: "visit-one" });
  await render(false);

  let confirm: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (confirm = resolve)));
  await render(true);
  await act(async () => vi.advanceTimersByTimeAsync(0));
  expect(fake.body.textContent).toContain("Checking the participant before resuming live captions.");
  expect(fake.body.textContent).not.toContain("Paper planets.");
  expect(calls("meetings.transcript")).toHaveLength(1);

  await act(async () =>
    confirm({ phase: "recording", captions: "pending", can_leave: true, reply_review: "visit-one" }),
  );
  expect(calls("meetings.transcript").at(-1)?.[1]).toEqual({ id: "visit-one", live_review: "visit-one" });
  expect(fake.body.find((e) => e.tagName === "LI")).toHaveLength(1);
  expect(fake.body.textContent).not.toContain("a private question?");
  expect(calls("meetings.join")).toHaveLength(0);

  await press("Stop viewing");
  await render(false);
  await render(true);
  await act(async () => vi.advanceTimersByTimeAsync(0));
  expect(calls("meetings.transcript")).toHaveLength(2);
  expect(on.get("Show live transcript")).toBeDefined();
});

it("does not resume across a changed participant review or a late verification after closing", async () => {
  const resume: MeetingSelection = { visit: visits[0]!, liveReview: "old-review" };
  const remember = vi.fn();
  const open = () => (
    <OnlineMeetings scope="owner-workspace" close={() => {}} resume={resume} remember={remember} />
  );
  let confirm: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (confirm = resolve)));
  await act(async () => root.render(null));
  await act(async () => root.render(open()));
  await act(async () => vi.advanceTimersByTimeAsync(0));
  const request = calls("meetings.status")[0]?.[2] as AbortSignal;
  await act(async () => root.render(null));
  expect(request.aborted).toBe(true);
  await act(async () => root.render(open()));
  await act(async () => vi.advanceTimersByTimeAsync(0));
  await act(async () =>
    confirm({ phase: "recording", captions: "pending", can_leave: true, reply_review: "old-review" }),
  );
  expect(remember.mock.calls).toEqual([[{ visit: visits[0], liveReview: undefined }]]);
  expect(calls("meetings.transcript")).toHaveLength(0);
  expect(calls("meetings.join")).toHaveLength(0);
  expect(fake.body.textContent).not.toContain("Paper planets.");
});
