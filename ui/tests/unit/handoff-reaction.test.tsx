import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ChatBrowserHandoff } from "@/engine/ops";
import { useBrowserHandoffs } from "@/features/chat/browser-handoff";
import { dispatch, Document } from "./fake-dom";

const { call, openPanel, refetch, scope } = vi.hoisted(() => ({
  call: vi.fn(),
  openPanel: vi.fn(),
  refetch: vi.fn(),
  scope: {
    owner: true,
    host: true,
    supported: true,
    language: "en",
    workspace: "sample",
    requests: [] as ChatBrowserHandoff[],
  },
}));
vi.mock("@/engine", () => ({
  useCall: () => call,
  useHasAll: () => scope.supported,
  useOp: (op: string, input: { conversation_id: string }) => ({
    data:
      op === "people.me"
        ? { host_owner: scope.host }
        : input.conversation_id === "chat-a" && scope.workspace === "sample"
          ? scope.requests
          : [],
    refetch,
  }),
  useWorkspace: () => ({ id: scope.workspace }),
}));
vi.mock("@/shell/panel", () => ({ openPanel }));
vi.mock("@/shell/role", () => ({ useOwner: () => scope.owner }));
vi.mock("@/shell/router", () => ({
  Link: ({ to, ...props }: ComponentProps<"a"> & { to: string }) => <a href={to} {...props} />,
  usePlace: () => ({ path: window.location.pathname, query: new URLSearchParams(window.location.search) }),
}));
vi.mock("@/kit/prefs", () => ({ prefs: { get: () => ({ language: scope.language }) } }));
vi.mock("@/kit", () => ({
  Dialog: ({
    children,
    actions,
    title,
  }: {
    children: React.ReactNode;
    actions: React.ReactNode;
    title: string;
  }) => (
    <div role="dialog" aria-label={title}>
      {children}
      {actions}
    </div>
  ),
  Button: ({
    children,
    onClick,
    disabled,
    busy,
    asChild,
    ...props
  }: ComponentProps<"button"> & { busy?: boolean; asChild?: boolean }) =>
    asChild ? (
      children
    ) : (
      <button
        aria-describedby={props["aria-describedby"]}
        aria-busy={busy || undefined}
        disabled={disabled || busy}
        onClick={onClick}
      >
        {children}
      </button>
    ),
}));

const asked = {
  tab: "tab-one",
  request: "request-one",
  state: "asked",
  live: true,
  clear_checkout: false,
  reason: "Sample private reason",
  url: "https://sample.invalid/private",
  title: "Sample private page",
  profile: "Sample private profile",
} as const;
const expected = { tab: asked.tab, handoff: { conversation_id: "chat-a", request: asked.request } };
let root: ReturnType<typeof createRoot> | undefined;

beforeEach(() => {
  vi.clearAllMocks();
  Object.assign(scope, {
    owner: true,
    host: true,
    supported: true,
    workspace: "sample",
    language: "en",
    requests: [asked],
  });
  call.mockReset().mockResolvedValue({});
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("requestAnimationFrame", () => 0);
});

afterEach(async () => {
  await act(() => root?.unmount());
  root = undefined;
  vi.unstubAllGlobals();
});

function BrowserHandoffs(props: Parameters<typeof useBrowserHandoffs>[0]) {
  return useBrowserHandoffs(props).cards;
}

async function mount() {
  const page = new Document();
  const location = { pathname: "/chat/chat-a", search: "" };
  const view = Object.assign(new EventTarget(), { document: page, location, HTMLIFrameElement: class {} });
  page.defaultView = view;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  const host = page.createElement("div");
  page.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  const render = (chat = "chat-a", writes = true, beside = false) =>
    act(() => root?.render(<BrowserHandoffs chat={chat} writes={writes} beside={beside} />));
  const buttons = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name);
  const click = (name: string) =>
    act(async () => void dispatch(host, buttons(name)[0]!, "click", { button: 0 }));
  await render();
  return { host, location, render, buttons, click };
}

it.each(["en", "hi"])("reviews, cancels and explicitly confirms the exact handoff in %s", async (lang) => {
  scope.language = lang;
  scope.requests = [{ ...asked, state: "person", clear_checkout: true }];
  const { host, click } = await mount();
  const review = lang === "hi" ? "👍 वापस देने की समीक्षा करें" : "👍 Review hand back with a reaction";
  await click(review);
  expect(call).not.toHaveBeenCalled();
  expect(host.find((el) => el.getAttribute("role") === "dialog")[0]?.textContent).toContain("request-one");
  expect(host.textContent).toContain("tab-one");
  await click(lang === "hi" ? "रद्द करें" : "Cancel");
  expect(call).not.toHaveBeenCalled();
  await click(review);
  const dialog = host.find((el) => el.getAttribute("role") === "dialog")[0]!;
  const label = lang === "hi" ? "पेज बंद करके टैब वापस सौंपें" : "Clear page and hand back";
  const confirm = dialog.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0]!;
  await act(async () => void dispatch(host, confirm, "click", { button: 0 }));
  expect(call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["browser.hand_back", { ...expected, clear_checkout: true }],
  ]);
});

it("closes a review when the request changes or permission is lost", async () => {
  scope.requests = [{ ...asked, state: "person" }];
  const { host, click, render } = await mount();
  await click("👍 Review hand back with a reaction");
  scope.requests = [{ ...asked, state: "person", request: "new-request" }];
  await render();
  expect(host.find((el) => el.getAttribute("role") === "dialog")).toHaveLength(0);
  await click("👍 Review hand back with a reaction");
  await render("chat-a", false);
  expect(host.find((el) => el.getAttribute("role") === "dialog")).toHaveLength(0);
  expect(call).not.toHaveBeenCalled();
});

it("reports a rejected stale handoff without claiming success", async () => {
  scope.requests = [{ ...asked, state: "person" }];
  call.mockRejectedValueOnce(new Error("stale"));
  const { host, click } = await mount();
  await click("👍 Review hand back with a reaction");
  // The dialog and card both have this label. Click the dialog action explicitly.
  const dialog = host.find((el) => el.getAttribute("role") === "dialog")[0]!;
  const confirm = dialog.find((el) => el.tagName === "BUTTON" && el.textContent === "Hand back")[0]!;
  await act(async () => void dispatch(host, confirm, "click", { button: 0 }));
  expect(call).toHaveBeenCalledTimes(1);
  expect(refetch).toHaveBeenCalled();
  expect(host.textContent).toContain("could not be updated");
  expect(host.textContent).not.toContain("Handed back to the agent");
});
