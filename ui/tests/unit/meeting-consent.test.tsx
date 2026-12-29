import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { MeetingTranscript } from "@/contracts";
import { AnswerDraft, SummaryDraft } from "@/features/chat/meeting-ai";
import { Document } from "./fake-dom";

type Props = { children?: ReactNode; [name: string]: unknown };
const { call, on } = vi.hoisted(() => ({
  call: vi.fn(),
  /** What is on the screen now, by its words. */
  on: new Map<string, Record<string, unknown>>(),
}));
vi.mock("@/engine", () => ({ useCall: () => call, asError: (e: unknown) => e }));
vi.mock("@/i18n", () => ({ t: (s: string) => s, language: () => "en" }));
vi.mock("@/kit", () => {
  const shows = (name: string, props: Props) => void on.set(name, props);
  return {
    Button: (p: Props) => (shows(String(p.children), p), null),
    Checkbox: (p: Props) => (shows("yes", p), null),
    ErrorNote: (p: Props) => (shows("error", p), null),
    Field: (p: Props) => p.children,
    Textarea: (p: Props) => (shows("question", p), null),
  };
});

const usage = { cost_micros: null };
const transcript = (): MeetingTranscript => ({ lines: [], incomplete: false });
let root: ReturnType<typeof createRoot>;
let n = 0;
let answers: ((ok: boolean) => void)[] = [];

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  document.defaultView = window;
  root = createRoot(document.body as never);
  n = 0;
  answers = [];
  call.mockReset();
  call.mockImplementation((op: string) =>
    op === "meetings.review_ai"
      ? Promise.resolve({ provider: "Paper AI", words: "words", review: `review-${++n}` })
      : new Promise((yes, no) =>
          answers.push((ok) =>
            ok ? yes({ message: "Tuesday", participant: "p", text: "Open.", usage }) : no(new Error("no")),
          ),
        ),
  );
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.unstubAllGlobals();
});

async function show(view: ReactNode) {
  on.clear();
  await act(async () => root.render(view));
}
/** Does something, then keeps only what is still on the screen. */
async function press(name: string, handler: string, value?: unknown) {
  const act_ = on.get(name)![handler] as (v?: unknown) => void;
  on.clear();
  await act(async () => act_(value));
}
const drafts = () => call.mock.calls.filter(([op]) => op !== "meetings.review_ai");
const answer = (participant: string, words?: MeetingTranscript) => (
  <AnswerDraft id="visit" participant={participant} transcript={words} use={() => {}} />
);
const ask = (value: string) => press("question", "onChange", { target: { value } });
async function agree() {
  await press("Review AI and cost", "onClick");
  await press("yes", "onChange", true);
  expect(on.get("yes")).toMatchObject({ checked: true });
}

it("drops the yes when the question, transcript or participant changes, also when it changes back", async () => {
  const words = transcript();
  await show(answer("p", words));
  await ask("When?");
  await agree();
  expect(call).toHaveBeenLastCalledWith("meetings.review_ai", { id: "visit", pasted: "When?" });
  await ask("Where?");
  expect(on.has("yes")).toBe(false);
  await ask("When?");
  expect(on.has("yes")).toBe(false);
  await agree();
  await show(answer("p", transcript()));
  expect(on.has("yes")).toBe(false);
  await agree();
  await show(answer("another", transcript()));
  expect(on.has("yes")).toBe(false);
  expect(drafts()).toHaveLength(0);
});

it("ignores a review that arrives after the question changed and changed back", async () => {
  let arrive: (value: unknown) => void = () => {};
  call.mockImplementationOnce(() => new Promise((yes) => (arrive = yes)));
  await show(answer("p"));
  await ask("When?");
  await press("Review AI and cost", "onClick");
  await ask("Where?");
  await ask("When?");
  on.clear();
  await act(async () => arrive({ provider: "Paper AI", words: "When?", review: "old" }));
  expect(on.has("yes")).toBe(false);
  expect(on.has("Review AI and cost")).toBe(true);
});

it("sends one draft for two clicks and needs a new review after it, also when it fails", async () => {
  await show(<SummaryDraft id="visit" transcript={transcript()} />);
  for (const [at, ok] of [false, true].entries()) {
    await agree();
    expect(call).toHaveBeenLastCalledWith("meetings.review_ai", { id: "visit", summary: "en" });
    const click = on.get("Draft a summary")!.onClick as () => void;
    on.clear();
    await act(async () => (click(), click()));
    expect(on.get("yes")).toMatchObject({ checked: false, disabled: true });
    expect(drafts()).toHaveLength(at + 1);
    expect(drafts()[at]).toEqual([
      "meetings.summarize",
      { id: "visit", ai_review: `review-${at + 1}`, confirm_cost: true, language: "en" },
    ]);
    on.clear();
    await act(async () => answers[at]!(ok));
    expect(on.has("yes")).toBe(false);
    expect(on.has("Draft a summary")).toBe(false);
    expect(on.has("error")).toBe(!ok);
  }
});

const reviewed: MeetingTranscript = {
  incomplete: false,
  lines: [
    { chat: false, recording: 1, participant_id: 7, name: "Ira", text: "We agreed on Tuesday.", seconds: 3 },
  ],
};
const excerpts = "Transcript excerpts only. No AI summary.\n\n0:03 · Ira\n> We agreed on Tuesday.";
const keepQuotes = "Add excerpts to private notes";

it("previews excerpts locally, and only an explicit choice appends the labeled text", async () => {
  const add = vi.fn();
  await show(<SummaryDraft id="visit" transcript={reviewed} add={add} />);
  await press("Preview excerpts without AI", "onClick");
  expect(document.body.textContent).toContain(excerpts);
  expect(add).not.toHaveBeenCalled();
  await press(keepQuotes, "onClick");
  expect(add.mock.calls).toEqual([[excerpts]]);
  expect(on.get("Added. Save your private notes to keep it.")).toMatchObject({ disabled: true });
  expect(call).not.toHaveBeenCalled();
});

it("offers quotes for a missing AI and a failed generation, never for a stale or denied review", async () => {
  const add = vi.fn();
  await show(<SummaryDraft id="visit" transcript={reviewed} add={add} />);
  for (const code of ["denied", "conflict", "missing"]) {
    call.mockRejectedValueOnce({ code });
    await press("Review AI and cost", "onClick");
    expect(on.has(keepQuotes)).toBe(code === "missing");
  }
  await agree();
  call.mockRejectedValueOnce({ code: "unavailable" });
  await press("Draft a summary", "onClick");
  expect(on.has("yes")).toBe(false);
  expect(document.body.textContent).toContain(excerpts);
  expect(on.has(keepQuotes)).toBe(true);
  expect(add).not.toHaveBeenCalled();
  expect(drafts()).toHaveLength(1);
  await show(<SummaryDraft id="visit" transcript={{ ...reviewed }} add={add} />);
  expect(on.has(keepQuotes)).toBe(false);
  expect(on.has("error")).toBe(false);
});

it("discards summaries and late failures after a transcript refresh or visit change", async () => {
  const add = vi.fn();
  await show(<SummaryDraft id="visit" transcript={reviewed} add={add} />);
  await agree();
  await press("Draft a summary", "onClick");
  await show(<SummaryDraft id="visit" transcript={{ ...reviewed }} add={add} />);
  await act(async () => answers[0]!(true));
  expect(on.has("Add to private notes")).toBe(false);
  await agree();
  let fail!: (e: unknown) => void;
  call.mockImplementationOnce(() => new Promise((_, reject) => (fail = reject)));
  await press("Draft a summary", "onClick");
  await show(<SummaryDraft id="next" transcript={reviewed} add={add} />);
  await act(async () => fail({ code: "unavailable" }));
  expect(on.has(keepQuotes)).toBe(false);
  expect(on.has("error")).toBe(false);
  expect(add).not.toHaveBeenCalled();
});

it("previews a partial summary separately and keeps its warning when explicitly appended", async () => {
  const add = vi.fn();
  await show(<SummaryDraft id="visit" transcript={reviewed} add={add} />);
  await agree();
  call.mockResolvedValueOnce({ incomplete: true, text: "Tuesday was agreed.", usage });
  await press("Draft a summary", "onClick");
  expect(add).not.toHaveBeenCalled();
  expect(on.has(keepQuotes)).toBe(false);
  await press("Add to private notes", "onClick");
  expect(add.mock.calls).toEqual([
    ["AI summary draft\nThis summary covers only part of the meeting.\nTuesday was agreed."],
  ]);
  expect(on.get("Added. Save your private notes to keep it.")).toMatchObject({ disabled: true });
  call.mockRejectedValueOnce({ code: "conflict" });
  await press("Review AI and cost", "onClick");
  expect(document.body.textContent).not.toContain("Tuesday was agreed.");
  expect(on.has(keepQuotes)).toBe(false);
});
