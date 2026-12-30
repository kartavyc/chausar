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

it("acts on the exact request and opens the existing panel after takeover", async () => {
  const { host, buttons, click, render } = await mount();
  expect(host.textContent).not.toMatch(/Sample private|sample\.invalid|tab-one|request-one/);
  const description = buttons("Take over and open tab")[0]?.getAttribute("aria-describedby");
  expect(host.find((element) => element.getAttribute("id") === description)[0]?.getAttribute("role")).toBe(
    "status",
  );
  await click("Take over and open tab");
  expect(call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["browser.take", expected],
    ["browser.select_tab", expected],
  ]);
  expect(openPanel).toHaveBeenCalledExactlyOnceWith("browser-tab", "tab-one");

  scope.requests = [{ ...asked, state: "person", clear_checkout: true }];
  await render();
  await click("Clear page and hand back");
  expect(call.mock.calls.at(-1)?.slice(0, 2)).toEqual([
    "browser.hand_back",
    { ...expected, clear_checkout: true },
  ]);
  scope.requests = [];
  await render();
  expect(buttons("Clear page and hand back")).toHaveLength(0);
  expect(host.textContent).toContain("Handed back to the agent");
});

it("does not open a stale, closed, or unavailable tab or display operation details", async () => {
  const { host, click, render, buttons } = await mount();
  call.mockRejectedValueOnce(new Error("Sample private reason"));
  await click("Take over and open tab");
  expect(call).toHaveBeenCalledTimes(1);
  expect(refetch).toHaveBeenCalled();
  expect(openPanel).not.toHaveBeenCalled();
  expect(host.find((el) => el.getAttribute("role") === "alert")[0]?.textContent).toContain("try again");
  expect(host.textContent).not.toContain("Sample private reason");
  scope.requests = [{ ...asked, live: false }];
  await render();
  expect(buttons("Take over and open tab")).toHaveLength(0);
  expect(host.textContent).toContain("This tab is unavailable");
  scope.requests = [{ ...asked, state: "closed" }];
  await render();
  expect(host.textContent).not.toContain("Browser handoff");
});

it("keeps another chat, workspace, or device from acting on the request", async () => {
  const { host, location, render } = await mount();
  await render("chat-a", false);
  expect(host.textContent).toContain("Continue writing here");
  expect(host.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  scope.owner = false;
  await render();
  expect(host.textContent).toBe("");
  scope.owner = true;
  scope.workspace = "other";
  await render();
  expect(host.textContent).toBe("");
  scope.workspace = "sample";
  location.pathname = "/chat/chat-b";
  await render("chat-b");
  expect(host.textContent).toBe("");
  expect(call).not.toHaveBeenCalled();
});

it("does not open the panel in a different chat after a delayed take", async () => {
  const { click, location, render } = await mount();
  let finish!: (value: unknown) => void;
  call.mockReturnValueOnce(new Promise((resolve) => (finish = resolve)));
  await click("Take over and open tab");
  location.pathname = "/chat/chat-b";
  await render("chat-b");
  await act(() => finish({}));
  expect(call).toHaveBeenCalledTimes(1);
  expect(openPanel).not.toHaveBeenCalled();
});

it("shows Hindi labels for both phases", async () => {
  const { host, render, buttons } = await mount();
  scope.language = "hi";
  await render();
  expect(host.textContent).toContain("ब्राउज़र का नियंत्रण");
  expect(buttons("नियंत्रण लें और टैब खोलें")).toHaveLength(1);
  scope.requests = [{ ...asked, state: "person" }];
  await render();
  expect(host.textContent).toContain("टैब आपके नियंत्रण में है");
  expect(buttons("Hand back")).toHaveLength(0);
});

it("links a side conversation to its full chat before opening any browser panel", async () => {
  const { host, location, render, buttons } = await mount();
  location.pathname = "/chat/chat-b";
  await render("chat-a", true, true);
  const link = host.find((element) => element.tagName === "A")[0];
  expect(link?.textContent).toBe("Open chat");
  expect(link?.getAttribute("href")).toBe("/chat/chat-a");
  expect(buttons("Take over and open tab")).toHaveLength(0);
  expect(call).not.toHaveBeenCalled();
});

it("keeps a double press and a late selection from opening a replacement request", async () => {
  const selection = Promise.withResolvers<void>();
  call.mockResolvedValueOnce({}).mockReturnValueOnce(selection.promise);
  const { click, render, buttons } = await mount();
  await click("Take over and open tab");
  expect(buttons("Take over and open tab")[0]?.getAttribute("aria-busy")).toBe("true");
  await click("Take over and open tab");
  scope.requests = [{ ...asked, request: "replacement" }];
  await render();
  await act(async () => selection.resolve());
  expect(call.mock.calls.map(([op]) => op)).toEqual(["browser.take", "browser.select_tab"]);
  expect(openPanel).not.toHaveBeenCalled();
  expect(buttons("Take over and open tab")).toHaveLength(1);
});

it("keeps hand-back locked until the updated request is read after a lost acknowledgement", async () => {
  scope.requests = [{ ...asked, state: "person" }];
  const read = Promise.withResolvers<void>();
  refetch.mockReturnValueOnce(read.promise);
  call.mockRejectedValueOnce({ code: "uncertain" });
  const { host, click, render, buttons } = await mount();
  expect(host.textContent).toContain("gives the agent a blank tab");
  await click("Hand back");
  expect(host.textContent).toContain("Check who has control");
  expect(host.textContent).not.toContain("Handed back to the agent");
  expect(buttons("Hand back")[0]?.getAttribute("aria-busy")).toBe("true");
  await click("Hand back");
  scope.requests = [];
  await render();
  await act(async () => read.resolve());
  expect(call).toHaveBeenCalledTimes(1);
  expect(refetch).toHaveBeenCalledTimes(1);
  expect(buttons("Hand back")).toHaveLength(0);
});

it("keeps a paired owner on the private handoff status through both phases", async () => {
  scope.host = false;
  const { host, render } = await mount();
  expect(host.textContent).toContain("Open this chat on the computer running Chausar");
  expect(host.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  scope.requests = [{ ...asked, state: "person" }];
  await render();
  expect(host.textContent).toContain("Hand back the tab there");
  expect(host.find((el) => el.tagName === "BUTTON")).toHaveLength(0);
  expect(call).not.toHaveBeenCalled();
  expect(openPanel).not.toHaveBeenCalled();
});

it("explains a replaced request in Hindi without opening the replacement or exposing private details", async () => {
  scope.language = "hi";
  call.mockRejectedValueOnce({ code: "not_allowed_now", message: asked.reason });
  const { host, click, render } = await mount();
  await click("नियंत्रण लें और टैब खोलें");
  scope.requests = [{ ...asked, request: "replacement" }];
  await render();
  expect(host.textContent).toContain("इस टैब का अनुरोध बदल गया है");
  expect(host.textContent).not.toContain(asked.reason);
  expect(call).toHaveBeenCalledTimes(1);
  expect(openPanel).not.toHaveBeenCalled();
});
