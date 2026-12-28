import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { AgentStartedChats } from "@/features/agents/agent-started-chats";
import { said } from "@/i18n/said";
import { prefs } from "@/kit/prefs";

const hooks = vi.hoisted(() => ({
  owner: vi.fn(),
  has: vi.fn(),
  read: vi.fn(),
  save: vi.fn(),
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "ws_gallery" }),
  useHasAll: hooks.has,
  useOp: hooks.read,
  useAction: hooks.save,
}));
vi.mock("@/shell/role", async (load) => ({
  ...(await load<typeof import("@/shell/role")>()),
  useOwner: hooks.owner,
}));

const original = prefs.get();
const agent = { id: "ag_guide", workspace_id: "ws_gallery", state: "active" } as Agent;
const read = "agents.agent_started_chats";

beforeEach(() => {
  hooks.owner.mockReturnValue(true);
  hooks.has.mockReturnValue(true);
  hooks.save.mockReturnValue({});
});
afterEach(() => {
  vi.resetAllMocks();
  prefs.set(original);
});

it.each([
  [
    "en",
    "Agent-started chats",
    "Fresh chats by default on this server",
    "Fresh chats for this agent",
    "Server default · On",
  ],
  [
    "hi",
    "एजेंट की शुरू की हुई चैट",
    "इस सर्वर पर नई चैट की डिफ़ॉल्ट सेटिंग",
    "इस एजेंट के लिए नई चैट",
    "सर्वर की डिफ़ॉल्ट सेटिंग · चालू",
  ],
] as const)(
  "shows the server and agent choices in %s",
  (language, title, serverLabel, agentLabel, inherited) => {
    prefs.set({ ...original, language });
    hooks.read.mockReturnValue({ data: { agent_id: null, default_on: false, choice: "off", revision: "" } });
    const server = renderToStaticMarkup(<AgentStartedChats />);
    expect(hooks.has).toHaveBeenCalledWith([read, "agents.set_agent_started_chats"]);
    expect(hooks.read).toHaveBeenLastCalledWith(read, {}, { topics: ["settings"] });
    expect(server).toContain(title);
    expect(server).toContain(`aria-label="${serverLabel}"`);
    expect(server).not.toContain(inherited);
    expect(server).toContain('aria-checked="true"');

    hooks.read.mockReturnValue({
      data: { agent_id: agent.id, default_on: true, choice: "default", revision: "server/" },
    });
    const personal = renderToStaticMarkup(<AgentStartedChats agent={agent} />);
    expect(hooks.read).toHaveBeenLastCalledWith(read, { agent_id: agent.id }, { topics: ["settings"] });
    expect(personal).toContain(`aria-label="${agentLabel}"`);
    expect(personal).toContain(inherited);
  },
);

it("does not query a restricted, unsupported, archived, or other-workspace choice", () => {
  hooks.owner.mockReturnValue(false);
  expect(renderToStaticMarkup(<AgentStartedChats />)).toBe("");
  hooks.owner.mockReturnValue(true);
  hooks.has.mockReturnValue(false);
  expect(renderToStaticMarkup(<AgentStartedChats />)).toBe("");
  hooks.has.mockReturnValue(true);
  expect(renderToStaticMarkup(<AgentStartedChats agent={{ ...agent, state: "archived" }} />)).toBe("");
  expect(renderToStaticMarkup(<AgentStartedChats agent={{ ...agent, workspace_id: "ws_other" }} />)).toBe("");
  expect(hooks.read).not.toHaveBeenCalled();
});

it("translates a stale setting error", () => {
  prefs.set({ ...original, language: "hi" });
  expect(said("The fresh chat setting changed. Reload it before saving.")).toBe(
    "नई चैट की सेटिंग बदल गई है। सहेजने से पहले उसे फिर से लोड करें।",
  );
});
