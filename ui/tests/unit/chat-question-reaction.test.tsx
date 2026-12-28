import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Part } from "@/contracts";
import { Parts } from "@/features/chat/parts";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { mutate, may } = vi.hoisted(() => ({ mutate: vi.fn(), may: vi.fn() }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useAction: (op: string) => ({ mutateAsync: (input: unknown) => mutate(op, input) }),
  useHas: () => true,
}));
vi.mock("@/features/agents/use-agents", async (load) => ({
  ...(await load<typeof import("@/features/agents/use-agents")>()),
  useWho: () => ({ actor: () => "Agent" }),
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

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { HTMLIFrameElement: class {} }));
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  may.mockReturnValue(true);
  mutate.mockReset().mockResolvedValue(undefined);
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set((p) => ({ ...p, language: "en" }));
  vi.unstubAllGlobals();
});

const render = (parts: Part[], reactionScope = "reader-a") =>
  act(async () => root.render(<Parts parts={parts} reactionScope={reactionScope || undefined} />));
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
