import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ToolQuestions } from "@/features/connections/tool-questions";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, refetch, access } = vi.hoisted(() => ({
  call: vi.fn(),
  refetch: vi.fn(),
  access: { owner: true, classified: true, effect: "send", workspace: "one", round: 1 },
}));

vi.mock("@/engine", () => ({
  useWorkspace: () => ({ id: access.workspace }),
  useStatus: () => ({ state: "online" }),
  useHasAll: () => true,
  useCall: () => call,
  asError: (e: unknown) => e,
  useOp: (op: string) => {
    if (op === "mcp.list") return { data: [{ enabled: true, state: "ready", tools: [access] }] };
    if (op !== "mcp.forms") throw Error(op);
    return {
      refetch,
      data: [
        {
          id: access.round === 1 ? "form" : "follow-up",
          round: access.round,
          server: "Studio",
          destination: "fixture",
          tool: "record_note",
          expires_at: Date.now() + 60000,
          message: access.round === 1 ? "Choose a title" : "Choose a subtitle",
          write:
            access.effect === "fetch"
              ? undefined
              : { effect: access.effect, arguments: { note: '"<img src=x>"' } },
          fields: [
            {
              name: "title",
              title: "Title",
              required: true,
              kind: "text",
              default_value: access.round === 1 ? "Draft" : "Subtitle",
            },
          ],
        },
      ],
    };
  },
}));
vi.mock("@/shell/role", () => ({ useOwner: () => access.owner }));
vi.mock("@/features/connections/server-start-notices", () => ({ ServerStartNotices: () => null }));
vi.mock("@/kit", () => ({
  Button: ({
    children,
    disabled,
    onClick,
  }: {
    children: ReactNode;
    disabled: boolean;
    onClick: () => void;
  }) => (
    <button disabled={disabled} onClick={onClick}>
      {children}
    </button>
  ),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Field: ({ children }: { children: ReactNode }) => children,
  Input: () => null,
  ErrorNote: ({ error }: { error: Error }) => <p>{error.message}</p>,
}));

let host: Element;
let root: ReturnType<typeof createRoot>;
const initial = prefs.get();
beforeEach(() => {
  const doc = new Document();
  doc.defaultView = { document: doc, HTMLIFrameElement: class {} };
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  Object.assign(access, { owner: true, classified: true, effect: "send", workspace: "one", round: 1 });
  prefs.set({ ...initial, language: "en" });
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(initial);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

const render = () => act(() => root.render(<ToolQuestions />));
const click = (label: string) =>
  act(async () => {
    const target = host.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
    expect(target, host.textContent).toBeDefined();
    dispatch(host, target!, "click", { button: 0 });
  });

it.each(["en", "hi"] as const)(
  "reviews the action and replies only to the live question in %s",
  async (language) => {
    const hi = language === "hi";
    prefs.set({ ...initial, language });
    await render();
    await click(hi ? "Studio का सवाल देखें" : "Review question from Studio");
    expect(host.textContent).toContain(hi ? "मूल अनुरोध" : "Original request");
    expect(host.textContent).toContain(hi ? "टूल को यह अनुरोध" : "The tool has already received");
    expect(host.textContent).toContain('"<img src=x>"');
    expect(host.find((el) => el.tagName === "IMG")).toHaveLength(0);
    await click(hi ? "जवाब जाँचें" : "Review answers");
    expect(host.textContent).toContain("Draft");
    expect(call).not.toHaveBeenCalled();
    await click(hi ? "जवाब भेजें और आगे बढ़ें" : "Send answers and continue");
    expect(call).toHaveBeenCalledExactlyOnceWith("mcp.answer_form", {
      id: "form",
      accept: true,
      reviewed_write: "send",
      values: { title: "Draft" },
    });
    expect(refetch).toHaveBeenCalledOnce();

    access.round = 2;
    await render();
    await click(hi ? "Studio का सवाल नंबर 2 देखें" : "Review question 2 from Studio");
    expect(host.textContent).toContain(hi ? "उसी अनुरोध का सवाल नंबर 2" : "Question 2 for the same request");
    expect(host.textContent).toContain("Choose a subtitle");
    expect(host.textContent).toContain(hi ? "मूल अनुरोध" : "Original request");
    expect(host.textContent).not.toContain(hi ? "जवाब भेजें और आगे बढ़ें" : "Send answers and continue");
    await click(hi ? "जवाब जाँचें" : "Review answers");
    expect(host.textContent).not.toContain("Draft");
    expect(host.textContent).toContain("Subtitle");
    expect(call).toHaveBeenCalledOnce();
    await click(hi ? "जवाब भेजें और आगे बढ़ें" : "Send answers and continue");
    expect(call).toHaveBeenLastCalledWith("mcp.answer_form", {
      id: "follow-up",
      accept: true,
      reviewed_write: "send",
      values: { title: "Subtitle" },
    });
  },
);

it("keeps the new review open when the previous answer finishes late", async () => {
  let finish!: () => void;
  call.mockImplementationOnce(() => new Promise<void>((resolve) => (finish = resolve)));
  await render();
  await click("Review question from Studio");
  await click("Review answers");
  await click("Send answers and continue");
  access.round = 2;
  await render();
  await click("Review question 2 from Studio");
  await click("Review answers");
  await act(async () => finish());
  expect(host.textContent).toContain("Subtitle");
  expect(host.textContent).not.toContain("Draft");
  expect(call).toHaveBeenCalledOnce();
});

it("discards review across workspaces and declines without sending values", async () => {
  access.owner = false;
  await render();
  expect(host.textContent).toBe("");
  access.owner = true;
  access.classified = false;
  await render();
  expect(host.textContent).toBe("");
  access.classified = true;
  access.effect = "write";
  await render();
  await click("Review question from Studio");
  await click("Review answers");
  access.workspace = "two";
  await render();
  expect(host.textContent).not.toContain("Draft");
  await click("Review question from Studio");
  await click("Decline question");
  expect(call).toHaveBeenCalledExactlyOnceWith("mcp.answer_form", {
    id: "form",
    accept: false,
    values: null,
  });
});

it("does not resubmit after an uncertain reply", async () => {
  call.mockRejectedValueOnce({ code: "uncertain", message: "Unknown outcome" });
  await render();
  await click("Review question from Studio");
  await click("Review answers");
  await click("Send answers and continue");
  expect(host.textContent).toContain("Unknown outcome");
  await click("Send answers and continue");
  expect(call).toHaveBeenCalledTimes(1);
});

it("keeps lookup replies compatible", async () => {
  access.effect = "fetch";
  await render();
  await click("Review question from Studio");
  await click("Review answers");
  await click("Send these answers");
  expect(call).toHaveBeenCalledExactlyOnceWith("mcp.answer_form", {
    id: "form",
    accept: true,
    values: { title: "Draft" },
  });
});

it("requires a new review after a transient failure", async () => {
  call.mockRejectedValueOnce({ code: "unavailable", message: "Connection interrupted" });
  await render();
  await click("Review question from Studio");
  await click("Review answers");
  await click("Send answers and continue");
  expect(host.textContent).toContain("Connection interrupted");
  expect(host.textContent).not.toContain("Send answers and continue");
  await click("Review answers");
  expect(call).toHaveBeenCalledOnce();
  await click("Send answers and continue");
  expect(call).toHaveBeenCalledTimes(2);
  expect(call.mock.calls[1]).toEqual(call.mock.calls[0]);
});
