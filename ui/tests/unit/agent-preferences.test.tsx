import { Tooltip } from "radix-ui";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Agent, Policy, Scope } from "@/contracts";
import { useVoiceChoice } from "@/features/chat/voice-choices";
import { AgentPreferences } from "@/features/agents/preferences";
import { emailPermission, emailRecipient } from "@/features/agents/agent-email-policy";
import AgentSettingsPanel from "@/features/agents/settings-panel";
import { prefs } from "@/kit/prefs";

const { operations, queries, request } = vi.hoisted(() => {
  const voices = {
    [JSON.stringify(["desk", "desk-a", "sana", true])]: "old-live-voice",
    [JSON.stringify(["desk", "desk-other", "sana", true])]: "cedar",
  };
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => (key === "chausar.voice.choices" ? JSON.stringify(voices) : null),
    setItem: vi.fn(),
  });
  return {
    operations: new Map<string, unknown>(),
    queries: new Map<string, { data?: unknown; error?: { message: string } }>(),
    request: vi.fn(),
  };
});

vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "desk", url: "http://127.0.0.1:12345", token: "test" }),
  useWorkspace: () => ({ id: "desk-a" }),
  useStatus: () => ({ state: "online" }),
  useHas: (op: string) => operations.has(op),
  useHasAll: (ops: string[]) => ops.every((op) => operations.has(op)),
  useOperations: () => ({ data: operations }),
  useAction: () => ({}),
  useOp: (op: string, input: unknown, options?: { enabled?: boolean }) => {
    if (options?.enabled !== false) request(op, input);
    return { ...queries.get(op), refetch: vi.fn() };
  },
}));

vi.mock("@/kit/time", async (original) => ({
  ...(await original<typeof import("@/kit/time")>()),
  useNow: () => 1500,
}));

vi.mock("@/features/browser/profile-label", () => ({
  useTabProfiles: () => ({
    query: queries.get("browser.profiles"),
    label: (id: string) => (id === "shared" ? "Shared" : "Warehouse profile"),
  }),
}));
vi.mock("@/features/agents/use-agents", () => ({
  useAgents: () => ({ byId: new Map([["sana", { name: "Sana" }]]) }),
}));
vi.mock("@/features/agents/agent", () => ({ AgentAbout: () => null }));

const sana: Agent = {
  id: "sana",
  name: "Sana",
  workspace_id: "desk-a",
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

function render(overrides: Partial<Agent> = {}) {
  return renderToStaticMarkup(<AgentPreferences agent={{ ...sana, ...overrides }} />);
}

function rule(title: string, scope: Scope): Policy {
  return {
    id: title,
    title,
    scope,
    workspace_id: "desk-a",
    rule: "ask",
    limits: {},
    enabled: true,
    origin: "owner",
    created_at: 0,
    updated_at: 0,
  };
}

const languageBefore = prefs.get().language;
beforeEach(() => {
  // Only the desktop's own computer has the client key Settings screen.
  vi.stubGlobal("window", {
    __CHAUSAR__: { url: "http://127.0.0.1:12345", token: "test", platform: "desktop" },
  });
  request.mockClear();
  operations.clear();
  for (const op of [
    "agents.get",
    "browser.profile_default",
    "browser.profile_default_set",
    "browser.profiles",
    "voice.live_status",
    "voice.live",
    "voice.live_frames",
    "voice.incoming_call_setting",
    "voice.configure_incoming_calls",
    "devices.client_key_settings",
    "inbox.send",
    "inbox.follow_up",
    "permissions.list",
    "permissions.remove",
    "approvals.list",
    "approvals.answer",
  ])
    operations.set(op, {});
  operations.set("agents.update", { input_schema: { properties: { expected_notify: {} } } });
  queries.clear();
  queries.set("browser.profiles", { data: [] });
  queries.set("browser.profile_default", { data: { choice: "shared", available: true } });
  queries.set("voice.live_status", { data: { connected: false, voices: ["marin", "cedar"] } });
  queries.set("voice.incoming_call_setting", { data: { enabled: false } });
  queries.set("people.me", { data: { role: "owner", host_owner: true } });
  queries.set("permissions.list", { data: [] });
});
afterEach(() => {
  prefs.set({ ...prefs.get(), language: languageBefore });
  vi.unstubAllGlobals();
});

it("shows Notifications alongside the other agent settings views in both languages", () => {
  queries.set("agents.get", { data: sana });
  const panel = () =>
    renderToStaticMarkup(
      <Tooltip.Provider>
        <AgentSettingsPanel id={sana.id} />
      </Tooltip.Provider>,
    );
  expect(panel()).toMatch(/role="radio"[^>]*value="notifications"[^>]*>Notifications<\/button>/);
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(panel()).toMatch(/role="radio"[^>]*value="notifications"[^>]*>सूचनाएँ<\/button>/);
  queries.set("people.me", { data: { role: "member" } });
  expect(panel()).not.toContain('value="notifications"');
});

it("shows the saved notification level and where approvals stay visible in English and Hindi", () => {
  queries.set("agents.get", { data: { ...sana, notify: "nothing" } });
  const en = render();
  expect(en).toContain('aria-label="When it may tell you"');
  expect(en).toMatch(/role="radio" aria-checked="true"[^>]*value="nothing"/);
  expect(en).toContain("This choice is saved on this agent’s profile in the workspace.");
  expect(en).toContain("Choose another level and save to turn them back on.");
  expect(en).toContain("Pending approvals stay in Home and Approvals at every level.");
  expect(en).toContain('href="/settings/this-device?show=notices"');

  prefs.set({ ...prefs.get(), language: "hi" });
  expect(render()).toContain("लंबित मंज़ूरियाँ हर स्तर पर होम और मंज़ूरियाँ में दिखती हैं।");
  expect(render()).toContain("यह विकल्प इस वर्कस्पेस में एजेंट की प्रोफ़ाइल में सहेजा जाता है।");
  queries.set("agents.get", { data: { ...sana, state: "archived" } });
  expect(render()).toContain("सूचना स्तर बदलने के लिए इस एजेंट को वापस लाएँ।");
  expect(render()).not.toContain("सूचना स्तर सहेजें");

  queries.set("people.me", { data: { role: "member", host_owner: false } });
  expect(render()).not.toContain('aria-label="यह आपको कब बताए"');
});

it("shows permission and host recovery without allowing a notification write", () => {
  queries.set("agents.get", { data: { ...sana, notify: "nothing" } });
  queries.set("people.me", { data: { role: "owner", agents: { sana: "view" } } });
  expect(render()).toContain("You need permission to manage this agent to change its notification level.");
  expect(render()).not.toContain("Save notification level");

  queries.set("people.me", { data: { role: "owner" } });
  operations.delete("agents.update");
  expect(render()).toContain(
    "Update Chausar on the computer hosting this workspace before saving this edit.",
  );
  expect(render()).not.toContain("Save notification level");
});

it("offers to reload a failed profile read without presenting the cached level as current", () => {
  queries.set("agents.get", { data: { ...sana, notify: "nothing" }, error: { message: "Read failed" } });
  const html = render();
  expect(html).toContain("Read failed");
  expect(html).toContain("Load saved choice");
  expect(html).not.toContain("Save notification level");
  expect(html).not.toMatch(/role="radio" aria-checked="true"[^>]*value="nothing"/);
});

it("reads the effective browser default instead of the old agent field and exposes revocation", () => {
  expect(render({ browser_profile: "ignored", tools: ["objects.query"] })).toContain(
    "Opening browser tabs is excluded from this agent’s tools.",
  );
  expect(request).toHaveBeenCalledWith("browser.profile_default", { agent: "sana" });
  queries.set("browser.profile_default", { data: { choice: "warehouse", available: false } });
  const removed = render({ browser_profile: "shared" });
  expect(removed).toContain("The saved profile is unavailable.");
  expect(removed).not.toContain("Warehouse profile");
  expect(removed).toContain('href="/settings/browser"');
  expect(render({ state: "archived" })).toContain("Restore this agent to change its browser profile.");
});

it("separates reply voices from the workspace switch and disables unconnected live audio", () => {
  const html = render();
  expect(html).toContain("Voice choices for this agent are saved on this device.");
  expect(html).toContain('OpenAI live reply voice</span><select class="');
  expect(html).toMatch(/OpenAI live reply voice<\/span><select[^>]* disabled=""/);
  expect(html).toContain("Workspace setting is off.");
  expect(html).toContain('href="/settings/workspace?show=incoming-agent-calls"');
  queries.set("voice.live_status", { data: { connected: true, voices: ["marin", "cedar"] } });
  expect(render()).not.toMatch(/OpenAI live reply voice<\/span><select[^>]* disabled=""/);
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(render()).toContain("इस एजेंट की आवाज़ के चुनाव इसी डिवाइस पर सहेजे जाते हैं।");
});

it("keeps an unavailable live choice visible and uses an available default during a live call", () => {
  queries.set("voice.live_status", { data: { connected: true, voices: ["marin", "cedar"] } });
  expect(render()).toContain("Saved voice unavailable");
  expect(render({ id: "lali" })).not.toContain("Saved voice unavailable");

  function PlaybackVoice({ available }: { available: string[] }) {
    return <>{useVoiceChoice().remote("sana", available)}</>;
  }
  expect(renderToStaticMarkup(<PlaybackVoice available={["cedar", "marin"]} />)).toBe("marin");
  expect(renderToStaticMarkup(<PlaybackVoice available={["cedar"]} />)).toBe("cedar");
});
it("counts only live keys for this agent and keeps key details on the hosting computer", () => {
  const currentKey = { revoked_at: null, reader_grant_active: true, bot_ids: ["sana"], device_id: "desk-1" };
  queries.set("devices.client_key_settings", {
    data: {
      readers: [
        { id: "desk-1", chat_agents: ["sana"] },
        { id: "desk-2", chat_agents: [] },
      ],
      model: { endpoint: null, keys: [currentKey] },
      mcp: {
        endpoint: "http://127.0.0.1:12345/mcp",
        keys: [
          currentKey,
          { ...currentKey, revoked_at: 1 },
          { ...currentKey, reader_grant_active: false },
          { ...currentKey, bot_ids: ["lali"] },
          { ...currentKey, device_id: "desk-2" },
        ],
      },
    },
  });
  const html = render();
  expect(html).toContain("1 key has access to this agent.");
  expect(html).toContain("Endpoint off");
  expect(html).toContain('href="/settings/client-keys"');
  expect(render({ state: "paused" })).not.toContain("1 key has access");
  queries.set("people.me", { data: { role: "owner", host_owner: false } });
  request.mockClear();
  expect(render()).not.toContain('href="/settings/client-keys"');
  expect(request.mock.calls.map(([op]) => op)).not.toContain("devices.client_key_settings");
});

it("shows email tool restrictions and applicable rules without making an approval decision", () => {
  const named = rule("Ask about the warehouse", {
    tools: ["inbox.*"],
    connectors: ["gmail"],
    agent_ids: ["sana"],
    recipients: ["stock@example.invalid"],
  });
  const shared = {
    ...rule("Workspace email rule", { effects: ["send"], connectors: ["mail"] }),
    limits: { expires_at: 1000 },
  };
  queries.set("permissions.list", {
    data: [
      named,
      shared,
      rule("Rule for a different agent", { agent_ids: ["lali"] }),
      rule("Rule for a workflow", { workflow_ids: ["daily"] }),
      rule("Rule for WhatsApp", { connectors: ["whatsapp"] }),
      rule("Rule for draft edits", { tools: ["inbox.draft"] }),
    ],
  });
  const html = render({ tools: ["inbox.se*"] });
  expect(html).toContain("Autonomy asks first.");
  expect(html).toContain("Excluded from this agent’s tools");
  expect(html).toContain("Ask about the warehouse");
  expect(html).toMatch(/Workspace email rule.*Expired/);
  expect(html).toContain("stock@example.invalid");
  expect(html).not.toMatch(/Rule for (a different agent|a workflow|WhatsApp|draft edits)/);
  expect(html).toContain('href="/agents/sana?tab=may&amp;show=tools"');
  expect(html).toContain('href="/approvals"');
  expect(html).toContain('href="/permissions"');
  queries.set("permissions.list", { data: [named], error: { message: "Permissions changed" } });
  const failed = render();
  expect(failed).toContain("Permissions changed");
  expect(failed).not.toContain("Ask about the warehouse");
});

it("builds a permission only for one exact email address on the selected service", () => {
  for (const invalid of [
    "",
    "@example.test",
    "*@example.test, x@example.test",
    "A <a@example.test>",
    "a@outlook",
    "a@x..test",
    "+a@example.test",
  ]) {
    expect(emailRecipient(invalid)).toBeUndefined();
  }
  const recipient = emailRecipient("  Proofs+Summer@Example.test  ");
  expect(recipient).toBe("proofs+summer@example.test");
  expect(emailPermission("sana", "outlook", recipient!)).toMatchObject({
    agent_email: true,
    policy: {
      rule: "allow",
      scope: {
        agent_ids: ["sana"],
        tools: ["inbox.send"],
        effects: ["send"],
        connectors: ["outlook"],
        recipients: [recipient],
      },
    },
  });
});

it("limits email control to supported engines, manageable agents and their own reviewed grants", () => {
  operations.set("permissions.save", { input_schema: { properties: { agent_email: {} } } });
  operations.set("permissions.remove", { input_schema: { properties: { agent_email_for: {} } } });
  const scoped = {
    ...rule("Print grant", { agent_ids: [sana.id], tools: ["inbox.send"] }),
    rule: "allow",
    origin: "owner:agent-email",
  };
  queries.set("permissions.list", { data: [scoped, rule("Shared rule", { tools: ["inbox.send"] })] });
  const html = render();
  expect(html).toContain("Allow email without asking");
  expect(html.match(/Remove email permission/g)).toHaveLength(1);
  expect(render({ tools: ["objects.query"] })).not.toContain("Allow email without asking");
  expect(render({ workspace_id: "other" })).not.toContain("Email sending");
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(render()).toContain("बिना पूछे ईमेल भेजने दें");
  expect(render()).toContain("ईमेल की अनुमति हटाएँ");
  queries.set("people.me", { data: { role: "owner", agents: { sana: "view" } } });
  expect(render()).not.toContain("बिना पूछे ईमेल भेजने दें");
  expect(render()).not.toContain("ईमेल की अनुमति हटाएँ");
});
