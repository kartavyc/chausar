import { Bot } from "lucide-react";
import type { Area } from "@/shell/areas";
import type { Me } from "@/contracts";
import { prefs } from "@/kit/prefs";
import { TipProvider } from "@/kit/overlay";
import { NavContent, Sidebar, pages } from "@/shell/sidebar";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const workspace = { id: "ws_paper", name: "Paper studio", state: "active" };
const host = { id: "localhost", url: "http://localhost:4680", name: "This computer" };
const all = ["usage.summary", "billing.connection", "servers.list"];
let ops: ReadonlySet<string> | ReadonlyMap<string, { effect: string }> | undefined;
let me: Me | undefined;
let online: boolean;
let path: string;
let areas: Area[];

vi.mock("@/engine", () => ({
  useChosenWorkspace: () => [workspace.id, vi.fn()],
  useCurrentServer: () => host,
  useHasAll: () => false,
  useOp: (name: string) => ({ data: name === "people.me" ? me : [workspace] }),
  useOperations: () => ({ data: ops }),
  useStatus: () => ({ state: online ? "online" : "connecting" }),
  useWorkspace: () => workspace,
}));

vi.mock("@/shell/areas", () => ({ useAreas: () => areas }));
vi.mock("@/shell/commands", () => ({ useCommands: () => [] }));
vi.mock("@/shell/activity-switcher", () => ({ ActivityButton: () => null }));
vi.mock("@/shell/sidebar-agents", () => ({ SidebarAgents: () => null }));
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
  ops = new Set(all);
  online = true;
  areas = [];
  path = "/";
  pages.set({ expanded: true });
});

afterEach(() => {
  pages.set({ expanded: false });
  vi.unstubAllGlobals();
  prefs.set((p) => ({ ...p, language: "en" }));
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
    ops = new Set(["usage.summary", "servers.list"]);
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
  const area = (id: string, change: Partial<Area> = {}): Area => ({
    id,
    title: id,
    path: "/" + id,
    group: "run",
    icon: Bot,
    needs: [],
    routes: {},
    active: false,
    pinned: false,
    shown: true,
    ...change,
  });

  it.each([false, true])("keeps the active page, pins and live badges when folded (rail %s)", (rail) => {
    let alerts = 3;
    areas = [
      area("work", { group: "top" }),
      area("agents", { group: "setup" }),
      area("files", { pinned: true }),
      area("plans", { active: true }),
      area("browser", { useBadge: () => alerts }),
      area("workflows"),
      area("customers", { shown: false }),
      area("internal", { group: undefined }),
    ];
    pages.set({ expanded: false });
    const html = render(rail);
    expect(html).toMatch(/aria-label="More pages"[^>]*aria-expanded="false"/);
    for (const to of ["work", "agents", "plans", "files", "browser"])
      expect(html).toContain('href="/' + to + '"');
    expect(activeLinks(html)).toEqual(["/plans"]);
    expect(html).toContain("Tasks");
    expect(html).toContain("Income plans");
    expect(html).toContain("3 need you");
    for (const to of ["workflows", "customers", "internal", "settings/usage"])
      expect(html).not.toContain('href="/' + to + '"');
    alerts = 0;
    expect(render(rail)).not.toContain('href="/browser"');
    pages.set({ expanded: true });
    const expanded = render(rail);
    for (const to of ["workflows", "customers", "browser", "settings/usage"])
      expect(expanded).toContain('href="/' + to + '"');
    expect(expanded).not.toContain('href="/internal"');
  });

  it("updates pinned pages as the current device gains and loses read access", () => {
    areas = [
      area("agents", { group: "setup", needs: ["agents.list", "agents.create"] }),
      area("workflows", { needs: ["workflows.list"], pinned: true }),
    ];
    ops = new Map([
      ["agents.list", { effect: "read" }],
      ["agents.create", { effect: "write" }],
      ["workflows.list", { effect: "read" }],
    ]);
    me = { role: "viewer", may: ["agents.list"] };
    expect(render()).toContain('href="/agents"');
    expect(render()).not.toContain('href="/workflows"');
    pages.set({ expanded: false });
    me = { role: "member", may: ["workflows.list"] };
    expect(render(true)).toContain('href="/workflows"');
    online = false;
    expect(render(true)).not.toContain('href="/workflows"');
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
