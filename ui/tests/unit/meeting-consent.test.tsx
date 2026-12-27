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
