import { act, type ComponentProps, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Conversation } from "@/contracts";
import { ProfileRequest } from "@/features/agents/profile-request";
import { draftStore } from "@/features/chat/drafts";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const { call, session } = vi.hoisted(() => ({
  call: vi.fn(),
  session: { owner: true, manage: true, manageChat: true, operation: true, ws: "bindery", server: "" },
}));

vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useCall: () => call,
  useHasAll: (ops: string[]) => {
    expect(ops).toContain("agents.propose_profile");
    expect(ops).toContain("approvals.answer");
    return session.operation;
  },
  useCurrentServer: () => ({ id: session.server }),
  useWorkspace: () => ({ id: session.ws, state: "active" }),
  useOp: (op: string) => ({ data: op === "people.me" ? { role: "owner" } : chat }),
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => session.owner,
  useAgentAccess: () => () => session.manage,
  useConversationAccess: () => () => session.manageChat,
}));
vi.mock("@/features/content/chat-asset-portrait", () => ({
  ProfilePortraitTarget: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("@/features/agents/profile-portrait", () => ({
  ProfilePortrait: () => <button>Generate a portrait</button>,
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({
    title,
    children,
    onOpenChange,
  }: {
    title: string;
    children: ReactNode;
    onOpenChange: (open: boolean) => void;
  }) => (
    <div role="dialog" aria-label={title}>
      <button onClick={() => onOpenChange(false)}>Close fixture dialog</button>
      {children}
    </div>
  ),
  Textarea: (props: ComponentProps<"textarea">) => <textarea {...props} />,
}));
vi.mock("@/features/chat/conversation", () => ({
  ConversationView: ({ conversation }: { conversation: Conversation }) => (
    <p>{draftStore(key(conversation.id)).get().text}</p>
  ),
}));
vi.mock("@/features/chat/agent-model", () => ({ AgentModel: () => <button>Agent model</button> }));

const agent: Agent = {
  id: "leena",
  workspace_id: "bindery",
  name: "Leena",
  copy_revision: "initial",
  lead: false,
  pinned: false,
  hidden: false,
  position: 0,
  state: "active",
  origin: "owner",
  activity: "idle",
  unread: 0,
  created_at: 0,
  updated_at: 0,
};
const chat: Conversation = {
  id: "fresh-chat",
  workspace_id: agent.workspace_id,
  title: "",
  kind: "direct",
  state: "open",
  agent_ids: [agent.id],
  pinned: false,
  preview: "",
  unread: 0,
  queued: 0,
  active: [],
  last_at: 0,
  origin: "owner",
  created_at: 0,
  updated_at: 0,
};
const key = (id: string) => JSON.stringify([session.server, agent.workspace_id, id]);
let host: Element;
let root: ReturnType<typeof createRoot>;
const initialLanguage = prefs.get().language;

beforeEach(() => {
  Object.assign(session, {
    owner: true,
    manage: true,
    manageChat: true,
    operation: true,
    ws: agent.workspace_id,
    server: crypto.randomUUID(),
  });
  call.mockReset().mockImplementation(async (op: string) => {
    if (op === "agents.get") return agent;
    if (op === "conversations.create") return chat;
    throw new Error("Unexpected operation " + op);
  });
  const doc = new Document();
  const view = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  doc.defaultView = view;
  const storage = new Map<string, string>();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", view);
  vi.stubGlobal("localStorage", {
    getItem: (name: string) => storage.get(name) ?? null,
    setItem: (name: string, value: string) => storage.set(name, value),
    removeItem: (name: string) => storage.delete(name),
  });
  prefs.set((p) => ({ ...p, language: "en" }));
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
});

afterEach(async () => {
  await act(() => root.unmount());
  prefs.set((p) => ({ ...p, language: initialLanguage }));
  vi.unstubAllGlobals();
});

const render = (profile = agent) => act(() => root.render(<ProfileRequest agent={profile} />));
const button = (name: string) => host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0];
const click = (name: string) => act(async () => void dispatch(host, button(name)!, "click", { button: 0 }));
const form = () => host.find((el) => el.tagName === "FORM")[0]!;
const submit = () => act(async () => void dispatch(host, form(), "submit"));

const textarea = () =>
  Object.entries(host.find((el) => el.tagName === "TEXTAREA")[0]!).find(([name]) =>
    name.startsWith("__reactProps"),
  )?.[1] as ComponentProps<"textarea">;
const write = (value: string) => act(() => textarea().onChange!({ target: { value } } as never));

it("puts an unsent request in a chat bound to the reviewed agent and keeps any other draft", async () => {
  draftStore(key("new")).set((d) => ({ ...d, text: "A different draft" }));
  await render();
  expect(button("Ask for profile changes")?.getAttribute("aria-haspopup")).toBe("dialog");
  expect(call).not.toHaveBeenCalled();
  await click("Ask for profile changes");
  await write("Change the job to dispatch coordinator.");
  expect(call).toHaveBeenCalledTimes(1);
  await submit();
  expect(call.mock.calls.map(([op, input]) => [op, input])).toEqual([
    ["agents.get", { id: agent.id }],
    ["agents.get", { id: agent.id }],
    ["conversations.create", { agent_ids: [agent.id], title: "Profile changes for Leena" }],
  ]);
  expect(draftStore(key(chat.id)).get()).toMatchObject({
    team: [agent.id],
    text: "Propose these profile changes for the agent with ID leena. Ask me if anything is unclear.\n\nChange the job to dispatch coordinator.",
    files: [],
  });
  expect(draftStore(key("new")).get().text).toBe("A different draft");
  await click("Close fixture dialog");
  await click("Open profile chat");
  expect(call).toHaveBeenCalledTimes(3);
});

it.each([false, true])(
  "starts from the saved profile whether the settings refresh completes before handoff: %s",
  async (refreshed) => {
    const saved = {
      ...agent,
      instructions: "Check the catalogue first.",
      copy_revision: "saved instructions",
    };
    const checking = Promise.withResolvers<Agent>();
    call.mockResolvedValueOnce(saved).mockReturnValueOnce(checking.promise);
    await render();
    await click("Ask for profile changes");
    await write("Change the job title.");
    await submit();
    if (refreshed) await render({ ...saved, activity: "working" });
    await act(async () => checking.resolve({ ...saved }));
    expect(draftStore(key(chat.id)).get().text).toContain("Change the job title.");
    expect(button("Open profile chat")).toBeDefined();
  },
);

it.each([
  { copy_revision: "new instructions" },
  { portrait: "replacement" },
  { next_ai: { provider_id: "sample-provider", model: "sample-model" } },
  { id: "other" },
  { workspace_id: "other" },
  { hidden: true },
] satisfies Partial<Agent>[])(
  "preserves the prompt when the current agent differs: %j",
  async (difference) => {
    await render();
    await click("Ask for profile changes");
    await write("Change the job title.");
    call.mockResolvedValueOnce({ ...agent, ...difference });
    await submit();
    expect(host.textContent).toContain("The agent or profile changed. Check its settings and try again.");
    expect(textarea().value).toBe("Change the job title.");
    expect(call).toHaveBeenCalledTimes(2);
    expect(draftStore(key(chat.id)).get().text).toBe("");
  },
);

it("does not hand off a request when the profile changes during chat creation", async () => {
  const creating = Promise.withResolvers<Conversation>();
  await render();
  await click("Ask for profile changes");
  await write("Change only the job.");
  call.mockResolvedValueOnce(agent).mockReturnValueOnce(creating.promise);
  await submit();
  expect(call).toHaveBeenCalledTimes(3);
  await render({ ...agent, copy_revision: "new role" });
  await act(() => creating.resolve(chat));
  expect(host.textContent).toContain("The agent or profile changed.");
  expect(textarea().value).toBe("Change only the job.");
  expect(draftStore(key(chat.id)).get().text).toBe("");
});

it("does not write a draft into a chat for a different agent", async () => {
  await render();
  await click("Ask for profile changes");
  await write("Shorten the instructions.");
  call.mockResolvedValueOnce(agent).mockResolvedValueOnce({ ...chat, agent_ids: ["other"] });
  await submit();
  expect(host.textContent).toContain("The agent or profile changed.");
  expect(textarea().value).toBe("Shorten the instructions.");
  expect(draftStore(key(chat.id)).get().text).toBe("");
});

it("does not hand off a request when access is revoked during chat creation", async () => {
  const creating = Promise.withResolvers<Conversation>();
  await render();
  await click("Ask for profile changes");
  await write("Change only the job.");
  call.mockResolvedValueOnce(agent).mockReturnValueOnce(creating.promise);
  await submit();
  session.manage = false;
  await render();
  const signal = call.mock.calls[2]?.[2] as AbortSignal | undefined;
  expect(signal?.aborted).toBe(true);
  await act(async () => creating.resolve(chat));
  expect(draftStore(key(chat.id)).get().text).toBe("");
});

it("keeps both drafts when the chat already contains words", async () => {
  draftStore(key(chat.id)).set((d) => ({ ...d, text: "My other edit" }));
  await render();
  await click("Ask for profile changes");
  await write("Shorten the instructions.");
  await submit();
  expect(host.textContent).toContain("This chat already has a draft.");
  expect(textarea().value).toBe("Shorten the instructions.");
  expect(draftStore(key(chat.id)).get().text).toBe("My other edit");
});

it("keeps the request editable when the dialog closes during a check", async () => {
  const checking = Promise.withResolvers<Agent>();
  await render();
  await click("Ask for profile changes");
  await write("Change the title only.");
  call.mockReturnValueOnce(checking.promise);
  await submit();
  await click("Close fixture dialog");
  const signal = call.mock.calls[1]?.[2] as AbortSignal;
  expect(signal.aborted).toBe(true);
  await click("Ask for profile changes");
  await act(async () => checking.resolve(agent));
  expect(call).toHaveBeenCalledTimes(3);
  expect(textarea().value).toBe("Change the title only.");
});

it("requires a current owner, agent access and a host that supports proposal review", async () => {
  for (const permission of ["owner", "manage", "operation"] as const) {
    session[permission] = false;
    await render();
    expect(button("Ask for profile changes")).toBeUndefined();
    session[permission] = true;
  }
  await render({ ...agent, tools: ["files.*"] });
  expect(button("Ask for profile changes")).toBeUndefined();
  await render({ ...agent, state: "paused" });
  expect(button("Ask for profile changes")).toBeUndefined();
  expect(call).not.toHaveBeenCalled();
});

it("keeps the chat draft when the reader can no longer manage portraits from that chat", async () => {
  await render();
  await click("Ask for profile changes");
  await write("Make a fern portrait.");
  await submit();
  expect(button("Generate a portrait")).toBeDefined();
  expect(button("Agent model")).toBeDefined();

  session.manageChat = false;
  await render();
  expect(button("Generate a portrait")).toBeUndefined();
  expect(button("Agent model")).toBeUndefined();
  expect(draftStore(key(chat.id)).get().text).toContain("Make a fern portrait.");

  session.owner = false;
  await render();
  expect(button("Open profile chat")).toBeUndefined();
  expect(call.mock.calls.map(([op]) => op)).toEqual(["agents.get", "agents.get", "conversations.create"]);
});

it("drafts in Hindi and leaves the prompt in the form if the returned chat is for someone else", async () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  call.mockResolvedValueOnce(agent).mockResolvedValueOnce({ ...chat, agent_ids: ["someone-else"] });
  await render();
  await click("प्रोफ़ाइल में बदलाव माँगें");
  expect(button("चैट का मसौदा खोलें")).toBeDefined();
  expect(host.textContent).toContain("आप क्या बदलना चाहते हैं?");
  await write("काम का नाम बदलें।");
  await submit();
  expect(host.textContent).toContain("एजेंट या उसकी प्रोफ़ाइल बदल गई है।");
  expect(textarea().value).toBe("काम का नाम बदलें।");
  expect(draftStore(key(chat.id)).get().text).toBe("");
  await submit();
  expect(draftStore(key(chat.id)).get().text).toBe(
    "आईडी leena वाले एजेंट की प्रोफ़ाइल में ये बदलाव सुझाएँ। कुछ स्पष्ट न हो तो मुझसे पूछें।\n\nकाम का नाम बदलें।",
  );
});
