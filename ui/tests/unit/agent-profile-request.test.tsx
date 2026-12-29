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
  session: {
    owner: true,
    host: true,
    manage: true,
    manageChat: true,
    operation: true,
    ws: "bindery",
    server: "",
  },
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
  useOp: (op: string) => ({ data: op === "people.me" ? { role: "owner", host_owner: session.host } : chat }),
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
vi.mock("@/features/chat/workspace-context", () => ({
  useWorkspaceFiles: () => true,
  WorkspaceBrowse: ({ attach, close }: { attach: (file: unknown) => void; close: () => void }) => (
    <button
      onClick={() => {
        attach(selectedPicture);
        close();
      }}
    >
      Attach this version
    </button>
  ),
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
    host: true,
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
    ["agents.get", { id: agent.id }],
  ]);
  expect(draftStore(key(chat.id)).get()).toMatchObject({
    team: [agent.id],
    text: "Propose these profile changes for the agent with ID leena. Ask me if anything is unclear.\n\nChange the job to dispatch coordinator.",
    files: [],
  });
  expect(draftStore(key("new")).get().text).toBe("A different draft");
  await click("Close fixture dialog");
  await click("Open profile chat");
  expect(call).toHaveBeenCalledTimes(4);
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
    call
      .mockResolvedValueOnce(saved)
      .mockReturnValueOnce(checking.promise)
      .mockResolvedValueOnce(chat)
      .mockResolvedValueOnce(saved);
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
  { required_ai: { provider_id: "another", model: "sample" } },
  { management: { mode: "off", revision: "revoked" } },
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
  for (const permission of ["owner", "host", "manage", "operation"] as const) {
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
  expect(call.mock.calls.map(([op]) => op)).toEqual([
    "agents.get",
    "agents.get",
    "conversations.create",
    "agents.get",
  ]);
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

it.each(["en", "hi"] as const)(
  "recovers a mixed request after a silent edit during chat creation in %s",
  async (language) => {
    const hindi = language === "hi";
    prefs.set((p) => ({ ...p, language }));
    const prompt = hindi
      ? "लीना का नाम लीना राय और पद प्रेषण प्रभारी करें। पैक करने से पहले स्टॉक जाँचें। पत्ते की तस्वीर लगाएँ। Studio पर ज़्यादा तर्क के साथ Pro चुनें, फिर East और West। सिर्फ़ खोजने दें और ज़रूरत पर ही बताएँ।"
      : "Rename Leena to Lina Roy, dispatch lead. Check stock before packing. Use a fern picture. Use Pro on Studio with high reasoning, then East and West. Search only and alert me only when needed.";
    const newer = { ...agent, copy_revision: "saved elsewhere", role: "Desk lead" };
    const nextChat = { ...chat, id: "new-review" };
    call
      .mockResolvedValueOnce(agent)
      .mockResolvedValueOnce(agent)
      .mockResolvedValueOnce(chat)
      .mockResolvedValueOnce(newer);
    await render();
    await click(hindi ? "प्रोफ़ाइल में बदलाव माँगें" : "Ask for profile changes");
    await write(prompt);
    await submit();
    expect(textarea().value).toBe(prompt);
    expect(draftStore(key(chat.id)).get().text).toBe("");
    call
      .mockResolvedValueOnce(newer)
      .mockResolvedValueOnce(newer)
      .mockResolvedValueOnce(nextChat)
      .mockResolvedValueOnce(newer);
    await click(hindi ? "प्रोफ़ाइल फिर से लोड करें" : "Reload profile");
    expect(textarea().value).toBe(prompt);
    expect(draftStore(key(nextChat.id)).get().text).toBe("");
    await submit();
    expect(draftStore(key(nextChat.id)).get().text).toContain(prompt);
    expect(call.mock.calls.every(([op]) => ["agents.get", "conversations.create"].includes(op))).toBe(true);
  },
);

it.each(["owner", "host", "workspace", "server"] as const)(
  "drops private text and aborts the final check across a change of %s",
  async (change) => {
    const pending = Promise.withResolvers<Agent>();
    await render();
    await click("Ask for profile changes");
    await write("A private draft.");
    call.mockResolvedValueOnce(agent).mockResolvedValueOnce(chat).mockReturnValueOnce(pending.promise);
    await submit();
    const previous = { ...session };
    if (change === "workspace") session.ws = "other";
    else if (change === "server") session.server = "other";
    else session[change] = false;
    await render();
    expect(call.mock.calls[3]?.[2].aborted).toBe(true);
    Object.assign(session, previous);
    await render();
    await act(async () => pending.resolve(agent));
    expect(draftStore(key(chat.id)).get().text).toBe("");
    await click("Ask for profile changes");
    expect(textarea().value).toBe("");
  },
);

it("cancels an in-flight draft without losing the option to start over", async () => {
  await render();
  await click("Ask for profile changes");
  await write("Discard these changes.");
  const pending = Promise.withResolvers<Agent>();
  call.mockReturnValueOnce(pending.promise);
  await submit();
  await click("Discard request");
  await act(async () => pending.resolve(agent));
  expect(call.mock.calls[1]?.[2].aborted).toBe(true);
  await click("Ask for profile changes");
  expect(textarea().value).toBe("");
  expect(call.mock.calls.every(([op]) => op === "agents.get")).toBe(true);
});

it("keeps a saved review and portrait controls reachable after limiting the agent's tools", async () => {
  await render();
  await click("Ask for profile changes");
  await write("Limit tools to search and change my picture.");
  await submit();
  await render({ ...agent, tools: ["fixture.find"], copy_revision: "saved" });
  expect(button("Generate a portrait")).toBeDefined();
  await click("Close fixture dialog");
  await click("Open profile chat");
  expect(button("Generate a portrait")).toBeDefined();
  expect(call).toHaveBeenCalledTimes(4);
});

it.each([{ agent_access: "view" }, { routine_run_id: "routine" }, { about: { kind: "task", id: "task" } }])(
  "does not store profile words in another kind of chat %j",
  async (change) => {
    await render();
    await click("Ask for profile changes");
    await write("A private request.");
    call.mockResolvedValueOnce(agent).mockResolvedValueOnce({ ...chat, ...change });
    await submit();
    expect(textarea().value).toBe("A private request.");
    expect(draftStore(key(chat.id)).get().text).toBe("");
  },
);

it("offers a way out of a closed profile chat without deleting its unsent draft", async () => {
  await render();
  await click("Ask for profile changes");
  await write("Rename the profile.");
  await submit();
  try {
    chat.state = "archived";
    await render();
    expect(button("Generate a portrait")).toBeUndefined();
    await click("Leave this profile chat");
    expect(button("Ask for profile changes")).toBeDefined();
    expect(draftStore(key(chat.id)).get().text).toContain("Rename the profile.");
  } finally {
    chat.state = "open";
  }
});

const selectedPicture = {
  id: "file-leaf",
  version: 7,
  sha256: "e".repeat(64),
  name: "leaf.webp",
  path: "Shop/leaf.webp",
  mime: "image/webp",
  size: 512 * 1024,
  workspace_id: agent.workspace_id,
  state: "live",
};

it.each([true, false])("binds only the selected picture to the unsent draft, changed=%s", async (changed) => {
  await render();
  await click("Ask for profile changes");
  await click("Choose a workspace picture");
  await click("Attach this version");
  expect(host.textContent).toContain("leaf.webp");
  call
    .mockResolvedValueOnce(agent)
    .mockResolvedValueOnce(changed ? { ...selectedPicture, version: 8 } : selectedPicture);
  await submit();
  const draft = draftStore(key(chat.id)).get();
  if (changed) {
    expect(host.textContent).toContain("The picture changed or is unavailable.");
    expect(draft.files).toEqual([]);
    expect(call.mock.calls.some(([op]) => op === "conversations.create")).toBe(false);
  } else {
    expect(draft.text).toContain("Use the attached picture for this profile.");
    expect(draft.text).not.toContain(selectedPicture.path);
    expect(draft.files.map((item) => item.file)).toEqual([
      { id: selectedPicture.id, version: 7, sha256: selectedPicture.sha256 },
    ]);
  }
  expect(call.mock.calls.some(([op]) => op === "messages.send" || op === "content.generate")).toBe(false);
});
