import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { FindSetting } from "@/features/settings/find-setting";
import { useSettingsAccess } from "@/features/settings/target";
import { t } from "@/i18n";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const state = vi.hoisted(() => ({
  owner: true,
  missing: new Set<string>(),
  denied: new Set<string>(),
  type: (() => {}) as (text: string) => void,
  go: vi.fn(),
}));

vi.mock("@/engine", () => ({
  useOperations: () => ({ isPending: false, data: { has: (op: string) => !state.missing.has(op) } }),
}));
vi.mock("@/shell/role", () => ({
  useOwner: () => state.owner,
  useCan: () => (op: string) => !state.denied.has(op),
}));
vi.mock("@/shell/router", () => ({
  go: state.go,
  usePlace: () => ({ path: "/settings", query: new URLSearchParams() }),
}));
vi.mock("@/kit", () => ({
  cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
  SearchField: (p: { onChange: (v: string) => void }) => {
    state.type = p.onChange;
    return null;
  },
}));

// The pages that hold these, as the settings screen lists them.
const parts = [
  { id: "ai", title: "AI", words: "providers model API key local server मॉडल" },
  { id: "workspace", title: "Workspace", words: "general सामान्य" },
  { id: "this-device", title: "This device" },
  { id: "privacy", title: "Privacy" },
  { id: "browser", title: "Browser profiles", words: "cookies sign-ins logins कुकी साइन इन" },
  { id: "devices", title: "Phones and computers" },
  { id: "data", title: "Backup and data" },
  { id: "servers", title: "Servers" },
];

const seen = vi.fn<(access: ReturnType<typeof useSettingsAccess>) => void>();
let root: Root;
let host: Element;

function Screen() {
  const access = useSettingsAccess();
  seen(access);
  return (
    <FindSetting parts={parts} rows={access.rows} places={access.places}>
      {null}
    </FindSetting>
  );
}

const results = () => host.find((e) => e.tagName === "BUTTON");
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

beforeEach(async () => {
  const document = new Document();
  const window = {
    document,
    location: { pathname: "/settings", search: "" },
    // React asks whether the focused element is a frame.
    HTMLIFrameElement: class {},
  };
  document.defaultView = window;
  vi.stubGlobal("window", window);
  vi.stubGlobal("document", document);
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  state.owner = true;
  state.missing.clear();
  state.denied.clear();
  state.go.mockClear();
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  await render();
});

afterEach(async () => {
  await act(async () => root.unmount());
  prefs.set({ ...prefs.get(), language: "en" });
  vi.unstubAllGlobals();
});

/** Each server panel someone may look for, the words they might use, and where it opens. */
const panels = [
  ["general", "Workspace name", "/settings/workspace?show=workspace-name"],
  ["invoice", "Your business", "/settings/workspace?show=business-details"],
  ["links", "Trusted chat sites", "/settings/privacy?show=trusted-chat-sites"],
  ["reviewer", "Automatic approval review", "/settings/ai?show=approval-review"],
  ["compaction", "Automatic summaries", "/settings/ai?show=chat-summaries"],
  ["members", "Paired with this Chausar", "/settings/devices?show=paired-devices"],
  ["roles", "Custom roles", "/settings/devices?show=custom-roles"],
  ["audit", "Access history", "/settings/devices?show=access-history"],
  ["two people", "A team of two", "/settings/devices?show=team-setup"],
  ["SCIM", "Company directories", "/settings/devices?show=company-directories"],
  ["disk", "Server storage", "/settings/servers?show=server-storage"],
  ["transfer export", "Take one workspace with you", "/settings/data?show=export-workspace"],
  ["transfer import", "Bring in a workspace", "/settings/data?show=import-workspace"],
  ["personality", "Shared instructions and style", "/agents"],
  ["defaults", "Defaults for new agents", "/agents"],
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

  it("finds each panel by its name, once, and opens it", async () => {
    for (const [, title, to] of panels) {
      const label = t(title);
      if (language === "hi") expect(label, title).not.toBe(title);
      const found = await search(label);
      expect(found[0], title).toContain(label);
      expect(found.filter((text) => text.startsWith(label)).length, title).toBe(1);
      await open();
      expect(state.go.mock.lastCall?.[0], title).toBe(to);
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

it("hides what only the owner may do from everyone else", async () => {
  state.owner = false;
  // What the engine refuses a member.
  for (const op of ["providers.connect", "transfer.export", "conversations.set_context_policy"])
    state.denied.add(op);
  await render();
  for (const [words, title] of panels) {
    const found = await search(words);
    const open = ["Trusted chat sites", "What your agents know", "Websites", "Browser profiles"];
    if (!open.includes(title))
      expect(
        found.some((text) => text.startsWith(title)),
        title,
      ).toBe(false);
  }
});

it("offers nothing the engine cannot do", async () => {
  for (const op of ["devices.history", "connectors.list", "agents.guidance", "transfer.plan"])
    state.missing.add(op);
  await render();
  const access = seen.mock.lastCall![0];
  const offered: string[] = [...access.rows, ...access.places].map((row) => row.title);
  for (const title of [
    "Access history",
    "Connections",
    "Shared instructions and style",
    "Take one workspace with you",
  ])
    expect(offered).not.toContain(title);
  expect(offered).toContain("Custom roles");
});

it("offers app updates only in the desktop app", async () => {
  expect(await search("upgrade")).toEqual([]);
  Object.assign(window, { __TAURI__: { core: { invoke: vi.fn() } } });
  await render();
  expect((await search("upgrade"))[0]).toContain("App updates");
});
