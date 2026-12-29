import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { MarketDetail } from "@/contracts";
import PackagePanel from "@/features/market/package-panel";
import { TipProvider } from "@/kit/overlay";
import { prefs } from "@/kit/prefs";
import { Document, dispatch, Element } from "./fake-dom";

const fixture = vi.hoisted(() => ({
  page: undefined as unknown,
  install: vi.fn(),
  action: vi.fn(),
  navigate: vi.fn(),
}));

vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useEngine: () => ({}),
  useWorkspace: () => ({ id: "ws_fixture", name: "Sample studio", timezone: "Asia/Kolkata" }),
  useHas: () => true,
  useHasAll: () => true,
  useCall: () => fixture.install,
  useAction: (op: string) =>
    op === "market.install"
      ? { mutateAsync: fixture.install, isPending: false }
      : { mutate: (input: unknown) => fixture.action(op, input), isPending: false },
  useOp: (op: string) => (op === "market.installed" ? { data: { items: [], problems: [] } } : {}),
}));
vi.mock("@tanstack/react-query", async (load) => ({
  ...(await load<typeof import("@tanstack/react-query")>()),
  useQuery: () => ({ data: fixture.page, isFetchedAfterMount: true }),
}));
vi.mock("@/shell/role", () => ({
  useAgentAccess: () => () => true,
  useCan: () => () => true,
  useOwner: () => true,
  useMay: () => true,
}));
vi.mock("@/shell/asleep", () => ({ useAsleep: () => false }));
// The address still carries the flag a link might have tried to set.
vi.mock("@/shell/router", async (load) => ({
  ...(await load<typeof import("@/shell/router")>()),
  go: fixture.navigate,
  useQueryValue: (key: string) => [key === "install" ? "1" : null, fixture.navigate],
}));
vi.mock("@/shell/panel", () => ({
  Panel: ({ children }: { children: ReactNode }) => children,
  openPanel: fixture.navigate,
  closePanel: fixture.navigate,
}));
vi.mock("@/features/chat/drafts", () => ({ useDraftKey: () => "fixture" }));
vi.mock("@/features/market/assignment", () => ({ Assignment: () => null }));
vi.mock("@/features/market/launch", () => ({ Launch: () => null }));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  Dialog: ({ children, actions, title }: { children: ReactNode; actions: ReactNode; title: string }) => (
    <div role="dialog" aria-label={title}>
      {children}
      {actions}
    </div>
  ),
}));

const plugin = {
  id: "notion",
  kind: "mcp",
  title: "Notion",
  summary: "Fixture review summary",
  version: "1.0.0",
  content: "sha_reviewed",
  source: { id: "chausar", kind: "chausar", title: "Fixture catalog" },
  publisher: { id: "chausar", name: "Chausar" },
  identity: { kind: "built_in" },
  install_via: "market",
  values: [],
  needs: [],
  blocked: [],
  powers: [{ effect: "read", words: "Fixture power" }],
  findings: [],
  changes: [],
  files: [],
} satisfies Partial<MarketDetail>;

const signIn = { action: "sign_in", target: "mcp_fixture", label: "Sign in to Notion" };
const installed = {
  kind: "mcp",
  installation: "ins_fixture",
  with: [],
  notes: [],
  steps: [{ ...signIn, done: false }],
  health: { next: signIn },
};

let root: ReturnType<typeof createRoot>;
let cache: QueryClient;
let host: Element;
const initial = prefs.get();
beforeEach(() => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), {
    document: doc,
    setTimeout,
    clearTimeout,
    HTMLIFrameElement: class {},
  });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => {} });
  host = doc.createElement("div");
  doc.body.appendChild(host);
  root = createRoot(host as unknown as HTMLElement);
  cache = new QueryClient();
  fixture.page = plugin;
  fixture.install.mockResolvedValue(installed);
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(initial);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

const render = () =>
  act(async () =>
    root.render(
      <QueryClientProvider client={cache}>
        <TipProvider>
          <PackagePanel id="plugin/notion" />
        </TipProvider>
      </QueryClientProvider>,
    ),
  );
const press = (el?: Element) =>
  act(async () => {
    expect(el, host.textContent).toBeDefined();
    dispatch(host, el!, "click", { button: 0 });
  });
const button = (label: string, inside: Element = host) =>
  inside.find((el) => el.tagName === "BUTTON" && el.textContent === label)[0];
const dialog = () => host.find((el) => el.getAttribute("role") === "dialog")[0];

it.each([
  ["en", "Install", "Not now", "Notion is installed", "Sign in to Notion"],
  ["hi", "इंस्टॉल करें", "अभी नहीं", "Notion इंस्टॉल हो गया", "Sign in to Notion"],
] as const)(
  "installs a linked plugin only after its listing and dialog are both pressed in %s",
  async (language, install, later, done, next) => {
    prefs.set({ ...initial, language });
    await render();
    expect(host.textContent).toContain(plugin.summary);
    expect(dialog()).toBeUndefined();

    await press(button(install));
    expect(dialog()?.textContent).toContain("Fixture power");
    expect(fixture.install).not.toHaveBeenCalled();
    await press(button(later, dialog()));
    expect(dialog()).toBeUndefined();
    expect(fixture.install).not.toHaveBeenCalled();

    await press(button(install));
    await press(button(install, dialog()));
    expect(fixture.install).toHaveBeenCalledExactlyOnceWith("market.install", {
      kind: "mcp",
      id: "notion",
      source: "chausar",
      content: "sha_reviewed",
      values: {},
    });
    expect(dialog()?.getAttribute("aria-label")).toContain(done);
    // Signing in is its own press: installing does not start it.
    expect(dialog()?.textContent).toContain(next);
    expect(fixture.action).not.toHaveBeenCalled();
    expect(fixture.navigate).not.toHaveBeenCalled();
  },
);

it("does not install a package that changed after its dialog opened", async () => {
  await render();
  await press(button("Install"));
  fixture.page = { ...plugin, content: "sha_changed" };
  await render();
  expect(dialog()?.textContent).toContain("This package changed. Close it and review the new version.");
  expect(button("Install", dialog())).toBeUndefined();
  await press(button("Done", dialog()));
  expect(dialog()).toBeUndefined();
  expect(fixture.install).not.toHaveBeenCalled();
});

it("offers no install for a blocked or unexpected listing", async () => {
  fixture.page = { ...plugin, blocked: ["Fixture reason"] };
  await render();
  expect(host.textContent).toContain("Fixture reason");
  expect(button("Install")).toBeUndefined();
  for (const other of [
    { identity: { kind: "unsigned" } },
    { source: { ...plugin.source, id: "elsewhere" } },
    { id: "other" },
    { kind: "skill" },
  ]) {
    fixture.page = { ...plugin, ...other };
    await render();
    expect(host.textContent).toContain("This exact package is unavailable");
    expect(button("Install")).toBeUndefined();
  }
  expect(dialog()).toBeUndefined();
  expect(fixture.install).not.toHaveBeenCalled();
});
