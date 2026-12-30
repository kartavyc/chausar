import { notifyManager, QueryClient, QueryClientProvider, useMutation } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { MessageAnswer, Part, Sender } from "@/contracts";
import { Parts } from "@/features/chat/parts";
import { PendingQuestions } from "@/features/chat/pending-questions";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { mutate, may } = vi.hoisted(() => ({ mutate: vi.fn(), may: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: (op: string) => useMutation({ mutationFn: (input: MessageAnswer) => mutate(op, input) }),
  useHas: () => true,
}));
vi.mock("@/features/agents/use-agents", async (load) => ({
  ...(await load<typeof import("@/features/agents/use-agents")>()),
  useWho: () => ({
    actor: (sender: Sender) => (sender.kind === "person" ? "Meera" : "Sample (agent)"),
    mine: (sender: Sender) => sender.kind === "owner",
  }),
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useMay: () => may(),
  useOwner: () => true,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ title, children, actions }: { title: string; children: ReactNode; actions: ReactNode }) => (
    <div role="dialog" aria-label={title}>
      {children}
      {actions}
    </div>
  ),
}));
vi.mock("@/features/approvals/by-id", () => ({ ApprovalById: () => <p>Approval card</p> }));

const first = { type: "question", id: "qst_fixture1", text: "Is the sample complete?" } as const;
const second = { type: "question", id: "qst_fixture2", text: "Does the sample need a cover?" } as const;
let dom: Document;
let root: ReturnType<typeof createRoot>;
let client: QueryClient;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  client = new QueryClient();
  notifyManager.setScheduler(queueMicrotask);
  may.mockReturnValue(true);
  mutate.mockReset().mockResolvedValue(undefined);
});

afterEach(async () => {
  await act(async () => root.unmount());
  client.clear();
  notifyManager.setScheduler((callback) => setTimeout(callback, 0));
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

const render = (parts: Part[], reactionScope = "reader-a") =>
  act(async () =>
    root.render(
      <QueryClientProvider client={client}>
        <Parts parts={parts} reactionScope={reactionScope || undefined} />
      </QueryClientProvider>,
    ),
  );
const dialog = () => dom.body.find((el) => el.getAttribute("role") === "dialog")[0];
const buttons = (text: string) => dom.body.find((el) => el.tagName === "BUTTON" && el.textContent === text);
async function click(text: string, index = 0) {
  const button = buttons(text)[index];
  expect(button, text).toBeDefined();
  await act(async () => dispatch(dom.body, button!, "click"));
}

it("reviews the clicked card and submits one ordinary answer only on confirmation", async () => {
  await render([first, second]);
  await click("👍 Yes", 1);
  expect(dialog()?.textContent).toContain(second.text);
  expect(dialog()?.textContent).not.toContain(first.text);
  expect(mutate).not.toHaveBeenCalled();
  await click("Cancel");
  expect(dialog()).toBeUndefined();
  expect(mutate).not.toHaveBeenCalled();

  await click("👎 No", 1);
  expect(dialog()?.textContent).toContain("👎 No");
  await click("Answer", 2);
  expect(mutate).toHaveBeenCalledExactlyOnceWith("messages.answer", { id: second.id, answer: "No" });
});

it("discards the review when the question changes, closes, or moves to another reader", async () => {
  await render([first]);
  await click("👍 Yes");
  await render([{ ...first, text: "Was the sample revised?" }]);
  expect(dialog()).toBeUndefined();

  await click("👍 Yes");
  await render([{ ...first, gone: "Question closed." }]);
  expect(dialog()).toBeUndefined();
  expect(buttons("👍 Yes")).toHaveLength(0);

  await render([first]);
  await click("👍 Yes");
  await render([first], "reader-b");
  expect(dialog()).toBeUndefined();
  await click("👍 Yes");
  may.mockReturnValue(false);
  await render([first], "reader-b");
  expect(dialog()).toBeUndefined();
  expect(mutate).not.toHaveBeenCalled();
});

it("offers reaction answers only for ordinary pending question cards in a writable chat", async () => {
  await render([
    { type: "text", text: "Would you say yes?" },
    { type: "card", kind: "approval", id: "apr_fixture" },
    { type: "note", text: "Please hand back control." },
    { ...first, id: "pln_fixture" },
    { ...first, id: "lfr_fixture" },
    { ...first, id: "first_task:msg_fixture" },
    { ...first, answer: "Already answered" },
  ]);
  expect(buttons("👍 Yes")).toHaveLength(0);
  expect(buttons("👎 No")).toHaveLength(0);
  await render([first], "");
  expect(buttons("👍 Yes")).toHaveLength(0);
  expect(mutate).not.toHaveBeenCalled();
});

it("attributes only recorded answers and keeps the entire reply together", async () => {
  const q = {
    ...first,
    multiple: true,
    options: ["Blue", "Blue, pale", "Green"],
    answer: "Blue, pale, custom",
  };
  await render([q]);
  expect(dom.body.textContent).toContain("Question answered");
  expect(dom.body.textContent).not.toContain("You answered");
  await render([{ ...q, answered_by: { kind: "person", device_id: "fixture" } }]);
  expect(dom.body.textContent).toContain("Answered by Meera");
  await render([{ ...q, answered_by: { kind: "agent", agent_id: "fixture" } }]);
  expect(dom.body.textContent).toContain("Answered by Sample (agent)");
  expect(dom.body.textContent).not.toContain("You answered");
  await render([{ ...q, answered_by: { kind: "owner" } }]);
  expect(dom.body.textContent).toContain("You answered");
  expect(dom.body.find((el) => el.tagName === "BDI").map((el) => el.textContent)).toEqual([q.answer]);
  expect(dom.body.textContent).not.toContain("Green");
  expect(dom.body.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  expect(mutate).not.toHaveBeenCalled();
});

it("reviews and sends the same Hindi answer", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  await render([first]);
  expect(dom.body.textContent).toContain("इमोजी से जवाब दें");
  await click("👍 हाँ");
  expect(dialog()?.getAttribute("aria-label")).toBe("जवाब की समीक्षा करें");
  const send = dialog()
    ?.find((el) => el.tagName === "BUTTON")
    .at(-1);
  expect(send).toBeDefined();
  await act(async () => dispatch(dom.body, send!, "click"));
  expect(mutate).toHaveBeenCalledExactlyOnceWith("messages.answer", { id: first.id, answer: "हाँ" });
});

it("keeps a delayed answer scoped to its card and lets the other card finish before retrying", async () => {
  const waiting = Promise.withResolvers<void>();
  mutate.mockReturnValueOnce(waiting.promise);
  await render([
    { ...first, options: ["Complete"] },
    { ...second, options: ["Add a cover"] },
  ]);
  await click("Complete");
  expect(buttons("Answer")[0]?.getAttribute("aria-busy")).toBe("true");
  expect(buttons("Answer")[1]?.getAttribute("aria-busy")).toBeNull();
  await click("Add a cover");
  expect(buttons("Add a cover")).toHaveLength(0);
  expect(buttons("Answer")[0]?.getAttribute("aria-busy")).toBe("true");
  await act(async () => waiting.reject(new Error("Synthetic connection error")));
  await click("Complete");
  expect(mutate.mock.calls).toEqual([
    ["messages.answer", { id: first.id, answer: "Complete" }],
    ["messages.answer", { id: second.id, answer: "Add a cover" }],
    ["messages.answer", { id: first.id, answer: "Complete" }],
  ]);
  expect(buttons("Answer")).toHaveLength(0);
});

it.each([
  ["en", "Open questions"],
  ["hi", "जिन सवालों के जवाब बाकी हैं"],
] as const)("opens the exact question from the %s navigation", async (language, label) => {
  prefs.set((p) => ({ ...p, language }));
  const open = vi.fn();
  const questions = [
    { ...first, message: "msg_a", row: 0 },
    { ...second, message: "msg_b", row: 5 },
  ];
  await act(async () => root.render(<PendingQuestions questions={questions} open={open} />));
  expect(dom.body.find((el) => el.tagName === "NAV")[0]?.getAttribute("aria-label")).toBe(label);
  await click(second.text);
  expect(open).toHaveBeenCalledExactlyOnceWith(questions[1]);
});

it("keeps a pending option with its original reader and question across remounts", async () => {
  const waiting = Promise.withResolvers<void>();
  mutate.mockReturnValueOnce(waiting.promise);
  const question = { ...first, options: ["Packed", "Packed", "  "] };
  await render([question]);
  expect(buttons("Packed")).toHaveLength(1);
  await click("Packed");
  await render([]);
  await render([question], "reader-b");
  expect(buttons("Answer")[0]?.getAttribute("aria-busy")).toBeNull();
  await render([{ ...question, text: "Is the next box ready?" }]);
  expect(buttons("Answer")[0]?.getAttribute("aria-busy")).toBeNull();
  await render([question]);
  expect(buttons("Answer")[0]?.getAttribute("aria-busy")).toBe("true");
  await click("Packed");
  expect(mutate).toHaveBeenCalledTimes(1);
  await act(async () => waiting.resolve());
  expect(buttons("Packed")).toHaveLength(0);
  await render([question], "reader-b");
  expect(buttons("Packed")).toHaveLength(1);
});

it("keeps the pending submission across a large history of unrelated answered questions", async () => {
  const slow = Promise.withResolvers<void>();
  mutate.mockReturnValueOnce(slow.promise);
  const current = { ...first, options: ["Ready"] };
  await render([current]);
  await click("Ready");
  await render(
    Array.from({ length: 70 }, (_, index) => ({
      ...second,
      id: "qst_older_" + index,
      answer: "Already done",
    })),
  );
  await render([current]);
  expect(buttons("Answer")[0]?.getAttribute("aria-busy")).toBe("true");
  await click("Ready");
  await act(async () => slow.resolve());
  expect(mutate).toHaveBeenCalledTimes(1);
});

it("keeps three types of requests distinct without exposing private handoff details or taking action", async () => {
  const open = vi.fn();
  const approval = {
    id: "apr_file",
    text: "Write label.txt",
    message: "msg_a",
    row: 1,
    approval: true as const,
  };
  const request = {
    tab: "private-tab",
    request: "private-request",
    state: "asked" as const,
    live: true,
    clear_checkout: false,
  };
  await act(async () =>
    root.render(
      <PendingQuestions
        questions={[{ ...first, message: "msg_a", row: 1 }]}
        approvals={[approval]}
        handoffs={[request]}
        open={open}
      />,
    ),
  );
  expect(dom.body.find((e) => e.tagName === "NAV")[0]?.getAttribute("aria-label")).toBe("Open requests");
  expect(buttons(first.text)).toHaveLength(1);
  expect(buttons("Browser handoff")).toHaveLength(1);
  expect(dom.body.textContent).not.toContain("private-");
  await click("Review approval · Write label.txt");
  expect(open).toHaveBeenCalledExactlyOnceWith(approval);
  expect(mutate).not.toHaveBeenCalled();
});
