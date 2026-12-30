import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import type { MarketDetail } from "@/contracts";
import { serviceProgram } from "@/features/market/app-service-routes";
import { serviceLink, services } from "@/features/market/app-services-index";
import PackagePanel from "@/features/market/package-panel";
import MarketScreen from "@/features/market/screen";
import { prefs } from "@/kit/prefs";
import { placeIn } from "@/shell/desktop";

const fixture = vi.hoisted(() => ({
  owner: true,
  fresh: true,
  params: new URLSearchParams(),
  read: vi.fn(),
  response: vi.fn(),
  write: vi.fn(),
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "ws_fixture", name: "Sample studio" }),
  useCurrentServer: () => ({ id: "host_fixture" }),
  useHas: () => true,
  useHasAll: () => true,
  useCall: () => fixture.write,
  useAction: () => ({ mutate: fixture.write }),
  useOp: (op: string) => {
    if (op === "market.get") return fixture.response();
    if (op === "mcp.list") return { data: [], refetch: vi.fn() };
    if (op === "market.installed") return { data: { items: [], problems: [] } };
    if (op === "devices.team_integration_policy") return { data: { allow_personal_integrations: true } };
    return {};
  },
}));
vi.mock("@tanstack/react-query", async (load) => ({
  ...(await load<typeof import("@tanstack/react-query")>()),
  useQuery: ({
    enabled,
    queryKey,
    refetchOnMount,
  }: {
    enabled: boolean;
    queryKey: unknown[];
    refetchOnMount: unknown;
  }) => {
    if (!enabled) return {};
    fixture.read(queryKey, refetchOnMount);
    return { ...fixture.response(), isFetchedAfterMount: fixture.fresh };
  },
}));
vi.mock("@/shell/role", () => ({ useCan: () => () => fixture.owner, useOwner: () => fixture.owner }));
vi.mock("@/shell/router", async (load) => ({
  ...(await load<typeof import("@/shell/router")>()),
  useQueryValue: (key: string) => [fixture.params.get(key), vi.fn()],
}));
vi.mock("@/shell/panel", () => ({
  Panel: ({ children }: { children: ReactNode }) => children,
  openPanel: fixture.write,
  closePanel: fixture.write,
}));
vi.mock("@/features/chat/drafts", () => ({ useDraftKey: () => "fixture" }));
vi.mock("@/features/market/install", async (load) => ({
  ...(await load<typeof import("@/features/market/install")>()),
  InstallDialog: () => <div role="dialog">Package install confirmation</div>,
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Page: ({ children }: { children: ReactNode }) => children,
  Dialog: ({ children, title, open }: { children: ReactNode; title: string; open: boolean }) =>
    open && (
      <div role="dialog" aria-label={title}>
        {children}
      </div>
    ),
}));

const plugin = {
  id: "notion",
  kind: "mcp",
  title: "Notion",
  summary: "Fixture review summary",
  version: "1.0.0",
  source: { id: "chausar", kind: "chausar", title: "Fixture catalog" },
  publisher: { id: "chausar", name: "Chausar" },
  identity: { kind: "built_in" },
  install_via: "market",
  needs: [],
  blocked: [],
  powers: [],
  findings: [],
  changes: [],
  files: [],
} satisfies Partial<MarketDetail>;

function visit(path: string) {
  const place = placeIn(path);
  expect(place).toBe(path);
  fixture.params = new URL(place!, "http://app.invalid").searchParams;
}

afterEach(() => {
  expect(fixture.write).not.toHaveBeenCalled();
  fixture.owner = true;
  fixture.fresh = true;
  fixture.params = new URLSearchParams();
  fixture.response.mockReset();
  vi.clearAllMocks();
  prefs.set({ ...prefs.get(), language: "en" });
});

it("opens the shipped plugin for review with a fresh read and ignores an install flag", () => {
  visit("/market?panel=package:plugin/notion&install=1");
  fixture.response.mockReturnValue({ data: plugin });
  const render = () => renderToStaticMarkup(<PackagePanel id="plugin/notion" />);
  fixture.fresh = false;
  expect(render()).not.toContain(plugin.summary);
  fixture.fresh = true;
  const html = render();
  expect(html).toContain(plugin.summary);
  expect(html).toContain(">Install<");
  expect(html).not.toContain("Package install confirmation");
  expect(fixture.read).toHaveBeenLastCalledWith(
    ["market.get", "ws_fixture", { kind: "mcp", id: "notion", source: "chausar" }],
    "always",
  );
});

it("rejects malformed or unavailable plugin targets and withholds the package from members", () => {
  const render = (id: string) => renderToStaticMarkup(<PackagePanel id={"plugin/" + id} />);
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(render("notion@other")).toContain("उपलब्ध नहीं है");
  fixture.owner = false;
  expect(render("notion")).toContain("उपलब्ध नहीं है");
  expect(fixture.read).not.toHaveBeenCalled();
  fixture.owner = true;
  fixture.response.mockReturnValueOnce({ error: { code: "not_found" } });
  expect(render("missing")).toContain("उपलब्ध नहीं है");
  fixture.response.mockReturnValueOnce({ data: { ...plugin, source: { id: "other" } } });
  expect(render("notion")).not.toContain(plugin.summary);
});

it("opens the exact integration review with setup and account changes left to the owner", () => {
  visit("/market?view=apps&app=service-canva");
  const client = new QueryClient();
  const render = () =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MarketScreen />
      </QueryClientProvider>,
    );
  const html = render();
  expect(html).toContain('role="dialog" aria-label="Canva"');
  expect(html).toContain("Sample studio");
  expect(html).toContain("Add to workspace");
  expect(html).not.toMatch(/>Sign in<|>Check tools</);

  visit("/market?view=apps&app=missing");
  const missing = render();
  expect(missing).toContain("This app is not in the included directory.");
  expect(missing).not.toContain('role="dialog"');

  visit("/market?view=apps&app=service-canva");
  fixture.owner = false;
  const member = render();
  expect(member).toContain("App review is unavailable in this workspace.");
  expect(member).not.toContain('role="dialog"');
});

it("opens eight local reviews without taking a program, arguments or consent from a link", () => {
  const client = new QueryClient();
  const render = () =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MarketScreen />
      </QueryClientProvider>,
    );
  const local = services.filter(serviceProgram);
  expect(local).toHaveLength(8);
  for (const service of local) {
    visit(serviceLink(service) + "&command=/fixture/untrusted&args=auto-run&install=1");
    const html = render();
    expect(html).toContain('role="dialog" aria-label="' + service.name + '"');
    expect(html).toContain("Add program");
    expect(html).not.toMatch(/fixture\/untrusted|auto-run|>Check tools<|>Sign in<|npx -y/);
  }
  for (const id of ["service-excalidraw", "service-heyreach"]) {
    visit("/market?view=apps&app=" + id);
    const html = render();
    expect(html).toContain("no built-in setup for this service");
    expect(html).toContain("Set up manually");
    expect(html).not.toMatch(/Add program|Add to workspace|>Sign in<|>Check tools</);
  }
  fixture.owner = false;
  visit("/market?view=apps&app=service-obsidian");
  expect(render()).not.toMatch(/Add program|OBSIDIAN_API_KEY/);
});

it("does not follow a changed package or a namesake from an app search result", () => {
  const content = "d".repeat(64);
  const id = "review/" + content + "/mcp/notion@chausar";
  fixture.params.set("install", "1");
  const render = () => renderToStaticMarkup(<PackagePanel id={id} />);
  for (const change of [
    { content: "c".repeat(64) },
    { source: { ...plugin.source, id: "msr_other" } },
    { id: "notes" },
  ]) {
    fixture.response.mockReturnValue({ data: { ...plugin, content, ...change } });
    const page = render();
    expect(page).toContain("Review current copy");
    expect(page).not.toContain(plugin.summary);
    expect(page).not.toContain(">Install<");
  }
  fixture.response.mockReturnValue({ data: { ...plugin, content } });
  const page = render();
  expect(page).toContain(plugin.summary);
  expect(page).toContain(">Install<");
  expect(page).not.toContain("Package install confirmation");
});
