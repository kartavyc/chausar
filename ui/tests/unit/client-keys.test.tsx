import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Agent } from "@/contracts";
import { ScriptChoice } from "@/features/agents/script-choice";
import { ScriptAccess } from "@/features/agents/script-access";
import { ClientKeys } from "@/features/settings/client-keys";
import { type ClientKeySettingsOutput, clientKeyLimits } from "@/features/settings/client-keys-limits";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, type Element } from "./fake-dom";

type MockActionOpts = { quiet?: boolean; onSuccess?: (out: unknown, input: unknown) => void };

const fixture = vi.hoisted(() => ({
  workspace: { id: "ws-print", name: "Fictional print workshop" },
  server: { id: "local", url: "http://127.0.0.1:4680", token: "host-token" },
  online: true,
  hostOwner: true,
  operations: new Set<string>(),
  access: {
    data: {} as Record<string, unknown>,
    isFetching: false,
    refetch: vi.fn(),
  },
  agents: [] as Agent[],
  settings: {
    data: undefined as ClientKeySettingsOutput | undefined,
    error: undefined as { code?: string; message: string; recovery?: string } | undefined,
    isFetching: false,
    refetch: vi.fn(),
  },
  call: vi.fn(),
  revokeMutate: vi.fn(),
  revokeError: undefined as { code?: string; message: string; recovery?: string } | undefined,
  revokeReset: vi.fn(),
  nameChange: (_event: { target: { value: string } }) => {},
  selectChange: new Map<string, (value: string) => void>(),
  checkboxChange: new Map<string, (checked: boolean) => void>(),
}));

vi.mock("@/engine", () => ({
  asError: (error: unknown) => error,
  useCurrentServer: () => fixture.server,
  useWorkspace: () => fixture.workspace,
  useStatus: () => ({ state: fixture.online ? "online" : "connecting" }),
  useHas: (op: string) => fixture.operations.has(op),
  useHasAll: (ops: readonly string[]) => ops.every((op) => fixture.operations.has(op)),
  useOperations: () => ({ data: fixture.operations }),
  useCall: () => fixture.call,
  useOp: (op: string, _input?: unknown, options?: { enabled?: boolean }) => {
    if (options?.enabled === false) return { data: undefined, refetch: vi.fn() };
    if (op === "workspaces.list") return { data: [fixture.workspace], refetch: vi.fn() };
    if (op === "agents.list") return { data: fixture.agents, refetch: vi.fn() };
    if (op === "people.me")
      return { data: { role: "owner", host_owner: fixture.hostOwner }, refetch: vi.fn() };
    if (op === "agents.script_access") return fixture.access;
    if (op === "devices.client_key_settings") return fixture.settings;
    return { data: undefined, refetch: vi.fn() };
  },
  useAction: (op: string, opts?: MockActionOpts) => ({
    isPending: false,
    error: op.endsWith("_revoke") ? fixture.revokeError : undefined,
    reset: fixture.revokeReset,
    mutate: (input: unknown) => {
      const outcome = fixture.revokeMutate(op, input);
      if (outcome !== false) opts?.onSuccess?.({ ok: true }, input);
    },
  }),
}));

vi.mock("@/features/settings/target", () => ({
  SettingTarget: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}));

vi.mock("@/features/settings/mcp-task-callbacks", () => ({
  McpTaskCallbacks: () => null,
  useMcpCallbackAccess: () => false,
}));

vi.mock("@/shell/router", () => ({
  Link: ({ to, children }: { to: string; children: ReactNode }) => <a href={to}>{children}</a>,
}));

vi.mock("@/kit", () => ({
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  Button: ({
    children,
    disabled,
    busy,
    onClick,
  }: {
    children: ReactNode;
    disabled?: boolean;
    busy?: boolean;
    onClick?: () => void;
  }) => (
    <button disabled={disabled || busy} onClick={onClick}>
      {children}
    </button>
  ),
  Checkbox: ({
    label,
    checked,
    disabled,
    onChange,
  }: {
    label: string;
    checked: boolean;
    disabled?: boolean;
    onChange: (checked: boolean) => void;
  }) => {
    fixture.checkboxChange.set(label, onChange);
    return (
      <label>
        <input type="checkbox" checked={checked} disabled={disabled} readOnly />
        {label}
      </label>
    );
  },
  CopyButton: ({ label }: { text: string; label: string }) => <button>{label}</button>,
  Dialog: ({
    title,
    about,
    children,
    actions,
  }: {
    title: string;
    about?: ReactNode;
    children?: ReactNode;
    actions?: ReactNode;
  }) => (
    <section role="dialog" aria-label={title}>
      <h2>{title}</h2>
      {about && <p>{about}</p>}
      {children}
      {actions}
    </section>
  ),
  ErrorNote: ({
    error,
    onRetry,
  }: {
    error: { message: string; recovery?: string };
    onRetry?: () => void;
  }) => (
    <div role="alert">
      <p>{error.message}</p>
      {error.recovery && <p>{error.recovery}</p>}
      {onRetry && <button onClick={onRetry}>Try again</button>}
    </div>
  ),
  Facts: ({ rows }: { rows: [string, ReactNode][] }) => (
    <dl>
      {rows
        .filter(([, value]) => value !== null && value !== undefined && value !== "" && value !== false)
        .map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
    </dl>
  ),
  Field: ({
    label,
    hint,
    error,
    children,
  }: {
    label: string;
    hint?: string;
    error?: string;
    children: ReactNode;
  }) => (
    <div data-field={label}>
      <span>{label}</span>
      {children}
      {hint && <p>{hint}</p>}
      {error && <p>{error}</p>}
    </div>
  ),
  Input: ({
    value,
    onChange,
  }: {
    value: string;
    readOnly?: boolean;
    onChange?: typeof fixture.nameChange;
  }) => {
    if (onChange) fixture.nameChange = onChange;
    return <input defaultValue={value} data-value={value} />;
  },
  List: ({ children }: { children: ReactNode }) => <ul>{children}</ul>,
  Waiting: () => <span>Loading</span>,
  Load: ({
    query,
    children,
  }: {
    query: { data?: ClientKeySettingsOutput; error?: { message: string }; refetch: () => void };
    children: (data: ClientKeySettingsOutput) => ReactNode;
  }) => {
    if (query.data === undefined) {
      if (query.error) return <p role="alert">{query.error.message}</p>;
      return <p>Loading</p>;
    }
    return <>{children(query.data)}</>;
  },
  Section: ({ title, children }: { title: string; children: ReactNode }) => (
    <section aria-label={title}>
      <h3>{title}</h3>
      {children}
    </section>
  ),
  Select: ({
    value,
    onChange,
    options,
  }: {
    value?: string;
    onChange: (value: string) => void;
    options: { value: string; label: string }[];
  }) => {
    const key = options.map((option) => option.value).join(",");
    fixture.selectChange.set(key, onChange);
    return <span data-select={value ?? ""}>{options.map((option) => option.label).join(", ")}</span>;
  },
  Time: ({ at }: { at: number }) => <time>{at}</time>,
  toast: vi.fn(),
}));

const sana: Agent = {
  id: "agt_sana",
  name: "Sana",
  workspace_id: "ws-print",
  lead: false,
  pinned: false,
  hidden: false,
  position: 0,
  state: "active",
  origin: "owner",
  activity: "idle",
  unread: 0,
  created_at: 100,
  updated_at: 100,
};

function makeSettings(overrides: Partial<ClientKeySettingsOutput> = {}): ClientKeySettingsOutput {
  return {
    requests_per_hour: 60,
    requests_per_minute: 60,
    key_limit: 50,
    keys_in_use: 2,
    mcp: { endpoint: "http://127.0.0.1:4680/mcp/client", keys: [] },
    model: { endpoint: "http://127.0.0.1:4680/v1", keys: [] },
    readers: [{ id: "dev_member_1", name: "Fictional member laptop", chat_agents: ["agt_sana"] }],
    ...overrides,
  };
}

let root: Root;
let host: Element;
const languageBefore = prefs.get().language;

const renderClientKeys = () => act(async () => root.render(<ClientKeys />));
const renderScriptAccess = (agent: Agent = sana) =>
  act(async () => root.render(<ScriptAccess agent={agent} />));
const buttonsNamed = (label: string) =>
  host.find((element) => element.tagName === "BUTTON" && element.textContent === label);
const isDisabled = (element: Element | undefined) => element?.getAttribute("disabled") === "";

async function clickButton(label: string, index = 0) {
  const target = buttonsNamed(label)[index];
  if (!target) throw new Error(`Missing button ${label} at ${index}`);
  await act(async () => void dispatch(host, target, "click"));
}

beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), {
      document,
      HTMLIFrameElement: class {},
      __CHAUSAR__: { url: fixture.server.url, token: fixture.server.token, platform: "desktop" },
    }),
  );
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as never);

  fixture.online = true;
  fixture.hostOwner = true;
  fixture.operations = new Set([
    "devices.client_key_settings",
    "devices.set_client_request_limit",
    "devices.mcp_key_issue",
    "devices.mcp_key_revoke",
    "devices.model_key_issue",
    "devices.model_key_revoke",
  ]);
  fixture.agents = [sana];
  fixture.settings = {
    data: makeSettings(),
    error: undefined,
    isFetching: false,
    refetch: vi.fn(),
  };
  fixture.access = { data: {}, isFetching: false, refetch: vi.fn() };
  fixture.call.mockReset();
  fixture.revokeMutate.mockReset();
  fixture.revokeError = undefined;
  fixture.revokeReset.mockReset();
  fixture.selectChange.clear();
  fixture.checkboxChange.clear();
  prefs.set({ ...prefs.get(), language: "en" });
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set({ ...prefs.get(), language: languageBefore });
  vi.unstubAllGlobals();
});

describe("clientKeyLimits", () => {
  it("reads optional server numbers without fabricating defaults for older or partial responses", () => {
    const older = makeSettings({
      requests_per_minute: undefined,
      key_limit: undefined,
      keys_in_use: undefined,
    });
    expect(clientKeyLimits(older)).toEqual({ requestsPerMinute: undefined, capacity: undefined });

    const partialLimitOnly = makeSettings({ key_limit: 50, keys_in_use: undefined });
    expect(clientKeyLimits(partialLimitOnly)).toEqual({ requestsPerMinute: 60, capacity: undefined });

    const partialCountOnly = makeSettings({ key_limit: undefined, keys_in_use: 12 });
    expect(clientKeyLimits(partialCountOnly)).toEqual({ requestsPerMinute: 60, capacity: undefined });

    const invalid = makeSettings({ requests_per_minute: 0, key_limit: 0, keys_in_use: -1 });
    expect(clientKeyLimits(invalid)).toEqual({ requestsPerMinute: undefined, capacity: undefined });

    expect(clientKeyLimits(makeSettings({ requests_per_minute: 60, key_limit: 50, keys_in_use: 0 }))).toEqual(
      {
        requestsPerMinute: 60,
        capacity: { inUse: 0, limit: 50, atLimit: false },
      },
    );
    expect(
      clientKeyLimits(makeSettings({ requests_per_minute: 60, key_limit: 50, keys_in_use: 50 })),
    ).toEqual({
      requestsPerMinute: 60,
      capacity: { inUse: 50, limit: 50, atLimit: true },
    });
  });
});

describe("ClientKeys", () => {
  it("shows scope, account capacity and per-key minute limit in English and Hindi, and omits them on older servers", async () => {
    fixture.settings.data = makeSettings({ keys_in_use: 7, key_limit: 50, requests_per_minute: 60 });
    await renderClientKeys();
    expect(host.textContent).toContain("Client keys for Fictional print workshop");
    expect(host.textContent).toContain("Client keys in use");
    expect(host.textContent).toContain("7 of 50 across all workspaces");
    expect(host.textContent).toContain("Requests a minute per key");
    expect(host.textContent).toContain("60 requests a minute");
    expect(host.textContent).toContain(
      "Counts unrevoked MCP and model API keys across all workspaces on this computer, including keys whose member access ended until revoked.",
    );
    expect(host.textContent).toContain(
      "Each key has its own per-minute limit across all requests, including reads.",
    );
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(false);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(false);

    prefs.set({ ...prefs.get(), language: "hi" });
    await renderClientKeys();
    expect(host.textContent).toContain("इस्तेमाल में क्लाइंट कुंजियाँ");
    expect(host.textContent).toContain("सभी कार्यस्थलों में 50 में से 7");
    expect(host.textContent).toContain("हर कुंजी के लिए प्रति मिनट अनुरोध");
    expect(host.textContent).toContain("प्रति मिनट 60 अनुरोध");

    prefs.set({ ...prefs.get(), language: "en" });
    fixture.settings.data = makeSettings({
      requests_per_minute: undefined,
      key_limit: undefined,
      keys_in_use: undefined,
    });
    await renderClientKeys();
    expect(host.textContent).not.toContain("Client keys in use");
    expect(host.textContent).not.toContain("Requests a minute per key");
    expect(host.textContent).not.toContain("of 50");
    expect(host.textContent).not.toContain("60 requests a minute");
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(false);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(false);
  });

  it("blocks issuance at cap in both MCP and model API sections and refreshes after revoking a stale key", async () => {
    const staleMcpKey = {
      id: "mkey_stale_1",
      name: "Former member MCP client",
      device_id: "dev_former",
      device_name: "Former member laptop",
      workspace_id: "ws-print",
      bot_ids: ["agt_sana"],
      created_at: 1000,
      revoked_at: null,
      reader_grant_active: false,
      callback_enabled: false,
    };
    fixture.settings.data = makeSettings({
      keys_in_use: 50,
      key_limit: 50,
      mcp: { endpoint: "http://127.0.0.1:4680/mcp/client", keys: [staleMcpKey] },
      model: { endpoint: "http://127.0.0.1:4680/v1", keys: [] },
    });
    await renderClientKeys();
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(true);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(true);
    expect(host.textContent).toContain("Client key limit reached (50 of 50).");
    expect(host.textContent).toContain("Member access ended");
    expect(host.textContent).toContain("Still counts toward the client key limit until revoked.");
    expect(isDisabled(buttonsNamed("Revoke key")[0])).toBe(false);

    prefs.set({ ...prefs.get(), language: "hi" });
    await renderClientKeys();
    expect(host.textContent).toContain("क्लाइंट कुंजियों की सीमा पूरी हो गई है (50 में से 50)।");
    expect(host.textContent).toContain("रद्द किए जाने तक यह क्लाइंट कुंजियों की सीमा में गिनी जाती है।");

    prefs.set({ ...prefs.get(), language: "en" });
    await renderClientKeys();
    await clickButton("Revoke key");
    expect(host.textContent).toContain("Revoke Former member MCP client?");
    expect(host.textContent).toContain(
      "Member access already ended. Revoking this key frees a place in your client key limit.",
    );
    await clickButton("Revoke key", 1);
    expect(fixture.revokeMutate).toHaveBeenCalledExactlyOnceWith("devices.mcp_key_revoke", {
      id: "mkey_stale_1",
      workspace_id: "ws-print",
    });
    expect(fixture.settings.refetch).toHaveBeenCalledOnce();

    fixture.settings.data = makeSettings({
      keys_in_use: 49,
      key_limit: 50,
      mcp: {
        endpoint: "http://127.0.0.1:4680/mcp/client",
        keys: [{ ...staleMcpKey, revoked_at: 2000 }],
      },
    });
    await renderClientKeys();
    expect(host.textContent).toContain("49 of 50 across all workspaces");
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(false);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(false);
  });

  it("refreshes after issuing the last allowed key without losing the one-time secret", async () => {
    const secret = "cmk_fictional_one_time_secret_token_value";
    fixture.call.mockResolvedValue({ id: "mkey_50", key: secret });
    fixture.settings.data = makeSettings({ keys_in_use: 49, key_limit: 50 });
    await renderClientKeys();

    await clickButton("Create model API key");
    await act(async () => fixture.nameChange({ target: { value: "Fictional CLI client" } }));
    await act(async () => fixture.selectChange.get("dev_member_1")?.("dev_member_1"));
    await act(async () => fixture.checkboxChange.get("Sana")?.(true));
    await clickButton("Create key");

    expect(fixture.call).toHaveBeenCalledExactlyOnceWith(
      "devices.model_key_issue",
      {
        name: "Fictional CLI client",
        device_id: "dev_member_1",
        workspace_id: "ws-print",
        bot_ids: ["agt_sana"],
      },
      expect.any(AbortSignal),
    );
    expect(fixture.settings.refetch).toHaveBeenCalledOnce();

    const readSecretInput = () =>
      host.find((element) => element.tagName === "INPUT" && element.getAttribute("data-value") === secret);
    expect(readSecretInput()).toHaveLength(1);

    // Refreshing into fetching, at-cap, or transient error state must keep the one-time secret visible.
    fixture.settings.isFetching = true;
    await renderClientKeys();
    expect(readSecretInput()).toHaveLength(1);

    fixture.settings.isFetching = false;
    fixture.settings.data = makeSettings({
      keys_in_use: 50,
      key_limit: 50,
      model: {
        endpoint: "http://127.0.0.1:4680/v1",
        keys: [
          {
            id: "mkey_50",
            name: "Fictional CLI client",
            device_id: "dev_member_1",
            device_name: "Fictional member laptop",
            workspace_id: "ws-print",
            bot_ids: ["agt_sana"],
            created_at: 3000,
            revoked_at: null,
            reader_grant_active: true,
            callback_enabled: false,
          },
        ],
      },
    });
    await renderClientKeys();
    expect(readSecretInput()).toHaveLength(1);
    expect(host.textContent).toContain("50 of 50 across all workspaces");

    fixture.settings.error = { message: "Temporary refresh issue" };
    await renderClientKeys();
    expect(readSecretInput()).toHaveLength(1);

    fixture.settings.error = undefined;
    await renderClientKeys();
    await clickButton("Done");
    expect(readSecretInput()).toHaveLength(0);
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(true);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(true);
  });

  it("blocks submit if the cap is reached while the create dialog is open and refreshes on conflict", async () => {
    fixture.settings.data = makeSettings({ keys_in_use: 49, key_limit: 50 });
    await renderClientKeys();
    await clickButton("Create MCP key");
    await act(async () => fixture.nameChange({ target: { value: "Late MCP client" } }));
    await act(async () => fixture.selectChange.get("dev_member_1")?.("dev_member_1"));
    await act(async () => fixture.checkboxChange.get("Sana")?.(true));
    expect(isDisabled(buttonsNamed("Create key")[0])).toBe(false);

    fixture.settings.data = makeSettings({ keys_in_use: 50, key_limit: 50 });
    await renderClientKeys();
    expect(isDisabled(buttonsNamed("Create key")[0])).toBe(true);
    expect(host.textContent).toContain("Client key limit reached (50 of 50).");

    fixture.settings.data = makeSettings({ keys_in_use: 49, key_limit: 50 });
    await renderClientKeys();
    fixture.call.mockRejectedValue({
      code: "conflict",
      message: "You have reached the limit for client keys.",
      recovery: "Revoke a client key you no longer use, then create another.",
    });
    await clickButton("Create key");
    expect(fixture.settings.refetch).toHaveBeenCalledOnce();
    expect(host.textContent).toContain("You have reached the limit for client keys.");
  });
});

describe("ScriptAccess", () => {
  it("shows capacity and blocks issuance at cap in agent settings, refreshes on stale revoke, and preserves secrets", async () => {
    const staleAgentKey = {
      id: "mkey_agent_stale",
      name: "Old Sana script",
      device_id: "dev_former",
      device_name: "Former member laptop",
      workspace_id: "ws-print",
      bot_ids: ["agt_sana"],
      created_at: 500,
      revoked_at: null,
      reader_grant_active: false,
      callback_enabled: false,
    };
    fixture.settings.data = makeSettings({
      keys_in_use: 50,
      key_limit: 50,
      requests_per_minute: 60,
      model: { endpoint: "http://127.0.0.1:4680/v1", keys: [staleAgentKey] },
    });
    await renderScriptAccess();
    expect(host.textContent).toContain("50 of 50 across all workspaces");
    expect(host.textContent).toContain("60 requests a minute");
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(true);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(true);

    // Revoke stale single-agent key and refresh into available capacity.
    await clickButton("Revoke key");
    await clickButton("Revoke key", 1);
    expect(fixture.revokeMutate).toHaveBeenCalledExactlyOnceWith("devices.model_key_revoke", {
      id: "mkey_agent_stale",
      workspace_id: "ws-print",
    });
    expect(fixture.settings.refetch).toHaveBeenCalledOnce();

    fixture.settings.data = makeSettings({
      keys_in_use: 49,
      key_limit: 50,
      requests_per_minute: 60,
      model: {
        endpoint: "http://127.0.0.1:4680/v1",
        keys: [{ ...staleAgentKey, revoked_at: 900 }],
      },
    });
    await renderScriptAccess();
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(false);

    // Issue the 50th key from agent settings and ensure a refresh error does not unmount the one-time secret.
    const mcpSecret = "cmcp_fictional_agent_one_time_secret";
    fixture.call.mockResolvedValue({ id: "mkey_agent_50", key: mcpSecret });
    await clickButton("Create MCP key");
    await act(async () => fixture.nameChange({ target: { value: "Sana MCP script" } }));
    await act(async () => fixture.selectChange.get("dev_member_1")?.("dev_member_1"));
    await clickButton("Create key");
    expect(fixture.settings.refetch).toHaveBeenCalledTimes(2);

    fixture.settings.data = makeSettings({ keys_in_use: 50, key_limit: 50, requests_per_minute: 60 });
    fixture.settings.error = { message: "Refresh failed" };
    await renderScriptAccess();
    expect(
      host.find((element) => element.tagName === "INPUT" && element.getAttribute("data-value") === mcpSecret),
    ).toHaveLength(1);
    expect(host.textContent).toContain("Refresh failed");
    await clickButton("Done");
    expect(
      host.find((element) => element.tagName === "INPUT" && element.getAttribute("data-value") === mcpSecret),
    ).toHaveLength(0);

    // Older server without capacity or per-minute fields omits those rows without blocking creation.
    fixture.hostOwner = true;
    fixture.settings.error = undefined;
    fixture.settings.data = makeSettings({
      requests_per_minute: undefined,
      key_limit: undefined,
      keys_in_use: undefined,
    });
    await renderScriptAccess();
    expect(host.textContent).not.toContain("Client keys in use");
    expect(host.textContent).not.toContain("Requests a minute per key");
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(false);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(false);

    // Non-host owner never sees management controls.
    fixture.hostOwner = false;
    await renderScriptAccess();
    expect(host.textContent).toContain(
      "Manage client keys in Settings on the computer hosting this workspace.",
    );
    expect(buttonsNamed("Create MCP key")).toHaveLength(0);
    expect(buttonsNamed("Create model API key")).toHaveLength(0);
  });
});

describe("local script access", () => {
  it.each([
    [
      "en",
      "Local scripts by default on this server",
      "Local scripts for this agent",
      "Server default · Off",
      "Local scripts are off",
    ],
    [
      "hi",
      "इस सर्वर पर स्थानीय स्क्रिप्ट की डिफ़ॉल्ट सेटिंग",
      "इस एजेंट के लिए स्थानीय स्क्रिप्ट",
      "सर्वर की डिफ़ॉल्ट सेटिंग · बंद",
      "स्थानीय स्क्रिप्ट बंद हैं",
    ],
  ] as const)(
    "shows the inherited choice and sends only the reviewed change in %s",
    async (language, server, agent, inherited, off) => {
      prefs.set({ ...prefs.get(), language });
      fixture.operations.add("agents.script_access");
      fixture.operations.add("agents.set_script_access");
      const previous = {
        agent_id: null,
        choice: "on",
        effective_on: true,
        default_on: true,
        revision: "initial",
      };
      fixture.access.data = previous;
      await act(async () => root.render(<ScriptChoice />));
      expect(host.textContent).toContain(server);
      expect(fixture.selectChange.has("default,on,off")).toBe(false);
      fixture.selectChange.get("on,off")!("off");
      expect(fixture.revokeMutate).toHaveBeenCalledExactlyOnceWith("agents.set_script_access", {
        previous,
        choice: "off",
      });
      expect(fixture.access.refetch).toHaveBeenCalledOnce();

      const own = { ...previous, agent_id: sana.id, default_on: false, revision: "second" };
      fixture.access.data = own;
      await renderScriptAccess();
      expect(host.textContent).toContain(agent);
      expect(host.textContent).toContain(inherited);
      fixture.selectChange.get("default,on,off")!("default");
      expect(fixture.revokeMutate).toHaveBeenLastCalledWith("agents.set_script_access", {
        previous: own,
        choice: "default",
      });
      fixture.settings.data = makeSettings({ scripts_off: [sana.id] });
      fixture.access.data = { ...own, choice: "default", effective_on: false, revision: "third" };
      fixture.access.isFetching = true;
      await renderScriptAccess();
      expect(host.textContent).toContain(off);
      fixture.selectChange.get("default,on,off")!("on");
      expect(fixture.revokeMutate).toHaveBeenCalledTimes(2);
      expect(fixture.call).not.toHaveBeenCalled();
    },
  );

  it("keeps the host choice out of paired, offline, stale and older views", async () => {
    fixture.access.data = {
      agent_id: sana.id,
      choice: "default",
      effective_on: true,
      default_on: true,
      revision: "",
    };
    const hidden = async (agent: Agent) => {
      await renderScriptAccess(agent);
      expect(host.textContent).not.toContain("Local scripts for this agent");
    };
    await hidden(sana);
    fixture.operations.add("agents.script_access");
    fixture.operations.add("agents.set_script_access");
    fixture.hostOwner = false;
    await hidden(sana);
    fixture.hostOwner = true;
    fixture.online = false;
    await hidden(sana);
    fixture.online = true;
    await hidden({ ...sana, state: "archived" });
    await hidden({ ...sana, workspace_id: "ws_other" });
    await hidden({ ...sana, id: "agt_other" });
    expect(fixture.revokeMutate).not.toHaveBeenCalled();
  });

  it("blocks a stale key dialog without hiding revocation or silently reducing its scope", async () => {
    const peer = { ...sana, id: "agt_peer", name: "Priya" };
    fixture.agents.push(peer);
    const readers = [{ id: "dev_print", name: "Print reader", chat_agents: [sana.id, peer.id] }];
    fixture.settings.data = makeSettings({ readers });
    await renderClientKeys();
    await clickButton("Create MCP key");
    await act(async () => {
      fixture.nameChange({ target: { value: "Paper inventory" } });
      fixture.selectChange.get("dev_print")!("dev_print");
    });
    await act(async () => {
      fixture.checkboxChange.get(sana.name)!(true);
      fixture.checkboxChange.get(peer.name)!(true);
    });
    expect(isDisabled(buttonsNamed("Create key")[0])).toBe(false);
    fixture.settings.data = makeSettings({ readers, scripts_off: [sana.id] });
    await renderClientKeys();
    expect(isDisabled(buttonsNamed("Create key")[0])).toBe(true);
    expect(host.textContent).toContain("Agent access changed. Close this window and choose again.");
    expect(fixture.call).not.toHaveBeenCalled();

    const entry = {
      id: "mkey_paper",
      name: "Paper key",
      device_id: "dev_print",
      device_name: "Print reader",
      workspace_id: "ws-print",
      bot_ids: [sana.id],
      created_at: 101,
      revoked_at: null,
      reader_grant_active: true,
      callback_enabled: false,
    };
    fixture.settings.data = makeSettings({
      readers,
      scripts_off: [sana.id],
      mcp: { endpoint: "http://127.0.0.1:4680/mcp/client", keys: [entry] },
    });
    await renderScriptAccess();
    expect(host.textContent).toContain("Sana (scripts off)");
    expect(host.textContent).not.toContain("1 key has access");
    expect(isDisabled(buttonsNamed("Create MCP key")[0])).toBe(true);
    expect(isDisabled(buttonsNamed("Create model API key")[0])).toBe(true);
    expect(isDisabled(buttonsNamed("Revoke key")[0])).toBe(false);
  });
});
