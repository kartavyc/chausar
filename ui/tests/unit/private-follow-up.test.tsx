import { act, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Conversation, Message, Role } from "@/contracts";
import { MemberThreads } from "@/features/chat/member-threads";
import { FollowUpSource, usePrivateFollowUp } from "@/features/chat/private-room-chat";
import type { Dialog } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const { call, go, state } = vi.hoisted(() => ({
  call: vi.fn(),
  go: vi.fn(),
  state: {
    role: "member" as Role,
    may: (_op: string): boolean => true,
    level: "chat",
    asleep: false,
    supported: true,
    workspace: { id: "workshop", state: "active" },
    main: "team" as string | undefined,
    query: "",
    link: { is_default: true, follow_up: false } as {
      is_default: boolean;
      follow_up: boolean;
      room_id?: string;
      message_id?: string;
    },
    threads: [] as { id: string; title: string; is_default: boolean; follow_up: boolean }[],
    room: {} as { data?: unknown; error?: unknown },
    agents: [] as Agent[],
  },
}));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useCall: () => call,
  useHasAll: () => state.supported,
  useOp: (op: string, _input: unknown, options: { enabled?: boolean }) => {
    if (options.enabled === false) return {};
    if (op === "conversations.member_thread_source") return { data: state.link, isFetchedAfterMount: true };
    if (op === "conversations.member_threads") return { data: state.threads, isFetchedAfterMount: true };
    if (op === "messages.get") return { data: reply };
    return state.room;
  },
  useWorkspace: () => state.workspace,
}));
vi.mock("@/features/agents/use-agents", () => ({
  useWho: () => ({ self: "reader", byId: new Map(state.agents.map((a) => [a.id, a])) }),
}));
vi.mock("@/shell/asleep", () => ({ useAsleep: () => state.asleep }));
vi.mock("@/shell/role", () => ({
  useRole: () => state.role,
  useCan: () => state.may,
  useMay: (op: string) => state.may(op),
  useConversationAccess: () => () => state.level === "chat",
}));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/shell/router", async (load) => ({
  ...(await load<typeof import("@/shell/router")>()),
  go,
  usePlace: () => ({ query: new URLSearchParams(state.query) }),
  Link: ({ to, children }: { to: string; children: string }) => <a href={to}>{children}</a>,
}));
vi.mock("@/features/chat/side-panel-chat", () => ({ usePanelChat: () => state.main }));
vi.mock(import("@/kit"), async (load) => ({
  ...(await load()),
  Dialog: ({ title, about, children, actions }: ComponentProps<typeof Dialog>) => (
    <div role="dialog" aria-label={String(title)}>
      {about}
      {children}
      {actions}
    </div>
  ),
}));

const agent = (id: string, change: Partial<Agent> = {}) =>
  ({ id, name: id, workspace_id: "workshop", state: "active", hidden: false, ...change }) as Agent;
const room = {
  id: "team",
  workspace_id: "workshop",
  kind: "group",
  state: "open",
  agent_access: "chat",
  agent_ids: ["Lead", "Guide"],
  origin: "person:reader",
  title: "Shared lavender order",
} as Conversation;
const reply = {
  id: "reply",
  seq: 23,
  updated_at: 710,
  conversation_id: "team",
  workspace_id: "workshop",
  sender: { kind: "agent", agent_id: "Guide" },
  state: "complete",
  parts: [{ type: "text", text: "The shared order is lavender." }],
} as unknown as Message;
const asked = { ...reply, id: "asked", sender: { kind: "person", device_id: "other" } } as Message;
const member = {
  id: "private",
  workspace_id: "workshop",
  kind: "direct",
  origin: "model-client:member:x",
} as Conversation;

const original = { ...state };
const originalPrefs = prefs.get();
let dom: Document;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  Object.assign(state, original, { agents: [agent("Lead"), agent("Guide")] });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  dom = new Document();
  vi.stubGlobal("document", dom);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      HTMLIFrameElement: class {},
      location: { search: "?message=earlier" },
    }),
  );
  dom.defaultView = window;
  root = createRoot(dom.body as never);
  go.mockReset();
  call.mockReset().mockImplementation(async (op: string, input: { id: string }) => {
    if (op === "conversations.get") return room;
    if (op === "messages.get") return input.id === "asked" ? asked : reply;
    return { id: "private" };
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set(originalPrefs);
  vi.unstubAllGlobals();
});

function Room({ message, chat = room }: { message: Message; chat?: Conversation }) {
  const follow = usePrivateFollowUp(chat);
  const open = follow.open(message);
  return (
    <>
      {open && <button onClick={() => open(null)}>Offer</button>}
      {follow.dialog}
    </>
  );
}
const show = (message = reply, chat = room) =>
  act(async () => root.render(<Room message={message} chat={chat} />));
const button = (name: string) => dom.body.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0];
async function press(name: string, clicks = 1) {
  const target = button(name);
  expect(target, name).toBeDefined();
  await act(async () => {
    for (let i = 0; i < clicks; i++) dispatch(dom.body, target!, "click");
  });
}

it("opens the reply's own agent once, keeps the way back and never sends or copies the message", async () => {
  await show();
  await press("Offer");
  expect(call).not.toHaveBeenCalled();
  expect(dom.body.textContent).toContain("are not copied there");
  expect(button("Lead")).toBeUndefined();
  await press("Guide", 3);
  expect(call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["conversations.get", { id: "team" }],
    ["messages.get", { id: "reply" }],
    [
      "conversations.start_member_thread",
      {
        agent_id: "Guide",
        title: "Private follow-up 23",
        source: { room_id: "team", message_id: "reply", expected_updated_at: 710 },
      },
    ],
  ]);
  expect(go).toHaveBeenCalledTimes(1);
  const to = new URL(go.mock.calls[0]![0], "http://local");
  expect(to.pathname).toBe("/chat/team");
  expect(Object.fromEntries(to.searchParams)).toEqual({
    panel: "conversation:private",
    "follow-up": "private:team:reply",
  });
  expect(button("Guide")).toBeUndefined();
});

it("lets a person's message choose among active agents of this workspace only", async () => {
  state.agents = [agent("Lead"), agent("Guide", { state: "paused" })];
  await show(asked);
  await press("Offer");
  expect(button("Lead")).toBeDefined();
  expect(button("Guide")).toBeUndefined();
  await show();
  expect(button("Offer")).toBeUndefined();
  state.agents = [agent("Lead", { workspace_id: "other" }), agent("Guide", { hidden: true })];
  await show(asked);
  expect(button("Offer")).toBeUndefined();
});

it.each([
  ["an owner", () => (state.role = "owner")],
  ["a viewer", () => (state.role = "viewer")],
  ["view-only access", () => (state.level = "view")],
  ["a missing permission", () => (state.may = (op) => op !== "conversations.open_member_chat")],
  ["no branch support", () => (state.may = (op) => op !== "conversations.start_member_thread")],
  ["an older engine", () => (state.supported = false)],
  ["a sleeping workspace", () => (state.asleep = true)],
  ["another workspace", () => (state.workspace = { id: "other", state: "active" })],
  ["a room outside the main view", () => (state.main = undefined)],
])("offers nothing for %s", async (_, change) => {
  change();
  await show();
  expect(button("Offer")).toBeUndefined();
});

it("offers nothing outside an open team chat or for unfinished and automatic messages", async () => {
  for (const change of [
    { kind: "direct" },
    { state: "paused" },
    { channel_id: "main", channel_state: "archived" },
    { origin: "history_import" },
    { parent_id: "source" },
  ]) {
    await show(reply, { ...room, ...change } as Conversation);
    expect(button("Offer")).toBeUndefined();
  }
  for (const change of [
    { state: "writing" },
    { sender: { kind: "chausar" } },
    { sender: { kind: "agent", agent_id: "Former" } },
    { parts: [{ type: "imported_turn" }] },
    { conversation_id: "elsewhere" },
  ]) {
    await show({ ...reply, ...change } as Message);
    expect(button("Offer")).toBeUndefined();
  }
});

it("closes an open choice when access ends and does not navigate from a late answer", async () => {
  let answer!: (chat: { id: string }) => void;
  const late = new Promise<{ id: string }>((resolve) => (answer = resolve));
  const now = call.getMockImplementation()!;
  call.mockImplementation((op: string, input: { id: string }) =>
    op === "conversations.start_member_thread" ? late : now(op, input),
  );
  await show();
  await press("Offer");
  await press("Guide");
  state.level = "view";
  await show();
  expect(button("Guide")).toBeUndefined();
  await act(async () => answer({ id: "private" }));
  expect(go).not.toHaveBeenCalled();
  state.level = "chat";
  await show();
  expect(button("Guide")).toBeUndefined();
  expect(button("Offer")).toBeDefined();
});

it("stays in the team chat when the message moved or the engine refuses", async () => {
  const now = call.getMockImplementation()!;
  for (const [refused, result] of [
    ["messages.get", () => Promise.resolve({ ...reply, conversation_id: "elsewhere" })],
    ["messages.get", () => Promise.resolve({ ...reply, updated_at: 711 })],
    ["messages.get", () => Promise.reject({ code: "not_found", message: "Gone" })],
    ["conversations.start_member_thread", () => Promise.reject({ code: "not_found", message: "Gone" })],
  ] as const) {
    call.mockClear();
    call.mockImplementation((op: string, input: { id: string }) =>
      op === refused ? result() : now(op, input),
    );
    await show();
    await press("Offer");
    await press("Guide");
    expect(call.mock.lastCall![0]).toBe(refused);
    expect(go).not.toHaveBeenCalled();
    expect(button("Guide")).toBeDefined();
    await press("Cancel");
  }
});

it.each([
  ["en", "Go to the original message", "The team chat is not copied here"],
  ["hi", "मूल संदेश पर जाएँ", "टीम की बातचीत यहाँ कॉपी नहीं होती"],
] as const)("links back in %s only while the team chat is readable", async (language, link, about) => {
  prefs.set({ ...originalPrefs, language });
  const source = (chat = member) => act(async () => root.render(<FollowUpSource chat={chat} />));
  state.query = "follow-up=private:team:reply";
  state.room = { data: room };
  await source();
  expect(dom.body.textContent).toContain(link);
  expect(dom.body.textContent).toContain(about);
  expect(dom.body.textContent).not.toContain("lavender");
  expect(dom.body.find((el) => el.tagName === "A")[0]!.getAttribute("href")).toBe("/chat/team?message=reply");
  for (const gone of [
    { data: room, error: { code: "not_found" } },
    { data: { ...room, workspace_id: "other" } },
    { data: { ...room, id: "elsewhere" } },
    { data: { ...room, kind: "direct" } },
    {},
  ]) {
    state.room = gone;
    await source();
    expect(dom.body.textContent).toBe("");
  }
  state.room = { data: room };
  for (const query of [
    "",
    "follow-up=other:team:reply",
    "follow-up=private:team",
    "follow-up=private:a:b:c",
  ]) {
    state.query = query;
    await source();
    expect(dom.body.textContent).toBe("");
  }
  state.query = "follow-up=private:team:reply";
  await source({ ...member, origin: "person:reader" });
  expect(dom.body.textContent).toBe("");
});

it("restores the saved source with no URL hint, ignores a forged hint and hides stale links", async () => {
  state.room = { data: room };
  state.link = { is_default: false, follow_up: true, room_id: "team", message_id: "original" };
  const render = () => act(async () => root.render(<FollowUpSource chat={member} />));
  for (const query of ["", "follow-up=private:team:forged"]) {
    state.query = query;
    await render();
    expect(dom.body.find((el) => el.tagName === "A")[0]?.getAttribute("href")).toBe(
      "/chat/team?message=original",
    );
  }
  state.link = { is_default: false, follow_up: true };
  await render();
  expect(dom.body.find((el) => el.tagName === "A")).toHaveLength(0);
  expect(dom.body.textContent).toContain("no longer available");
  state.link = { is_default: false, follow_up: false };
  await render();
  expect(dom.body.textContent).toBe("");
});

it("rechecks the selected private thread before switching and never falls back to the default", async () => {
  state.threads = [{ id: "named", title: "Blue samples", is_default: false, follow_up: false }];
  const close = vi.fn();
  const showPicker = () =>
    act(async () =>
      root.render(<MemberThreads chat={member} agents={[agent("Guide")]} beside={false} close={close} />),
    );
  await showPicker();
  expect(dom.body.textContent).toContain("Start private chat");
  for (const changes of [
    { origin: "owner" },
    { agent_ids: ["Lead"] },
    { state: "paused" },
    { workspace_id: "another" },
    { agent_access: "view" },
  ]) {
    call.mockResolvedValueOnce({ ...member, id: "named", state: "open", agent_ids: ["Guide"], ...changes });
    await press("Blue samples");
    expect(close).not.toHaveBeenCalled();
    expect(go).not.toHaveBeenCalled();
  }
  call.mockResolvedValueOnce({ ...member, id: "named", state: "open", agent_ids: ["Guide"] });
  await press("Blue samples", 3);
  expect(call).toHaveBeenCalledTimes(6);
  expect(call.mock.lastCall?.slice(0, 2)).toEqual(["conversations.get", { id: "named" }]);
  expect(go).toHaveBeenCalledExactlyOnceWith("/chat/named");
  expect(close).toHaveBeenCalledTimes(1);
  prefs.set({ ...originalPrefs, language: "hi" });
  await showPicker();
  expect(dom.body.textContent).toContain("निजी चैट शुरू करें");
});

it("starts one named private chat without copying a shared title or sending a message", async () => {
  const close = vi.fn();
  await act(async () =>
    root.render(<MemberThreads chat={room} agents={[agent("Guide")]} beside={false} close={close} />),
  );
  const input = dom.body.find((el) => el.tagName === "INPUT")[0]!;
  const form = dom.body.find((el) => el.tagName === "FORM")[0]!;
  const props = Object.entries(input).find(([key]) =>
    key.startsWith("__reactProps"),
  )?.[1] as ComponentProps<"input">;
  await act(() => void dispatch(dom.body, form, "submit"));
  expect(call).not.toHaveBeenCalled();
  await act(() => props.onChange?.({ target: { value: "  Blue samples  " } } as never));
  call.mockResolvedValueOnce({ id: "new-thread" }).mockResolvedValueOnce({
    ...member,
    id: "new-thread",
    state: "open",
    agent_ids: ["Guide"],
  });
  await act(async () => {
    dispatch(dom.body, form, "submit");
    dispatch(dom.body, form, "submit");
  });
  expect(call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["conversations.start_member_thread", { agent_id: "Guide", title: "Blue samples" }],
    ["conversations.get", { id: "new-thread" }],
  ]);
  expect(close).toHaveBeenCalledTimes(1);
  expect(go).toHaveBeenCalledExactlyOnceWith("/chat/new-thread");
});
