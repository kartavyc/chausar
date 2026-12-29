import { Bot } from "lucide-react";
import type { Feature } from "@/shell/feature";
import type { Me } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { TipProvider } from "@/kit/overlay";
import { NavContent, Sidebar, pages } from "@/shell/sidebar";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const workspace = { id: "ws_paper", name: "Paper studio", state: "active" };
const host = { id: "localhost", url: "http://localhost:4680", name: "This computer" };
const all = ["usage.summary", "billing.connection", "servers.list"];
const reads = (names: string[]) => new Map(names.map((name) => [name, { effect: "read" }]));
let ops: ReadonlyMap<string, { effect: string }> | undefined;
let me: Me | undefined;
let online: boolean;
let path: string;
let areas: Feature[];
let dashboards: string[];

vi.mock("@/engine", () => ({
  useChosenWorkspace: () => [workspace.id, vi.fn()],
  useCurrentServer: () => host,
  useEngine: () => ({}),
  useHasAll: () => false,
  useOp: (name: string) => ({
    data: name === "people.me" ? me : name === "dashboards.list" ? dashboards : [workspace],
  }),
  useOperations: () => ({ data: ops }),
  useStatus: () => ({ state: online ? "online" : "connecting" }),
  useWorkspace: () => workspace,
}));

vi.mock("@/shell/features", () => ({
  get features() {
    return areas;
  },
}));
vi.mock("@tanstack/react-query", async (original) => ({
  ...(await original<typeof import("@tanstack/react-query")>()),
  useQueries: () => [],
}));
vi.mock("@/shell/commands", () => ({ useCommands: () => [] }));
vi.mock("@/shell/activity-switcher", () => ({ ActivityButton: () => <button>Quick switch</button> }));
vi.mock("@/shell/sidebar-agents", () => ({ SidebarAgents: () => <button>New sidebar folder</button> }));
vi.mock("@/shell/join", () => ({ Join: () => null }));
vi.mock("@/shell/workspace-dialog", () => ({ WorkspaceDialog: () => null }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  usePlace: () => ({ path, query: new URLSearchParams() }),
}));

const render = (rail = false) =>
  renderToStaticMarkup(
    <TipProvider>
      <Sidebar rail={rail} width={224} />
    </TipProvider>,
  );
const activeLinks = (html: string) =>
  [...html.matchAll(/<a [^>]+>/g)]
    .filter(([link]) => link.includes('aria-current="page"'))
    .map(([link]) => link.match(/href="([^"]+)"/)?.[1]);
const destinations = ["/settings/usage", "/settings/billing", "/settings/servers"];

beforeEach(() => {
  vi.stubGlobal("window", { __CHAUSAR__: host });
  me = { role: "owner" };
  ops = reads(all);
  online = true;
  areas = [];
  dashboards = [];
  path = "/";
  pages.set({ expanded: true });
});

afterEach(() => {
  pages.set({ expanded: false });
  vi.unstubAllGlobals();
  prefs.set((p) => ({ ...p, language: "en", pinned: [] }));
});

describe("desktop settings shortcuts", () => {
  it("renders the existing destinations as links in the wide sidebar", () => {
    path = "/settings/usage";
    const html = render();
    for (const [index, label] of ["AI usage", "Plans and credits", "Servers"].entries()) {
      expect(html).toContain(`href="${destinations[index]}"`);
      expect(html).toContain(`>${label}</span>`);
    }
    expect(activeLinks(html)).toEqual(["/settings/usage"]);
  });

  it("gives each compact link a Hindi accessible name and marks only the open destination", () => {
    prefs.set((p) => ({ ...p, language: "hi" }));
    path = "/settings/billing";
    const html = render(true);
    for (const label of ["एआई का उपयोग", "प्लान और क्रेडिट", "सर्वर", "सेटिंग"])
      expect(html).toContain(`aria-label="${label}"`);
    expect(activeLinks(html)).toEqual(["/settings/billing"]);
    path = "/settings/privacy";
    expect(activeLinks(render(true))).toEqual(["/settings"]);
  });

  it("uses the current engine's supported destinations and hides the rest", () => {
    ops = reads(["usage.summary", "servers.list"]);
    path = "/settings/billing";
    const html = render(true);
    expect(html).toContain('href="/settings/usage"');
    expect(html).toContain('href="/settings/servers"');
    expect(html).not.toContain('href="/settings/billing"');
    expect(activeLinks(html)).toEqual(["/settings"]);
    ops = undefined;
    for (const to of destinations) expect(render()).not.toContain(`href="${to}"`);
  });

  it.each(["member", "viewer", undefined] as const)("hides shortcuts when the role is %s", (role) => {
    me = role ? { role } : undefined;
    const html = render(true);
    for (const to of destinations) expect(html).not.toContain(`href="${to}"`);
    expect(html).toContain('href="/settings"');
  });

  it("hides stale owner destinations during reconnect", () => {
    online = false;
    const html = render();
    for (const to of destinations) expect(html).not.toContain(`href="${to}"`);
  });

  it("offers limits only with the desktop owner's supported usage link", () => {
    const button = 'aria-label="Plan limits"';
    expect(render()).not.toContain(button);
    ops = reads(["providers.list"]);
    expect(render()).not.toContain(button);
    ops = reads(["providers.list", "usage.summary"]);
    expect(render()).toContain(button);
    expect(render(true)).toContain(button);
    pages.set({ expanded: false });
    expect(render()).not.toContain(button);
    path = "/settings/usage";
    expect(render()).toContain(button);
    online = false;
    expect(render()).not.toContain(button);
    online = true;
    for (const role of ["viewer", "member"] as const) {
      me = { role, may: ["providers.list", "usage.summary"] };
      expect(render()).not.toContain(button);
    }
  });

  it("keeps the browser sidebar and narrow navigation sheet on their existing settings link", () => {
    const sheet = renderToStaticMarkup(<NavContent />);
    vi.stubGlobal("window", {});
    const browser = render();
    for (const html of [sheet, browser]) {
      expect(html).toContain('href="/settings"');
      for (const to of destinations) expect(html).not.toContain(`href="${to}"`);
    }
  });
});

describe("desktop page disclosure", () => {
  const area = (id: string, change: Partial<Feature> = {}): Feature => ({
    id,
    title: id.charAt(0).toUpperCase() + id.slice(1),
    path: "/" + id,
    group: "run",
    icon: Bot,
    needs: [],
    routes: {},
    ...change,
  });

  it.each(["en", "hi"] as const)(
    "keeps the same six links in order on an empty %s desktop, rail and sheet",
    (language) => {
      prefs.set((p) => ({ ...p, language, pinned: ["money"] }));
      pages.set({ expanded: false });
      // Neither the feature registration order nor usage should set the order on desktop.
      const unused = { op: "objects.query" as const, input: {}, when: () => false };
      ops = reads([...all, unused.op]);
      areas = [
        area("agents", { group: "setup" }),
        area("work", { group: "top" }),
        area("money", { inUse: unused }),
        area("chat", { group: "top" }),
        area("home", { group: "top", path: "/" }),
        area("customers", { inUse: unused }),
        area("inbox", { group: "top" }),
        area("connections", { group: "setup" }),
        area("calendar"),
        area("files"),
        area("content"),
        area("workflows"),
        area("activity", { group: undefined }),
      ];
      const sheet = renderToStaticMarkup(
        <TipProvider>
          <NavContent desktop sheet />
        </TipProvider>,
      );
      for (const html of [render(), render(true), sheet]) {
        const links = [...html.matchAll(/<a [^>]*href="([^"]+)"/g)].map((m) => m[1]);
        expect(links).toEqual(["/", "/chat", "/inbox", "/customers", "/money", "/work", "/settings"]);
        expect(activeLinks(html)).toEqual(["/"]);
        const labels =
          language === "en"
            ? ["Today", "Chat", "Inbox", "Customers", "Money", "Work", "Tools"]
            : ["आज", "चैट", "इनबॉक्स", "ग्राहक", "पैसा", "काम", "टूल"];
        for (const label of labels) expect(html).toContain('"' + label + '"');
        expect(html).not.toMatch(/Quick switch|New sidebar folder/);
      }
      pages.set({ expanded: true });
      const html = render();
      for (const id of [
        "calendar",
        "files",
        "content",
        "workflows",
        "agents",
        "connections",
        "activity",
        "money",
      ]) {
        expect(html.split('href="/' + id + '"')).toHaveLength(2);
      }
      expect(html).toContain("Quick switch");
      expect(html).toContain("New sidebar folder");
    },
  );

  it("keeps the web groups, agent controls and Home label", () => {
    vi.stubGlobal("window", {});
    areas = [
      area("home", { group: "top", path: "/" }),
      area("agents", { group: "setup" }),
      area("work", { group: "top" }),
    ];
    const html = render();
    expect(html).toContain('title="Home"');
    expect(html).toContain('href="/agents"');
    expect(html).toContain("Quick switch");
    expect(html).toContain("New sidebar folder");
    expect(html).not.toContain('aria-label="Tools"');
  });

  it("keeps a populated dashboard and an active agent detail visible without opening Tools", () => {
    pages.set({ expanded: false });
    path = "/agents/ira";
    areas = [area("agents", { group: "setup" }), area("dashboards")];
    expect(activeLinks(render())).toEqual(["/agents"]);
    expect(render()).not.toContain('href="/dashboards"');
    dashboards = ["Print shop"];
    expect(render()).toContain('href="/dashboards"');
  });

  it.each([false, true])("keeps the active page, pins and live badges when folded (rail %s)", (rail) => {
    let alerts = 3;
    path = "/plans";
    prefs.set((p) => ({ ...p, pinned: ["files"] }));
    areas = [
      area("work", { group: "top" }),
      area("agents", { group: "setup" }),
      area("files"),
      area("plans"),
      area("browser", { useBadge: () => alerts }),
      area("workflows"),
      area("customers", { inUse: { op: "objects.query", input: {}, when: () => false } }),
      area("internal", { group: undefined }),
    ];
    pages.set({ expanded: false });
    const html = render(rail);
    expect(html).toMatch(/aria-label="Tools"[^>]*aria-expanded="false"/);
    for (const to of ["work", "customers", "plans", "files", "browser"])
      expect(html).toContain('href="/' + to + '"');
    expect(activeLinks(html)).toEqual(["/plans"]);
    expect(html).toContain("Work");
    expect(html).toContain("Income plans");
    expect(html).toContain("3 need you");
    for (const to of ["workflows", "agents", "internal", "settings/usage"])
      expect(html).not.toContain('href="/' + to + '"');
    alerts = 0;
    expect(render(rail)).not.toContain('href="/browser"');
    pages.set({ expanded: true });
    const expanded = render(rail);
    for (const to of ["workflows", "agents", "customers", "browser", "settings/usage"])
      expect(expanded).toContain('href="/' + to + '"');
    expect(expanded).not.toContain('href="/internal"');
  });

  it("updates pinned pages as the current device gains and loses read access", () => {
    areas = [
      area("agents", { group: "setup", needs: ["agents.list", "agents.create"] }),
      area("workflows", { needs: ["workflows.list"] }),
      area("money", { needs: ["money.summary"] }),
      area("customers", { needs: ["objects.query"] }),
    ];
    prefs.set((p) => ({ ...p, pinned: ["workflows", "money", "customers"] }));
    ops = new Map([
      ["money.summary", { effect: "read" }],
      ["agents.list", { effect: "read" }],
      ["agents.create", { effect: "write" }],
      ["workflows.list", { effect: "read" }],
    ]);
    me = { role: "viewer", may: ["agents.list", "objects.query"] };
    expect(render()).not.toContain('href="/money"');
    expect(render()).not.toContain('href="/customers"');
    expect(render()).toContain('href="/agents"');
    expect(render()).not.toContain('href="/workflows"');
    pages.set({ expanded: false });
    me = { role: "member", may: ["workflows.list", "money.summary"] };
    expect(render(true)).toContain('href="/money"');
    expect(render(true)).toContain('href="/workflows"');
    online = false;
    expect(render(true)).not.toContain('href="/workflows"');
    expect(render(true)).not.toContain('href="/money"');
  });

  it("keeps an active owner shortcut alone and falls back to Settings on revocation", () => {
    pages.set({ expanded: false });
    path = "/settings/billing";
    expect(activeLinks(render())).toEqual([path]);
    expect(render()).not.toContain('href="/settings/usage"');
    me = { role: "viewer" };
    expect(render()).not.toContain('href="/settings/billing"');
    expect(activeLinks(render())).toEqual(["/settings"]);
  });
});
