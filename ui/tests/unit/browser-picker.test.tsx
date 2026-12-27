import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Tab } from "@/contracts";
import { ElementButton } from "@/features/browser/elements";
import type { Frame } from "@/features/browser/stream";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, listeners, draft } = vi.hoisted(() => ({
  call: vi.fn(),
  listeners: new Set<(s: { kind: string; workspace_id: string; channel: string }) => void>(),
  draft: {
    value: { text: "" } as { text: string; tab?: { elements: { ref: string }[] } },
    get: () => draft.value,
    set: (change: (d: typeof draft.value) => typeof draft.value) => {
      draft.value = change(draft.value);
    },
  },
}));
const engine = {
  onSignal: (_: string, f: Parameters<typeof listeners.add>[0]) => {
    listeners.add(f);
    return () => void listeners.delete(f);
  },
};
let mention = () => Promise.resolve();

vi.mock("@/engine", () => ({
  asError: (e: Error) => e,
  useCall: () => call,
  useEngine: () => engine,
  useHasAll: () => true,
  useOp: () => ({ data: [] }),
  useWorkspace: () => ({ id: "sample" }),
}));
vi.mock("@/engine/workspace-name", () => ({ workspaceName: () => "Sample" }));
vi.mock("@/features/agents/names", () => ({ agentName: () => "Helper" }));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ team: [{ id: "agent" }], lead: { id: "agent" }, query: {} }),
}));
vi.mock("@/features/chat/draft-writer", () => ({ writableHere: () => true }));
vi.mock("@/features/chat/new-draft", () => ({
  useBrowserDraft: () => ({ chat: "chat", draft: "chat" }),
  newChatArea: () => "new",
}));
vi.mock("@/features/chat/drafts", () => ({ draftStore: () => draft, useDraftKey: () => "new" }));
vi.mock("@/features/chat/tab-reference", () => ({
  canReadTabs: () => true,
  elementLimit: 5,
  elementRole: () => "Button",
  previewElements: () => call(),
  reviewTabMention: () => mention(),
  tabRef: () => ({ id: "one", agent: "agent" }),
}));
vi.mock("@/features/chat/use-tab-choice", () => ({ useTabRecipient: () => "agent" }));
vi.mock("@/features/browser/profile-label", () => ({
  useTabProfiles: () => ({ get: () => ({}), label: () => "Fixture", query: {} }),
}));
vi.mock("@/shell/panel", () => ({ closePanel: () => {} }));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/shell/router", () => ({ go: () => {} }));
vi.mock("@/i18n", () => ({ t: (s: string) => s }));
vi.mock("@/i18n/said", () => ({ said: (s: string) => s }));
vi.mock("@/kit", () => ({
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  useStore: (s: typeof draft) => s.get(),
  Waiting: () => null,
  Select: () => null,
  IconButton: () => null,
  Button: ({ children, onClick, disabled }: ComponentProps<"button">) => (
    <button onClick={onClick} disabled={disabled}>
      {children}
    </button>
  ),
  Dialog: ({ children, actions }: ComponentProps<"div"> & { actions: React.ReactNode }) => (
    <div role="dialog">
      {children}
      {actions}
    </div>
  ),
}));

const tab = { id: "one", url: "http://127.0.0.1:8000/first", state: "agent", live: true } as Tab;
const element = (stamp: string) => ({
  stamp,
  ref: "ref-" + stamp,
  role: "button",
  label: "Item " + stamp,
  rect: [0, 0, 1, 1],
});
const read = (stamp: string) => ({ items: [element(stamp)], truncated: false });
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  draft.value = { text: "" };
  mention = () => Promise.resolve();
  call.mockReset();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("requestAnimationFrame", () => 0);
});
afterEach(async () => {
  await act(() => root.unmount());
  vi.unstubAllGlobals();
});

async function open() {
  const page = new Document();
  const view = Object.assign(new EventTarget(), { document: page, HTMLIFrameElement: class {} });
  page.defaultView = view;
  vi.stubGlobal("document", page);
  vi.stubGlobal("window", view);
  const host = page.createElement("div");
  page.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  const render = (frame: string | null, url = tab.url) => {
    const picture: Frame | null = frame ? { document: frame, data: frame, width: 1, height: 1 } : null;
    return act(async () => root.render(<ElementButton tab={{ ...tab, url }} frame={picture} />));
  };
  const all = (name: string) =>
    host.find(
      (e) => e.tagName === "BUTTON" && (e.textContent === name || e.getAttribute("aria-label") === name),
    );
  const click = (name: string) => act(async () => void dispatch(host, all(name)[0]!, "click", { button: 0 }));
  const note = () =>
    host.find((e) => e.tagName === "TEXTAREA")[0] as (Element & { value: string }) | undefined;
  /** React keeps a node's handlers on the node. A fake field has no native typing. */
  const write = (value: string) =>
    act(() => {
      const [, props] = Object.entries(note()!).find(([k]) => k.startsWith("__reactProps"))!;
      (props as ComponentProps<"textarea">).onChange!({ target: { value } } as never);
    });
  const disabled = (name: string) => all(name)[0]!.getAttribute("disabled") !== null;
  const navigate = () =>
    act(() => {
      for (const f of listeners) f({ kind: "navigated", workspace_id: "sample", channel: tab.id });
    });
  await render("first");
  await click("Pick element");
  return { render, all, click, note, write, disabled, navigate };
}

const first = "Button · Item a [ref-a]";
const second = "Button · Item b [ref-b]";

it("keeps the question while the page is replaced and waits for an explicit new element", async () => {
  call.mockResolvedValue(read("a"));
  const view = await open();
  await view.click(first);
  await view.write("What is missing?");
  const field = view.note();
  call.mockResolvedValue(read("b"));
  await view.navigate();
  await view.render(null);
  expect(view.note()).toBe(field);
  expect(view.note()!.value).toBe("What is missing?");
  expect(view.all(first)).toEqual([]);
  expect(view.disabled("Add to draft")).toBe(true);
  await view.render("second", "http://127.0.0.1:8000/second");
  expect(view.note()!.value).toBe("What is missing?");
  expect(view.disabled("Add to draft")).toBe(true);
  await view.click("Choose a replacement");
  await view.click(second);
  expect(view.note()!.value).toBe("What is missing?");
  await view.click("Add to draft");
  expect(draft.value.text).toBe("What is missing?");
  expect(draft.value.tab?.elements).toEqual([{ ref: "ref-b", stamp: "b" }]);
});

it("does not offer what was read from the page before a navigation", async () => {
  const late = Promise.withResolvers<ReturnType<typeof read>>();
  call.mockReturnValue(late.promise);
  const view = await open();
  await view.navigate();
  await view.render("second");
  await act(async () => late.resolve(read("a")));
  expect(view.all(first)).toEqual([]);
});

it("does not add a reference whose page changed while it was being checked", async () => {
  call.mockResolvedValue(read("a"));
  const check = Promise.withResolvers<void>();
  mention = () => check.promise;
  const view = await open();
  await view.click(first);
  await view.write("Keep me");
  await view.click("Add to draft");
  await view.navigate();
  await view.render(null);
  await view.render("second");
  await act(async () => check.resolve());
  expect(draft.value).toEqual({ text: "" });
  expect(view.note()!.value).toBe("Keep me");
});
