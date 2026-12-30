import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SettingsNavigation, type SettingsPage } from "@/features/settings/settings-navigation";
import { useBrowserVaultAccess } from "@/features/settings/browser-vault-access";
import { settingsPages } from "@/features/settings/sections";
import { FindSetting } from "@/features/settings/find-setting";
import { SettingTarget, useSettingsAccess } from "@/features/settings/target";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { backdrop } from "@/kit/backdrop";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  owner: true as boolean | undefined,
  online: true,
  workspaceState: "active" as "active" | "archived",
  serverUrl: "http://127.0.0.1:4690",
  serverToken: "host-token",
  me: { role: "owner", device_id: null as string | null } as {
    role: string;
    device_id?: string | null;
    host_owner?: boolean;
  },
  teamPolicy: null as { team_id: string; allow_personal_integrations: boolean } | null,
  teamNaming: null as {
    can_manage: boolean;
    offer: { id: string; expires_at: number } | null;
    grant: { id: string } | null;
  } | null,
  clientKeys: { requests_per_hour: 120 as number | null } as { requests_per_hour?: number | null } | null,
  missing: new Set<string>(),
  denied: new Set<string>(),
  place: { path: "/settings", query: new URLSearchParams() },
  type: (() => {}) as (text: string) => void,
  go: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useOperations: () => ({ isPending: false, data: { has: (op: string) => !state.missing.has(op) } }),
  useCurrentServer: () => ({
    id: "local",
    name: "This computer",
    url: state.serverUrl,
    token: state.serverToken,
  }),
  useStatus: () => ({ state: state.online ? "online" : "offline" }),
  useWorkspace: () => ({ id: "ws-1", name: "Studio", state: state.workspaceState }),
  useOp: (op: string, _input?: unknown, opts?: { enabled?: boolean }) => {
    if (opts?.enabled === false) return { data: undefined, isPending: true };
    if (op === "people.me") return { data: state.me, isPending: false };
    if (op === "devices.team_integration_policy") return { data: state.teamPolicy, isPending: false };
    if (op === "team_names.status") return { data: state.teamNaming, isPending: false };
    if (op === "devices.client_key_settings") return { data: state.clientKeys, isPending: false };
    return { data: undefined, isPending: false };
  },
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => state.owner,
  useCan: () => (op: string) => !state.denied.has(op),
}));
vi.mock("@/shell/router", () => ({
  Link: ({ to, ...rest }: { to: string }) => <a href={to} {...rest} />,
  go: state.go,
  usePlace: () => state.place,
}));
vi.mock("@/kit", () => ({
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  useNow: () => Date.now(),
  SearchField: (p: { onChange: (v: string) => void }) => {
    state.type = p.onChange;
    return null;
  },
}));

const seen = vi.fn<(access: ReturnType<typeof useSettingsAccess>) => void>();
let root: Root;
let host: Element;
let doc: Document;
let win: Record<string, unknown>;

function Screen() {
  const access = useSettingsAccess();
  seen(access);
  const desktopHost = Boolean(
    (window.__CHAUSAR__ as { url?: string; token?: string } | undefined)?.url === state.serverUrl &&
    (window.__CHAUSAR__ as { url?: string; token?: string } | undefined)?.token === state.serverToken,
  );
  const parts = settingsPages({
    has: (op) => !state.missing.has(op),
    can: (op) => !state.denied.has(op),
    owner: state.owner,
    desktopHost,
    desktopApp: !!win.__CHAUSAR__,
    accountPasskeys: false,
    mayProvision: false,
    mayUseVault: useBrowserVaultAccess(),
    keepSetup: false,
  });
  return (
    <FindSetting parts={parts} rows={access.rows} places={access.places}>
      {null}
    </FindSetting>
  );
}

const results = () => host.find((e) => e.tagName === "BUTTON");
const labelOf = (button: Element) => {
  const span = button.firstChild as Element | null;
  const first = span?.firstChild as { textContent?: string } | null | undefined;
  return first?.textContent ?? button.textContent;
};
const search = async (text: string) => {
  await act(async () => state.type(text));
  return results().map((b) => b.textContent);
};
const open = async () => {
  const button = results()[0]!;
  await act(async () => void dispatch(host, button, "click", { button: 0 }));
};
const render = async () => {
  await act(async () => root.render(<Screen />));
};
const setPlatform = (platform: string) => {
  vi.stubGlobal("navigator", { platform });
};
const fullNativeInvoke = (overrides: Record<string, () => Promise<unknown>> = {}) =>
  vi.fn(async (name: string) => {
    if (name in overrides) return overrides[name]!();
    if (name === "desktop_update") return { current: "1.0.0", enabled: true };
    if (name === "activity_strip") return false;
    if (name === "keep_awake") return { mode: "off", supply: "plugged", active: false, unsaved: false };
    if (name === "desktop_page_manage") return true;
    if (name === "screen_shortcut") return { combo: "mod+alt+shift+s", enabled: true };
    throw new Error("unsupported");
  });

beforeEach(async () => {
  doc = new Document();
  const listeners = new Map<string, Set<EventListener>>();
  win = {
    document: doc,
    location: { pathname: "/settings", search: "" },
    // React asks whether the focused element is a frame.
    HTMLIFrameElement: class {},
    addEventListener(type: string, fn: EventListener) {
      const set = listeners.get(type) ?? new Set();
      set.add(fn);
      listeners.set(type, set);
    },
    removeEventListener(type: string, fn: EventListener) {
      listeners.get(type)?.delete(fn);
    },
    dispatchEvent(event: Event) {
      for (const fn of listeners.get(event.type) ?? []) fn(event);
      return true;
    },
  };
  doc.defaultView = win;
  vi.stubGlobal("window", win);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  setPlatform("Linux x86_64");
  state.owner = true;
  state.online = true;
  state.workspaceState = "active";
  state.serverUrl = "http://127.0.0.1:4690";
  state.serverToken = "host-token";
  state.me = { role: "owner", device_id: null };
  state.teamPolicy = null;
  state.teamNaming = null;
  state.clientKeys = { requests_per_hour: 120 };
  state.place = { path: "/settings", query: new URLSearchParams() };
  state.missing.clear();
  state.denied.clear();
  state.go.mockClear();
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  await render();
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set({ ...prefs.get(), language: "en" });
  backdrop.set({ status: "unsupported" });
  vi.unstubAllGlobals();
});

/** Each server panel someone may look for, the words they might use, and where it opens. */
const panels = [
  ["general", "Workspace name", "/settings/workspace?show=workspace-name"],
  ["invoice", "Your business", "/settings/workspace?show=business-details"],
  ["links", "Trusted chat sites", "/settings/privacy?show=trusted-chat-sites"],
  ["erasure cleanup", "Past candidate erasures", "/settings/privacy?show=past-erasures"],
  ["diagnostics", "Diagnostics", "/settings/privacy?show=diagnostics"],
  ["reviewer", "Automatic approval review", "/settings/ai?show=approval-review"],
  ["compaction", "Automatic summaries", "/settings/ai?show=chat-summaries"],
  ["members", "Paired with this Chausar", "/settings/devices?show=paired-devices"],
  ["roles", "Custom roles", "/settings/devices?show=custom-roles"],
  ["audit", "Access history", "/settings/devices?show=access-history"],
  ["two people", "A team of two", "/settings/devices?show=team-setup"],
  ["SCIM", "Company directories", "/settings/devices?show=company-directories"],
  ["managed hosting", "Managed server", "/settings/servers?show=managed-server"],
  ["disk", "Server storage", "/settings/servers?show=server-storage"],
  ["labs", "Background reviews", "/settings/servers?show=experiments"],
  ["restore", "Backups", "/settings/data?show=backups"],
  ["transfer export", "Take one workspace with you", "/settings/data?show=export-workspace"],
  ["transfer import", "Bring in a workspace", "/settings/data?show=import-workspace"],
  ["billing", "Plans and credits", "/settings/billing"],
  ["google calendar", "Private meeting reminders", "/settings/calendar-reminders"],
  ["integration count", "Integration inventory", "/settings/integration-inventory"],
  ["team policy", "Team integration settings", "/settings/team-integration-policy"],
  ["personality", "Shared instructions and style", "/agents"],
  ["defaults", "Defaults for new agents", "/agents"],
  ["approval mode", "Permissions", "/permissions"],
  ["memory facts", "What your agents know", "/agents/known"],
  ["vault", "Connections", "/connections"],
  ["publish", "Websites", "/websites"],
  ["cookies", "Browser profiles", "/settings/browser"],
] as const;

describe.each(["en", "hi"] as const)("server settings search in %s", (language) => {
  beforeEach(async () => {
    prefs.set({ ...prefs.get(), language });
    await render();
  });

  it("finds the extra servers only for the local desktop owner", async () => {
    const label = t("Extra local servers");
    const query = language === "hi" ? "लोकल सर्वर" : "local servers";
    win.__CHAUSAR__ = { platform: "desktop", url: state.serverUrl, token: state.serverToken };
    win.__TAURI__ = { core: { invoke: fullNativeInvoke() } };
    state.me = { role: "owner", host_owner: true };
    await render();
    expect((await search(query))[0]).toContain(label);
    await open();
    expect(state.go.mock.lastCall?.[0]).toBe("/settings/this-device?show=local-engines");
    state.serverToken = "paired";
    await render();
    expect((await search(query)).join(" ")).not.toContain(label);
  });

  it("takes only the online host owner to the local script default", async () => {
    const label = t("Local scripts by default on this server");
    const query = language === "hi" ? "स्थानीय स्क्रिप्ट" : "local scripts";
    state.me = { role: "owner", host_owner: true };
    await render();
    expect((await search(query))[0]).toContain(label);
    await open();
    expect(state.go.mock.lastCall?.[0]).toBe("/settings/servers?show=script-access");
    state.me = { role: "owner", host_owner: false };
    await render();
    expect((await search(query)).join(" ")).not.toContain(label);
    state.me = { role: "owner", host_owner: true };
    state.online = false;
    await render();
    expect((await search(query)).join(" ")).not.toContain(label);
  });

  it("finds each panel by its name, once, and opens it", async () => {
    for (const [, title, to] of panels) {
      const label = t(title);
      if (language === "hi") expect(label, title).not.toBe(title);
      const found = await search(label);
      expect(found[0], title).toContain(label);
      expect(results().filter((button) => labelOf(button) === label).length, title).toBe(1);
      await open();
      expect(state.go.mock.lastCall?.[0], title).toBe(to);
    }
  });

  it("opens the matching server control first, including when a different page mentions it", async () => {
    for (const [query, hindi, to] of [
      ["general", "सामान्य", "/settings/workspace"],
      ["providers", "एआई प्रदाता", "/settings/ai"],
      ["default personality", "डिफ़ॉल्ट व्यक्तित्व", "/settings/servers?show=server-guidance"],
      ["agents", "एजेंट", "/agents"],
      ["agent limit", "एजेंट सीमा", "/settings/servers?show=agent-limit"],
      ["memory", "मेमोरी", "/agents/known"],
      ["vault", "तिजोरी", "/connections"],
      ["browser profiles", "ब्राउज़र प्रोफ़ाइल", "/settings/browser"],
      ["browsing memory", "खोली गई साइटें याद रखें", "/settings/browser"],
      ["routines", "नियमित काम", "/settings/routines"],
      ["reminders", "रिमाइंडर", "/settings/calendar-reminders"],
      ["sites", "साइटें", "/websites"],
      ["users", "उपयोगकर्ता", "/settings/devices?show=paired-devices"],
      ["roles", "भूमिकाएँ", "/settings/devices?show=custom-roles"],
      ["audit", "ऑडिट", "/settings/devices?show=access-history"],
      ["storage", "स्टोरेज", "/settings/servers?show=server-storage"],
      ["Google apps", "गूगल ऐप्स", "/settings/google-apps"],
      ["desktop", "डेस्कटॉप", "/settings/this-device"],
      ["import", "आयात", "/settings/data?show=import-workspace"],
      ["OpenBot", "एजेंट आयात", "/agents"],
      ["transfer", "ट्रांसफर", "/settings/data?show=instance-transfer"],
      ["experimental", "प्रयोगात्मक", "/settings/servers?show=experiments"],
    ] as const) {
      for (const words of [query, hindi]) {
        const found = await search(words);
        expect(found.length, words).toBeGreaterThan(0);
        await open();
        expect(state.go.mock.lastCall?.[0], words).toBe(to);
      }
    }
  });

  it("finds panels by the words people use for them", async () => {
    for (const [words, title] of panels) {
      const found = await search(words);
      expect(
        found.some((text) => text.startsWith(t(title))),
        words,
      ).toBe(true);
    }
  });
});

it("opens the billing section ahead of a managed server that mentions billing", async () => {
  await search("billing");
  await open();
  expect(state.go.mock.lastCall?.[0]).toBe("/settings/billing");
});

it("hides what only the owner may do from everyone else", async () => {
  state.owner = false;
  state.me = { role: "member", device_id: "dev-1" };
  // What the engine refuses a member.
  for (const op of [
    "providers.connect",
    "transfer.export",
    "conversations.set_context_policy",
    "permissions.remove",
  ])
    state.denied.add(op);
  await render();
  for (const [words, title] of panels) {
    const found = await search(words);
    const openToMembers = ["Trusted chat sites", "What your agents know", "Websites"];
    if (!openToMembers.includes(title))
      expect(
        found.some((text) => text.startsWith(title)),
        title,
      ).toBe(false);
  }
});

it("offers nothing the engine cannot do", async () => {
  for (const op of [
    "devices.history",
    "connectors.list",
    "agents.guidance",
    "transfer.plan",
    "backups.list",
    "system.health",
    "playbooks.finish_departing_client_erasure",
    "billing.server_order",
    "permissions.remove",
  ])
    state.missing.add(op);
  await render();
  const access = seen.mock.lastCall![0];
  const offered: string[] = [...access.rows, ...access.places].map((row) => row.title);
  for (const title of [
    "Access history",
    "Connections",
    "Shared instructions and style",
    "Take one workspace with you",
    "Backups",
    "Diagnostics",
    "Past candidate erasures",
    "Managed server",
    "Permissions",
  ])
    expect(offered).not.toContain(title);
  expect(offered).toContain("Custom roles");
});

it("offers only working routes without making a reader need write access to browse", async () => {
  state.denied.add("agents.create");
  state.denied.add("sites.build");
  state.denied.add("providers.list");
  await render();
  expect(await search("providers")).not.toContain("AI");
  expect(await search("memory facts")).toHaveLength(1);
  expect(await search("publish")).toHaveLength(1);
  for (const op of [
    "agents.create",
    "browser.history",
    "sites.handover",
    "calendar.refresh_private_reminders",
    "connections.finish",
    "agents.background_reviews",
    "devices.save_custom_role",
    "transfer.inspect",
  ])
    state.missing.add(op);
  await render();
  for (const query of [
    "OpenBot",
    "browsing memory",
    "memory facts",
    "publish",
    "reminders",
    "Google apps",
    "labs",
    "roles",
    "transfer import",
  ]) {
    expect(await search(query), query).toEqual([]);
  }
  expect(await search("browser profiles")).toContain("Browser profiles");
});

it("links to related screens once per topic and drops unavailable shortcuts", async () => {
  const nav = async () => {
    await render();
    const { places } = seen.mock.lastCall![0];
    const current = { id: "ai", title: "AI", group: "ai" } as const;
    await act(async () =>
      root.render(<SettingsNavigation parts={[current]} current={current} places={places} />),
    );
    return host.find((e) => e.tagName === "A").map((e) => e.getAttribute("href"));
  };
  expect(await nav()).toEqual(["/settings/ai", "/agents", "/agents/known"]);
  const apps = results().find((e) => e.textContent === "Work and apps")!;
  await act(async () => void dispatch(host, apps, "click", { button: 0 }));
  const links = host.find((e) => e.tagName === "A").map((e) => e.getAttribute("href"));
  expect(links.slice(-2)).toEqual(["/connections", "/websites"]);
  state.owner = false;
  state.missing.add("sites.get");
  expect(await nav()).toEqual(["/settings/ai", "/agents/known"]);
});

it("gates team-only and live-state settings on actual availability", async () => {
  // Standalone workspace: hidden controls are never offered.
  expect(await search("Allow personal integrations")).toEqual([]);
  expect(await search("Shared workspace naming")).toEqual([]);

  // Saved team workspace with naming control and integration policy.
  state.teamPolicy = { team_id: "team-1", allow_personal_integrations: true };
  state.teamNaming = { can_manage: true, offer: null, grant: null };
  await render();
  expect((await search("Allow personal integrations"))[0]).toContain("Allow personal integrations");
  await open();
  expect(state.go).toHaveBeenLastCalledWith(
    "/settings/team-integration-policy?show=team-personal-integrations",
  );
  expect((await search("Shared workspace naming"))[0]).toContain("Shared workspace naming");
  await open();
  expect(state.go).toHaveBeenLastCalledWith("/settings/workspace?show=shared-workspace-naming");

  // A member who received a live naming offer sees Shared workspace naming; an expired offer hides it.
  state.owner = false;
  state.me = { role: "member", device_id: "dev-2" };
  state.teamNaming = {
    can_manage: false,
    offer: { id: "o-1", expires_at: Date.now() + 60_000 },
    grant: null,
  };
  await render();
  expect((await search("Shared workspace naming"))[0]).toContain("Shared workspace naming");
  state.teamNaming = { can_manage: false, offer: { id: "o-1", expires_at: Date.now() - 1000 }, grant: null };
  await render();
  expect(await search("Shared workspace naming")).toEqual([]);

  // Archived workspace hides chat colour; offline server hides server storage and managed server.
  state.owner = true;
  state.me = { role: "owner", device_id: null };
  state.workspaceState = "archived";
  state.online = false;
  await render();
  expect(await search("Your chat colour")).toEqual([]);
  expect(await search("Server storage")).toEqual([]);
  expect(await search("Managed server")).toEqual([]);
});

it("routes the vault to the managed profile controls only in the local owner's main window", async () => {
  const invoke = fullNativeInvoke();
  const vault = "Saved sign-ins and contacts";
  const desktop = { url: state.serverUrl, token: state.serverToken, platform: "desktop" };
  Object.assign(win, {
    location: { protocol: "http:", host: "tauri.localhost", pathname: "/settings", search: "" },
    __CHAUSAR__: desktop,
    __TAURI__: {
      core: { invoke },
      event: { listen: vi.fn() },
      webview: { getCurrentWebview: () => ({ label: "main" }) },
      window: { getCurrentWindow: () => ({ label: "main" }) },
    },
  });
  state.me = { ...state.me, host_owner: true };
  await render();
  for (const query of ["vault", "तिजोरी", "Saved sign-ins", "Contact profiles"]) {
    expect((await search(query))[0], query).toBe(vault);
    await open();
    expect(state.go).toHaveBeenLastCalledWith("/settings/vault");
  }
  expect(invoke.mock.calls.some(([op]) => op === "saved_signins")).toBe(false);
  for (const change of [
    () => {
      state.workspaceState = "archived";
    },
    () => {
      state.workspaceState = "active";
      state.online = false;
    },
    () => {
      state.online = true;
      state.me.device_id = "paired";
    },
    () => {
      state.me.device_id = null;
      state.serverToken = "other-login";
    },
    () => {
      state.serverToken = desktop.token;
      state.serverUrl = "https://remote.example.test";
    },
    () => {
      state.serverUrl = desktop.url;
      win.location = { protocol: "https:", host: "example.test" };
    },
  ]) {
    change();
    await render();
    expect(await search("vault")).not.toContain(vault);
  }
});

it("respects platform, desktop host, and native bridge availability", async () => {
  // Plain web browser: no desktop, host, or Mac controls.
  for (const q of [
    "upgrade",
    "Keep this Mac awake",
    "Show activity above other windows",
    "Desktop page launchers",
    "Private addresses only",
    "Ask about screen from any app",
    "MCP client keys",
    "Model API keys",
    "Requests an hour per agent",
  ]) {
    expect(await search(q), q).toEqual([]);
  }

  // Linux desktop host without screen picker: shows cross-platform desktop + host controls, hides Mac-only ones.
  setPlatform("Linux x86_64");
  Object.assign(win, {
    __CHAUSAR__: { url: state.serverUrl, token: state.serverToken, platform: "desktop" },
    __TAURI__: { core: { invoke: fullNativeInvoke() } },
  });
  await render();
  expect((await search("upgrade"))[0]).toContain("App updates");
  expect((await search("Private addresses only"))[0]).toContain("Private addresses only");
  expect((await search("Desktop page launchers"))[0]).toContain("Desktop page launchers");
  expect((await search("MCP client keys"))[0]).toContain("MCP client keys");
  expect((await search("Model API keys"))[0]).toContain("Model API keys");
  expect((await search("Requests an hour per agent"))[0]).toContain("Requests an hour per agent");
  expect(await search("Keep this Mac awake")).toEqual([]);
  expect(await search("Show activity above other windows")).toEqual([]);
  expect(await search("Ask about screen from any app")).toEqual([]);

  // Older engine without requests_per_hour hides hourly limit while keeping client key groups.
  state.clientKeys = { requests_per_hour: null };
  await render();
  expect(await search("Requests an hour per agent")).toEqual([]);
  expect((await search("MCP client keys"))[0]).toContain("MCP client keys");

  // Linux desktop with screen picker enabled shows Ask about screen from any app.
  Object.assign(win, { __CHAUSAR_SCREEN_PICKER__: true });
  await render();
  expect((await search("point and ask"))[0]).toContain("Ask about screen from any app");
  await open();
  expect(state.go).toHaveBeenLastCalledWith("/settings/shortcuts?show=screen-shortcut");

  // Mac desktop host owner sees Mac-only controls when supported, and hides any whose probe rejects.
  setPlatform("MacIntel");
  delete win.__CHAUSAR_SCREEN_PICKER__;
  Object.assign(win, {
    __TAURI__: {
      core: {
        invoke: fullNativeInvoke({
          desktop_update: () => Promise.reject(new Error("unsupported")),
          desktop_page_manage: () => Promise.resolve(false),
        }),
      },
    },
  });
  await render();
  expect((await search("Keep this Mac awake"))[0]).toContain("Keep this Mac awake");
  expect((await search("Show activity above other windows"))[0]).toContain(
    "Show activity above other windows",
  );
  expect((await search("Ask about screen from any app"))[0]).toContain("Ask about screen from any app");
  expect(await search("upgrade")).toEqual([]);
  expect(await search("Desktop page launchers")).toEqual([]);

  // Paired owner on Mac or remote server does not get host-only controls.
  state.me = { role: "owner", device_id: "paired-1" };
  state.serverUrl = "https://remote.example.test";
  await render();
  expect(await search("Show activity above other windows")).toEqual([]);
  expect(await search("MCP client keys")).toEqual([]);
  expect(await search("Desktop page launchers")).toEqual([]);
});

it("routes backdrop searches only to a capable Mac window and preserves keyboard focus", async () => {
  setPlatform("MacIntel");
  win.__TAURI__ = { core: { invoke: fullNativeInvoke() } };
  await render();
  expect(await search("vibrancy")).toEqual([]);
  await act(async () => backdrop.set({ status: "available" }));
  for (const query of ["vibrancy", "धुंधली"]) {
    expect((await search(query))[0]).toContain("Window background");
    await open();
    expect(state.go).toHaveBeenLastCalledWith("/settings/this-device?show=window-backdrop");
  }
  state.place = { path: "/settings/this-device", query: new URLSearchParams("show=window-backdrop") };
  vi.stubGlobal("requestAnimationFrame", (cb: () => void) => {
    cb();
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {});
  const row = (label: string) => (
    <SettingTarget name="window-backdrop">
      <button>{label}</button>
    </SettingTarget>
  );
  await act(async () => root.render(row("Solid")));
  expect(doc.activeElement.getAttribute("id")).toBe("setting-window-backdrop");
  const control = host.find((el) => el.tagName === "BUTTON")[0]!;
  control.focus();
  await act(async () => root.render(row("Blurred")));
  expect(doc.activeElement).toBe(control);
});

it("focuses an async SettingTarget when its control arrives unless the person navigated elsewhere", async () => {
  const callbacks: (() => void)[] = [];
  vi.stubGlobal("requestAnimationFrame", (cb: () => void) => {
    cb();
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", () => {});
  vi.stubGlobal(
    "MutationObserver",
    class {
      constructor(cb: () => void) {
        callbacks.push(cb);
      }
      observe() {}
      disconnect() {}
    },
  );
  state.place = { path: "/settings/this-device", query: new URLSearchParams("show=desktop-page-launchers") };
  function AsyncHost({ loaded }: { loaded: boolean }) {
    return (
      <div>
        <input aria-label="Other input" />
        <SettingTarget name="desktop-page-launchers" className="empty:hidden">
          {loaded ? <button type="button">Desktop page launchers</button> : null}
        </SettingTarget>
      </div>
    );
  }

  // Case 1: waits for the async control and focuses the target once it appears.
  await act(async () => root.render(<AsyncHost loaded={false} />));
  const target = host.find((e) => e.getAttribute("id") === "setting-desktop-page-launchers")[0]!;
  expect(doc.activeElement).not.toBe(target);
  await act(async () => root.render(<AsyncHost loaded />));
  await act(async () => callbacks.at(-1)?.());
  expect(doc.activeElement).toBe(target);

  // Case 2: if the person moves focus back to another input before loading finishes, do not steal focus.
  callbacks.length = 0;
  await act(async () => root.render(<AsyncHost loaded={false} />));
  const other = host.find((e) => e.tagName === "INPUT")[0]!;
  await act(async () => {
    other.focus();
    const event = new Event("focusin");
    Object.defineProperty(event, "target", { value: other });
    doc.dispatchEvent(event);
  });
  await act(async () => root.render(<AsyncHost loaded />));
  await act(async () => callbacks.at(-1)?.());
  expect(doc.activeElement).toBe(other);
});

it.each(["en", "hi"] as const)("finds language, appearance and reading choices in %s", async (language) => {
  prefs.set((v) => ({ ...v, language }));
  await render();
  for (const [query, target] of [
    ["भाषा", "language"],
    ["हिन्दी", "language"],
    ["हिंदी", "language"],
    ["bhasha", "language"],
    ["app language", "language"],
    ["dark mode", "appearance"],
    ["डार्क मोड", "appearance"],
    ["लोगो का रंग", "logo-colour"],
    ["logo color", "logo-colour"],
    ["chat line spacing", "chat-spacing"],
    ["चैट में पंक्तियों का अंतर", "chat-spacing"],
    ["line height", "chat-spacing"],
    ["code font", "code-font"],
    ["कोड का फ़ॉन्ट", "code-font"],
    ["Geist Mono", "code-font"],
    ["animate menus and dialogs", "menu-animation"],
    ["मेन्यू और डायलॉग का एनिमेशन", "menu-animation"],
    ["dialog animation", "menu-animation"],
  ] as const) {
    await search(query);
    await open();
    expect(state.go.mock.lastCall?.[0], query).toBe("/settings/this-device?show=" + target);
  }
});

it("shows the active group, direct links for single pages and only the permitted links after access changes", async () => {
  const general: SettingsPage = { id: "this-device", title: "This device", group: "general" };
  const server: SettingsPage = { id: "servers", title: "Servers", group: "advanced" };
  const privacy: SettingsPage = { id: "privacy", title: "Privacy", group: "access" };
  const pages: SettingsPage[] = [
    general,
    { id: "shortcuts", title: "Shortcuts", group: "general" },
    privacy,
    server,
    { id: "browser", title: "Browser profiles", group: "advanced" },
  ];
  const show = async (parts: SettingsPage[], current: SettingsPage) =>
    act(async () => root.render(<SettingsNavigation parts={parts} current={current} />));
  const links = () => host.find((e) => e.tagName === "A").map((e) => e.getAttribute("href"));
  await show(pages, general);
  expect(links()).toEqual(["/settings/this-device", "/settings/shortcuts", "/settings/privacy"]);
  const advanced = results().find((e) => e.textContent === "Advanced")!;
  expect(advanced.getAttribute("aria-expanded")).toBe("false");
  await act(async () => void dispatch(host, advanced, "click", { button: 0 }));
  expect(advanced.getAttribute("aria-expanded")).toBe("true");
  expect(links()).toContain("/settings/browser");
  await show(pages, server);
  expect(host.find((e) => e.getAttribute("aria-current") === "page").map((e) => e.textContent)).toEqual([
    "Servers",
  ]);
  await act(async () => void dispatch(host, advanced, "click", { button: 0 }));
  expect(advanced.getAttribute("aria-expanded")).toBe("false");
  await show(pages, pages[4]!);
  expect(advanced.getAttribute("aria-expanded")).toBe("true");
  expect(links()).toContain("/settings/browser");
  prefs.set((v) => ({ ...v, language: "hi" }));
  await show(pages.slice(0, 3), general);
  expect(results().map((e) => e.textContent)).toEqual(["सामान्य"]);
  expect(links()).toEqual(["/settings/this-device", "/settings/shortcuts", "/settings/privacy"]);
});
