import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Connection, MeetingVisit } from "@/contracts";
import { type MeetingSelection, OnlineMeetings } from "@/features/chat/meeting-online";
import { Document } from "./fake-dom";

type Props = { children?: ReactNode; [name: string]: unknown };
const { call, on, refetch } = vi.hoisted(() => ({
  call: vi.fn(),
  on: new Map<string, Props>(),
  refetch: vi.fn(),
}));
const language = vi.hoisted(() => ({ current: "en" }));
const visits: MeetingVisit[] = ["visit-one", "visit-two"].map((id) => ({
  id,
  bot: `bot-${id}`,
  platform: "Google Meet",
  requested_at: 0,
  connection_id: "recall",
  live_captions: false,
  chat_mentions: false,
}));
const account: Connection = {
  id: "recall",
  workspace_id: "owner-workspace",
  connector: "recall",
  label: "Paper studio",
  method: "api_key",
  state: "ready",
  account: { id: "paper", name: "Paper studio" },
  scopes: [],
  config: {},
  orphaned: false,
  created_at: 0,
  updated_at: 0,
};
vi.mock("@/engine", () => ({
  useCall: () => call,
  useHas: () => false,
  useOp: (op: string) => ({ refetch, data: op === "meetings.list" ? visits : [account] }),
  asError: (e: unknown) => e,
}));
vi.mock("@/kit/prefs", () => ({ prefs: { get: () => ({ language: language.current }) } }));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/features/chat/meeting-excerpts", () => ({ PrivateNotes: () => <p>Private notes fixture</p> }));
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
  Select: (p: Props) => (on.set("select", p), null),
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
const streamReady = { ...ready, lines: ready.lines.map((line) => ({ ...line, valid_for_ms: 60_000 })) };
const pending = { live: "pending", incomplete: false, lines: [] };
const link = "https://meet.google.com/abc-defg-hij";
const optIn = "Use real-time captions for this visit";
const discard = "Stop and discard live captions in Chausar";
const baseConsents = [
  "Everyone has agreed to this participant and to Recall.ai recording and transcribing the meeting.",
  "I approve the Recall.ai charges for this meeting.",
];
const liveConsents = [
  "Everyone has explicitly agreed to Recall.ai processing meeting audio for live captions.",
  "I accept possible additional Recall.ai streaming transcription charges.",
];
let root: ReturnType<typeof createRoot>;
let fake: Document;
let snapshot: unknown;
let liveAvailable: boolean;
let status: object | undefined;

beforeEach(async () => {
  vi.useFakeTimers();
  language.current = "en";
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  fake = new Document();
  vi.stubGlobal("document", fake);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  fake.defaultView = window;
  root = createRoot(fake.body as never);
  on.clear();
  snapshot = ready;
  liveAvailable = false;
  status = undefined;
  call.mockReset();
  call.mockImplementation(
    async (
      op: string,
      input: { id: string; live_captions?: boolean; meeting?: { live_captions?: boolean } },
    ) => {
      switch (op) {
        case "meetings.review":
          return {
            platform: "Google Meet",
            region: "local-test",
            review: input.live_captions ? "stream-review" : "default-review",
            live_captions_available: liveAvailable,
          };
        case "meetings.join":
          return { ...visits[0], live_captions: input.meeting?.live_captions ?? false };
        case "meetings.status":
          return (
            status ?? { phase: "recording", captions: "pending", can_leave: true, reply_review: input.id }
          );
        case "meetings.revoke_live_captions":
          return { ok: true };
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
    },
  );
  await act(async () => root.render(<OnlineMeetings scope="owner-workspace" close={() => {}} />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

async function press(name: string, event = "onClick", value?: unknown, clear = false) {
  const handle = on.get(name)?.[event];
  expect(handle).toBeTypeOf("function");
  if (clear) on.clear();
  await act(async () => (handle as (v?: unknown) => void)(value));
}

async function watch(id: string) {
  await press(id);
  await press("Check status");
  await press("Show live transcript");
}

const calls = (op: string) => call.mock.calls.filter(([name]) => name === op);

async function resumeStream() {
  const resume = {
    scope: "owner-workspace",
    visit: { ...visits[0]!, live_captions: true },
    liveReview: "stream-token",
  };
  status = {
    phase: "recording",
    captions: "ready",
    can_leave: true,
    reply_review: "stream-token",
    live_captions: true,
  };
  await act(async () => root.render(null));
  await act(async () =>
    root.render(<OnlineMeetings scope="owner-workspace" close={() => {}} resume={resume} />),
  );
  await act(async () => vi.advanceTimersByTimeAsync(0));
}

it("expires Hindi captions individually during a slow poll and ignores words that arrive too late", async () => {
  language.current = "hi";
  const older = { ...streamReady.lines[0], text: "कागज़ के ग्रह।", valid_for_ms: 10_250 };
  const later = { ...older, seconds: 5, text: "चौसर, क्या तय हुआ?", valid_for_ms: 11_500 };
  snapshot = { live: "ready", incomplete: false, lines: [older, later] };
  await resumeStream();
  expect(fake.body.textContent).toContain("सबसे नए उपलब्ध कैप्शन दिख रहे हैं");
  expect(fake.body.textContent).toContain(older.text);
  expect(fake.body.textContent).toContain(later.text);

  let arrive: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)));
  await act(async () => vi.advanceTimersByTimeAsync(10_249));
  expect(calls("meetings.transcript")).toHaveLength(2);
  expect(fake.body.textContent).toContain(older.text);
  await act(async () => vi.advanceTimersByTimeAsync(1));
  expect(fake.body.textContent).not.toContain(older.text);
  expect(fake.body.textContent).toContain(later.text);
  await act(async () => vi.advanceTimersByTimeAsync(1250));
  expect(fake.body.textContent).not.toContain(later.text);
  expect(fake.body.textContent).toContain("Recall.ai से लाइव कैप्शन मिलने का इंतज़ार है।");

  const fresh = { ...later, seconds: 6, text: "रिपोर्ट तैयार है।", valid_for_ms: 5000 };
  await act(async () => arrive({ ...streamReady, lines: [{ ...later, valid_for_ms: 1500 }, fresh] }));
  expect(fake.body.textContent).not.toContain(later.text);
  expect(fake.body.textContent).toContain(fresh.text);
  await act(async () => vi.advanceTimersByTimeAsync(3500));
  expect(fake.body.textContent).not.toContain(fresh.text);
  expect(calls("meetings.transcript")).toHaveLength(2);
});

it("keeps streaming captions hidden when the engine omits their validity", async () => {
  await resumeStream();
  expect(fake.body.textContent).toContain("This engine does not support the live transcript.");
  expect(fake.body.textContent).not.toContain("Paper planets.");
});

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
  expect(selection).toEqual({ scope: "owner-workspace", visit: visits[0], liveReview: "visit-one" });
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
  const resume: MeetingSelection = { scope: "owner-workspace", visit: visits[0]!, liveReview: "old-review" };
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
  expect(remember.mock.calls).toEqual([
    [{ scope: "owner-workspace", visit: visits[0], liveReview: undefined }],
  ]);
  expect(calls("meetings.transcript")).toHaveLength(0);
  expect(calls("meetings.join")).toHaveLength(0);
  expect(fake.body.textContent).not.toContain("Paper planets.");
});

it("offers real-time captions only after a configured review and requires a fresh, exact four-part approval", async () => {
  liveAvailable = true;
  await press("input", "onChange", { target: { value: link } });
  expect(on.has(optIn)).toBe(false);
  await press("Review meeting");
  expect(on.get(optIn)?.checked).toBe(false);
  for (const name of baseConsents) await press(name, "onChange", true);
  expect(on.get("Join meeting")?.disabled).toBe(false);

  await press(optIn, "onChange", true, true);
  expect(fake.body.textContent).toContain("Recall.ai may charge extra for streaming transcription.");
  expect(fake.body.textContent).toContain("disables recording media storage in Recall.ai");
  expect(fake.body.textContent).not.toContain("24 hours");
  for (const name of [...baseConsents, ...liveConsents]) expect(on.get(name)?.checked).toBe(false);
  for (const name of [...baseConsents, liveConsents[0]!]) await press(name, "onChange", true);
  expect(on.get("Join meeting")?.disabled).toBe(true);
  await press(liveConsents[1]!, "onChange", true);
  expect(on.get("Join meeting")?.disabled).toBe(false);

  await press(optIn, "onChange", false, true);
  expect(on.has(liveConsents[0]!)).toBe(false);
  await press(optIn, "onChange", true, true);
  for (const name of liveConsents) expect(on.get(name)?.checked).toBe(false);
  expect(on.get("Join meeting")?.disabled).toBe(true);
  for (const name of [...baseConsents, ...liveConsents]) await press(name, "onChange", true);
  const click = on.get("Join meeting")!.onClick as () => void;
  await act(async () => (click(), click()));
  const meeting = { connection_id: "recall", link };
  expect(calls("meetings.review").map(([, input]) => input)).toEqual([
    meeting,
    { ...meeting, live_captions: true },
    meeting,
    { ...meeting, live_captions: true },
  ]);
  expect(calls("meetings.join")).toEqual([
    [
      "meetings.join",
      {
        meeting: { ...meeting, live_captions: true },
        review: "stream-review",
        everyone_agreed: true,
        confirm_cost: true,
        everyone_agreed_live_captions: true,
        confirm_live_captions_cost: true,
      },
    ],
  ]);
});

it.each([false, undefined])("preserves the recorded flow when live availability is %s", async (available) => {
  await press("input", "onChange", { target: { value: link } });
  call.mockResolvedValueOnce({
    platform: "Google Meet",
    region: "local-test",
    review: "recorded",
    live_captions_available: available,
  });
  await press("Review meeting");
  expect(on.has(optIn)).toBe(false);
  expect(fake.body.textContent).toContain("keeps speaker captions for 24 hours");
  for (const name of baseConsents) await press(name, "onChange", true);
  await press("Join meeting", "onClick", undefined, true);
  expect(calls("meetings.join")).toEqual([
    [
      "meetings.join",
      {
        meeting: { connection_id: "recall", link },
        review: "recorded",
        everyone_agreed: true,
        confirm_cost: true,
      },
    ],
  ]);
  expect(on.has(discard)).toBe(false);
});

it("ignores a live-caption review from a previous workspace", async () => {
  liveAvailable = true;
  await press("input", "onChange", { target: { value: link } });
  await press("Review meeting");
  let arrive: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)));
  await press(optIn, "onChange", true);
  const signal = calls("meetings.review").at(-1)?.[2];
  on.clear();
  await act(async () => root.render(<OnlineMeetings scope="other-workspace" close={() => {}} />));
  expect(signal.aborted).toBe(true);
  await act(async () => arrive({ review: "expired", live_captions_available: true }));
  expect(on.has("Join meeting")).toBe(false);
  expect(on.has(optIn)).toBe(false);
  expect(calls("meetings.join")).toHaveLength(0);
});

it("clears a revoked stream immediately, ignores late captions and leaves manual chat available", async () => {
  const selection = { scope: "owner-workspace", visit: { ...visits[0]!, live_captions: true } };
  let resume: MeetingSelection | undefined = selection;
  const remember = (next?: MeetingSelection) => (resume = next);
  const open = () => (
    <OnlineMeetings scope="owner-workspace" close={() => {}} resume={resume} remember={remember} />
  );
  status = {
    phase: "recording",
    captions: "ready",
    can_leave: true,
    reply_review: "stream-token",
    live_captions: true,
  };
  snapshot = { ...streamReady, lines: [{ ...streamReady.lines[0], ask: "unexpected-caption-ask" }] };
  await act(async () => root.render(null));
  await act(async () => root.render(open()));
  await act(async () => vi.advanceTimersByTimeAsync(0));
  await press("Show real-time captions", "onClick", undefined, true);
  expect(fake.body.textContent).toContain("Paper planets.");
  expect(fake.body.textContent).not.toContain("Private notes fixture");
  expect(on.has("Review a private answer")).toBe(false);
  expect(on.has("Use chat message for a private answer")).toBe(false);
  expect(on.has("Review meeting transcript")).toBe(false);
  expect(calls("meetings.transcript").at(-1)?.[1]).toEqual({ id: "visit-one", live_review: "stream-token" });

  let arrive: (result: unknown) => void = () => {};
  let confirm: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)));
  await act(async () => vi.advanceTimersByTimeAsync(10_000));
  const signal = calls("meetings.transcript").at(-1)?.[2];
  call.mockImplementationOnce(() => new Promise((resolve) => (confirm = resolve)));
  await press(discard, "onClick", undefined, true);
  expect(signal.aborted).toBe(true);
  expect(fake.body.textContent).not.toContain("Paper planets.");
  expect(calls("meetings.revoke_live_captions")).toEqual([
    ["meetings.revoke_live_captions", { id: "visit-one" }],
  ]);
  expect(calls("meetings.leave")).toHaveLength(0);
  await act(async () => arrive(snapshot));
  await act(async () => confirm({ ok: true }));
  expect(fake.body.textContent).not.toContain("Paper planets.");
  expect(fake.body.textContent).toContain("Live captions were stopped and discarded in Chausar.");
  expect(fake.body.textContent).toContain("Use Leave meeting to end Recall.ai processing for this visit.");
  expect(on.has("Send to everyone")).toBe(true);
  expect(resume).toEqual({ ...selection, liveReview: undefined, captionStop: "stopped" });

  await act(async () => root.render(null));
  on.clear();
  await act(async () => root.render(open()));
  await act(async () => vi.advanceTimersByTimeAsync(10_000));
  expect(on.has("Show real-time captions")).toBe(false);
  expect(calls("meetings.transcript")).toHaveLength(2);
  await press("Leave meeting");
  expect(calls("meetings.leave")).toEqual([["meetings.leave", { id: "visit-one" }]]);
});

it("clears the open buffer when status reports that the verified stream is unavailable", async () => {
  snapshot = streamReady;
  const resume = {
    scope: "owner-workspace",
    visit: { ...visits[0]!, live_captions: true },
    liveReview: "stream-token",
  };
  status = {
    phase: "recording",
    captions: "ready",
    can_leave: true,
    reply_review: "stream-token",
    live_captions: true,
  };
  await act(async () => root.render(null));
  await act(async () =>
    root.render(<OnlineMeetings scope="owner-workspace" close={() => {}} resume={resume} />),
  );
  await act(async () => vi.advanceTimersByTimeAsync(0));
  expect(fake.body.textContent).toContain("Paper planets.");
  let arrive: (result: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)));
  await act(async () => vi.advanceTimersByTimeAsync(10_000));
  const signal = calls("meetings.transcript").at(-1)?.[2];
  status = { ...status, captions: "unavailable" };
  await press("Check status", "onClick", undefined, true);
  expect(signal.aborted).toBe(true);
  expect(on.has("Show real-time captions")).toBe(false);
  expect(fake.body.textContent).toContain("Real-time captions are unavailable for this visit.");
  await act(async () => arrive(streamReady));
  expect(fake.body.textContent).not.toContain("Paper planets.");

  await act(async () =>
    root.render(<OnlineMeetings scope="other-workspace" close={() => {}} resume={resume} />),
  );
  await act(async () => vi.advanceTimersByTimeAsync(0));
  expect(calls("meetings.status")).toHaveLength(2);
  expect(calls("meetings.transcript")).toHaveLength(2);
});

it("can revoke a streaming visit before a participant has been confirmed", async () => {
  const resume = { scope: "owner-workspace", visit: { ...visits[0]!, bot: null, live_captions: true } };
  const remember = vi.fn();
  await act(async () => root.render(null));
  on.clear();
  await act(async () =>
    root.render(
      <OnlineMeetings scope="owner-workspace" close={() => {}} resume={resume} remember={remember} />,
    ),
  );
  expect(on.has("Show real-time captions")).toBe(false);
  expect(fake.body.textContent).toContain(
    "Ask the host to remove Chausar to end Recall.ai processing for this visit.",
  );
  await press(discard);
  expect(remember).toHaveBeenLastCalledWith({ ...resume, liveReview: undefined, captionStop: "stopped" });
  expect(calls("meetings.revoke_live_captions")).toEqual([
    ["meetings.revoke_live_captions", { id: "visit-one" }],
  ]);
  expect(calls("meetings.transcript")).toHaveLength(0);
  expect(calls("meetings.leave")).toHaveLength(0);
});

it("requires a fresh review and separate chat permission before subscribing to Meet mentions", async () => {
  liveAvailable = true;
  const optChat = "Show public @Chausar mentions from Google Meet chat";
  const consentChat = "Everyone agreed to share meeting chat with Chausar for this visit.";
  await press("input", "onChange", { target: { value: link } });
  await press("Review meeting");
  expect(on.has(optChat)).toBe(false);
  const stream = { platform: "Google Meet", live_captions_available: true, chat_mentions_available: true };
  call.mockResolvedValueOnce({ ...stream, review: "captions-only" });
  await press(optIn, "onChange", true);
  for (const name of [...baseConsents, ...liveConsents]) await press(name, "onChange", true);
  call.mockResolvedValueOnce({ ...stream, review: "with-chat" });
  await press(optChat, "onChange", true);
  expect(fake.body.textContent).toContain("Recall.ai forwards all chat");
  expect(on.get("Join meeting")?.disabled).toBe(true);
  for (const name of [...baseConsents, ...liveConsents]) {
    expect(on.get(name)?.checked).toBe(false);
    await press(name, "onChange", true);
  }
  expect(on.get("Join meeting")?.disabled).toBe(true);
  await press(consentChat, "onChange", true);
  await press("Join meeting");
  expect(calls("meetings.join")[0]?.[1]).toEqual({
    meeting: { connection_id: "recall", link, live_captions: true, chat_mentions: true },
    review: "with-chat",
    everyone_agreed: true,
    confirm_cost: true,
    everyone_agreed_live_captions: true,
    confirm_live_captions_cost: true,
    everyone_agreed_chat: true,
  });
});

async function resumeChat() {
  const resume = {
    scope: "owner-workspace",
    visit: { ...visits[0]!, live_captions: true, chat_mentions: true },
    liveReview: "visit-one",
  };
  status = {
    phase: "recording",
    captions: "ready",
    can_leave: true,
    reply_review: "visit-one",
    live_captions: true,
  };
  snapshot = {
    ...streamReady,
    lines: [
      {
        ...streamReady.lines[0],
        text: "@Chausar, when are the planets due?",
        ask: "mention-1",
        chat: true,
        valid_for_ms: 3000,
      },
      { ...streamReady.lines[0], ask: "unexpected-caption-ask" },
    ],
  };
  await act(async () => root.render(null));
  on.clear();
  await act(async () =>
    root.render(<OnlineMeetings scope="owner-workspace" close={() => {}} resume={resume} />),
  );
  await act(async () => vi.advanceTimersByTimeAsync(0));
}

it("reviews only the selected public chat line, then clears the expiring source and its AI review", async () => {
  await resumeChat();
  expect(fake.body.textContent).toContain("Public chat");
  expect(fake.body.textContent).not.toContain("Private notes fixture");
  expect(calls("meetings.review_ai")).toHaveLength(0);
  await press("Review a private answer");
  await press("Review AI and cost");
  expect(calls("meetings.review_ai")[0]?.[1]).toEqual({ id: "visit-one", line: "mention-1" });
  expect(fake.body.textContent).toContain("Paper AI");
  on.clear();
  await act(async () => vi.advanceTimersByTimeAsync(3000));
  expect(fake.body.textContent).not.toContain("@Chausar, when");
  expect(fake.body.textContent).not.toContain("Paper AI");
  expect(fake.body.textContent).toContain("Paper planets.");
  expect(on.has("Review a private answer")).toBe(false);
  expect(calls("meetings.draft_answer")).toHaveLength(0);
  expect(calls("meetings.reply")).toHaveLength(0);
});

it("revokes chat with captions and drops the approved draft without posting it", async () => {
  await resumeChat();
  await press("Review a private answer");
  await press("Review AI and cost");
  await press("Send these meeting words to this AI and approve its charge for one draft.", "onChange", true);
  await press("Draft an answer");
  expect(calls("meetings.draft_answer")[0]?.[1]).toEqual({
    id: "visit-one",
    line: "mention-1",
    ai_review: "ai-review",
    confirm_cost: true,
  });
  await press("Put in reply box");
  expect(on.get("Send to everyone")?.disabled).toBe(true);
  call.mockResolvedValueOnce("exact-approval");
  await press("I approve sending this exact reply to everyone.", "onChange", true);
  expect(on.get("Send to everyone")?.disabled).toBe(false);
  await press("Stop and discard live captions and chat mentions");
  expect(calls("meetings.revoke_live_captions")).toHaveLength(1);
  expect(fake.body.textContent).not.toContain("@Chausar, when");
  expect(on.get("input")?.value).toBe("");
  expect(on.get("Send to everyone")?.disabled).toBe(true);
  expect(calls("meetings.reply")).toHaveLength(0);
});

it("shows Hindi provenance and recovery for missing Meet chat", async () => {
  language.current = "hi";
  await resumeChat();
  expect(fake.body.textContent).toContain("सार्वजनिक चैट");
  expect(fake.body.textContent).toContain("Meet में चैट देखें");
});

it.each([false, true])("expires the copied answer while preserving manual edits (%s)", async (edited) => {
  await resumeChat();
  await press("Review a private answer");
  await press("Review AI and cost");
  await press("Send these meeting words to this AI and approve its charge for one draft.", "onChange", true);
  await press("Draft an answer");
  await press("Put in reply box");
  expect(on.get("input")?.value).toBe("I will check.");
  if (edited) await press("input", "onChange", { target: { value: "My own reply" } });
  await act(async () => vi.advanceTimersByTimeAsync(3000));
  expect(on.get("input")?.value).toBe(edited ? "My own reply" : "");
  expect(calls("meetings.reply")).toHaveLength(0);
});
