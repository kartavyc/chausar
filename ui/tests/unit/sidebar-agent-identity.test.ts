import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import type { MenuItem } from "@/kit";
import { prefs } from "@/kit/prefs";
import { sidebarAgentIdentityItems } from "@/shell/sidebar-agent-identity";

const toast = vi.hoisted(() => vi.fn());
vi.mock("@/kit", async (original) => ({ ...(await original<typeof import("@/kit")>()), toast }));

const agent: Agent = {
  id: "agt_proof",
  workspace_id: "ws_proof",
  name: "Ira",
  lead: false,
  pinned: false,
  hidden: false,
  position: 0,
  state: "active",
  activity: "idle",
  unread: 0,
  origin: "owner",
  created_at: 1,
  updated_at: 1,
};
type Scope = Parameters<typeof sidebarAgentIdentityItems>[1];
const owner: Scope = {
  workspace: agent.workspace_id,
  agents: new Map([[agent.id, agent]]),
  reader: { role: "owner" },
  supportsCopy: true,
};
const member: Scope = {
  ...owner,
  reader: { role: "member", device_id: "test_device", agents: { [agent.id]: "view" } },
};
const written = vi.fn<(value: string) => Promise<void>>();
const actions = (items: MenuItem[]) =>
  items.filter(
    (item): item is Extract<MenuItem, { label: string }> =>
      !!item && typeof item === "object" && "label" in item,
  );

beforeEach(() => {
  written.mockReset().mockResolvedValue(undefined);
  toast.mockClear();
  vi.stubGlobal("navigator", { clipboard: { writeText: written } });
});

afterEach(() => {
  vi.unstubAllGlobals();
  prefs.set((p) => ({ ...p, language: "en" }));
});

describe("sidebar agent copy actions", () => {
  it.each([
    ["en", "Make a copy", "Copy agent ID", "Agent ID copied"],
    ["hi", "प्रति बनाएँ", "एजेंट की आईडी कॉपी करें", "एजेंट की आईडी कॉपी हुई"],
  ] as const)(
    "offers both actions directly in %s and writes only the clicked ID",
    async (language, copy, id, notice) => {
      prefs.set((p) => ({ ...p, language }));
      const latest = { ...agent, name: "Ira Rao" };
      const review = vi.fn();
      const choices = actions(
        sidebarAgentIdentityItems(
          agent,
          owner,
          () => ({ ...owner, agents: new Map([[agent.id, latest]]) }),
          review,
        ),
      );
      expect(choices.map((choice) => choice.label)).toEqual([copy, id]);
      choices[0]?.onSelect?.();
      expect(review).toHaveBeenCalledExactlyOnceWith(latest);
      choices[1]?.onSelect?.();
      await Promise.resolve();
      expect(written).toHaveBeenCalledExactlyOnceWith(agent.id);
      expect(toast).toHaveBeenCalledExactlyOnceWith(notice);
    },
  );

  it("lets a member copy the ID of an agent they can view and requires engine support to duplicate", () => {
    const labels = (scope: Scope) =>
      actions(sidebarAgentIdentityItems(agent, scope, () => scope, vi.fn())).map((item) => item.label);
    expect(labels(member)).toEqual(["Copy agent ID"]);
    expect(labels({ ...owner, supportsCopy: false })).toEqual(["Copy agent ID"]);
    vi.stubGlobal("navigator", {});
    expect(labels(owner)).toEqual(["Make a copy"]);
  });

  it.each([
    ["workspace changed", { ...owner, workspace: "ws_elsewhere" }],
    ["workspace access revoked", { ...owner, reader: { ...owner.reader, workspaces: [] } }],
    ["agent access revoked", { ...member, reader: { ...member.reader, agents: {} } }],
    [
      "source archived",
      { ...owner, agents: new Map([[agent.id, { ...agent, state: "archived" as const }]]) },
    ],
    ["source hidden", { ...owner, agents: new Map([[agent.id, { ...agent, hidden: true }]]) }],
    ["sidebar unmounted", undefined],
  ] satisfies [string, Scope | undefined][])(
    "ignores callbacks from a menu left open when %s",
    (_, current) => {
      const review = vi.fn();
      const choices = actions(sidebarAgentIdentityItems(agent, owner, () => current, review));
      for (const choice of choices) choice.onSelect?.();
      expect(written).not.toHaveBeenCalled();
      expect(review).not.toHaveBeenCalled();
    },
  );

  it("checks copy permission again if the owner is downgraded while the menu is open", () => {
    const review = vi.fn();
    const [duplicate] = actions(sidebarAgentIdentityItems(agent, owner, () => member, review));
    duplicate?.onSelect?.();
    expect(review).not.toHaveBeenCalled();
  });

  it("reports a failed clipboard write in Hindi", async () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    written.mockRejectedValueOnce(new Error("Clipboard access denied"));
    const [id] = actions(sidebarAgentIdentityItems(agent, member, () => member, vi.fn()));
    id?.onSelect?.();
    await Promise.resolve();
    expect(toast).toHaveBeenCalledExactlyOnceWith("एजेंट की आईडी कॉपी नहीं हो सकी।");
  });
});
