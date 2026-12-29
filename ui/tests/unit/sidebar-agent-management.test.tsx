import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Me } from "@/contracts";
import { canChangeList, useAgentListActions } from "@/features/agents/list-actions";
import { profilePath, requestedTab } from "@/features/agents/settings-route";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

const agent: Agent = {
  id: "ira",
  name: "Ira",
  workspace_id: "print",
  lead: false,
  pinned: false,
  hidden: false,
  position: 0,
  state: "active",
  activity: "idle",
  unread: 0,
  origin: "owner",
  created_at: 1,
  updated_at: 2,
};
const fixture = vi.hoisted(() => ({
  workspace: "print",
  reader: { role: "owner" } as Me,
  call: vi.fn(),
  toast: vi.fn(),
  operations: new Map(
    ["agents.get", "agents.update", "agents.archive", "agents.restore"].map((op) => [op, {}]),
  ),
  place: { path: "/chat/nila" },
}));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => fixture.call,
  useWorkspace: () => ({ id: fixture.workspace }),
  useStatus: () => ({ state: "online" }),
  useOp: () => ({ data: fixture.reader }),
  useOperations: () => ({ data: fixture.operations }),
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  usePlace: () => fixture.place,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  toast: fixture.toast,
  Dialog: ({ title, actions }: { title: string; actions: ReactNode }) => (
    <div role="dialog">
      {title}
      {actions}
    </div>
  ),
}));

let root: ReturnType<typeof createRoot>;
let host: Element;
let client: QueryClient;
const language = prefs.get().language;
beforeEach(() => {
  fixture.call.mockReset();
  fixture.toast.mockReset();
  fixture.workspace = "print";
  fixture.reader = { role: "owner" };
  fixture.place = { path: "/chat/nila" };
  client = new QueryClient();
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set((p) => ({ ...p, language }));
  vi.unstubAllGlobals();
});

function Actions({ target }: { target: Agent }) {
  const actions = useAgentListActions();
  const hide = actions.visibilityAction(target);
  const archive = actions.archiveAction(target, () => ({ current: null }), true);
  return (
    <>
      {hide && <button onClick={hide.onSelect}>{hide.label}</button>}
      {archive && <button onClick={archive.onSelect}>{archive.label}</button>}
      {actions.dialog}
    </>
  );
}
const render = (target = agent) =>
  act(() =>
    root.render(
      <QueryClientProvider client={client}>
        <Actions target={target} />
      </QueryClientProvider>,
    ),
  );
const click = (label: string) =>
  act(async () => {
    const button = host.find((el) => el.tagName === "BUTTON" && el.textContent === label).at(-1);
    expect(button).toBeDefined();
    dispatch(host, button!, "click", { button: 0 });
  });

it.each([
  ["en", "Archive", "Archive Ira?", "Cancel"],
  ["hi", "संग्रह में रखें", "Ira को संग्रह में रखें?", "रद्द करें"],
] as const)(
  "cancels the %s archive review without even reading and rejects a newly started run",
  async (language, archive, title, cancel) => {
    prefs.set((p) => ({ ...p, language }));
    await render();
    await click(archive);
    expect(host.textContent).toContain(title);
    await click(cancel);
    expect(fixture.call).not.toHaveBeenCalled();
    fixture.call.mockResolvedValueOnce({ ...agent, run_id: "new-work", activity: "working" });
    await click(archive);
    await click(archive);
    expect(fixture.call).toHaveBeenCalledExactlyOnceWith(
      "agents.get",
      { id: agent.id },
      expect.any(AbortSignal),
    );
    expect(fixture.toast).toHaveBeenCalledOnce();
    expect(host.textContent).not.toContain(title);
  },
);

it.each(["workspace", "reader", "agent access", "chat"])(
  "a pending hide stops after a change to %s",
  async (change) => {
    const pending = Promise.withResolvers<Agent>();
    fixture.call.mockReturnValueOnce(pending.promise);
    await render();
    await click("Keep out of the list");
    if (change === "workspace") fixture.workspace = "other";
    if (change === "reader") fixture.reader = { role: "viewer", device_id: "viewer", may: ["agents.get"] };
    if (change === "agent access") fixture.reader = { role: "owner", agents: { ira: "view" } };
    if (change === "chat") fixture.place = { path: "/chat/another" };
    await render();
    await act(async () => pending.resolve(agent));
    expect(fixture.call).toHaveBeenCalledTimes(1);
  },
);

it("a closed archive review cannot reappear when permission returns", async () => {
  await render();
  await click("Archive");
  fixture.reader = { role: "owner", agents: {} };
  await render();
  fixture.reader = { role: "owner" };
  await render();
  expect(host.textContent).not.toContain("Archive Ira?");
  expect(fixture.call).not.toHaveBeenCalled();
});

it("shows and restores with distinct operations and never exposes a lead or a different workspace", async () => {
  const hidden = { ...agent, hidden: true };
  const archived = { ...agent, state: "archived" as const };
  for (const source of [
    { ...agent, lead: true },
    { ...agent, workspace_id: "elsewhere" },
  ]) {
    expect(canChangeList(fixture, source, "archive")).toBe(false);
    expect(canChangeList(fixture, source, "hide")).toBe(false);
  }
  fixture.call
    .mockResolvedValueOnce(hidden)
    .mockResolvedValueOnce(agent)
    .mockResolvedValueOnce(archived)
    .mockResolvedValueOnce(agent);
  await render(hidden);
  await click("Show in the list");
  await render(archived);
  await click("Bring back");
  expect(fixture.call).toHaveBeenNthCalledWith(
    2,
    "agents.update",
    { id: "ira", hidden: false },
    expect.any(AbortSignal),
  );
  expect(fixture.call).toHaveBeenNthCalledWith(4, "agents.restore", { id: "ira" }, expect.any(AbortSignal));
});

it("only the targeted panel consumes a notification request and full view stays on that level", () => {
  const q = new URLSearchParams({ panel: "agent-settings:ira", agentTab: "ira:notifications", tab: "work" });
  expect(requestedTab(q, "ira")).toBe("notifications");
  expect(requestedTab(q, "nila")).toBeUndefined();
  q.set("panel", "agent-settings:nila");
  expect(requestedTab(q, "ira")).toBeUndefined();
  expect(requestedTab(q, "nila")).toBeUndefined();
  expect(profilePath("a/b", "notifications")).toBe("/agents/a%2Fb?tab=notifications");
});
