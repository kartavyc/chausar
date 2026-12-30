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
  receipt: undefined as unknown,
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
  useOp: (op: string) => {
    if (op === "market.installed") return { data: { items: [], problems: [] } };
    if (op === "market.get") return { data: fixture.page };
    if (op === "market.installation") return { data: fixture.receipt };
    return {};
  },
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
  fixture.receipt = undefined;
  fixture.install.mockResolvedValue(installed);
});
afterEach(async () => {
  await act(() => root.unmount());
  prefs.set(initial);
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

const render = (id = "plugin/notion") =>
  act(async () =>
    root.render(
      <QueryClientProvider client={cache}>
        <TipProvider>
          <PackagePanel id={id} />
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

function paired(status: "new" | "saved" | "conflict") {
  const skill = {
    id: "evidence-brief",
    title: "Evidence brief",
    version: "1.0.0",
    summary: "Check sources",
    status,
  };
  return {
    ...plugin,
    app_review: { content: plugin.content, skills: [skill] },
    parts: [
      {
        ...skill,
        kind: "skill",
        identity: plugin.identity,
        publisher: "Chausar",
        source: plugin.source.title,
        files: [{ path: "SKILL.md" }],
      },
    ],
    about: {
      parts: {
        "skill/evidence-brief": {
          source: "chausar",
          content: "b".repeat(64),
          files: { "SKILL.md": "Read the source." },
        },
      },
    },
    blocked:
      status === "conflict" ? ["Review the matching skill first. Your saved copy will stay as it is."] : [],
  };
}

const receipt = {
  ...installed,
  id: plugin.id,
  version: plugin.version,
  title: plugin.title,
  health: { ...installed.health, state: "needs_you", words: "Review sign-in" },
  with: ["Evidence brief"],
};

for (const language of ["en", "hi"] as const) {
  const hi = language === "hi";
  const install = hi ? "इंस्टॉल करें" : "Install";
  const linked = hi ? "इस ऐप के कौशल · प्रमाण सार" : "Skills for this app · Evidence brief";
  const added = hi ? "साथ में इंस्टॉल हुए" : "Also installed";

  it.each(["saved", "new"] as const)(
    `reviews a %s skill and keeps the receipt accurate after reopening in ${language}`,
    async (status) => {
      prefs.set({ ...initial, language });
      fixture.page = paired(status);
      fixture.install.mockResolvedValue(receipt);
      await render();
      await press(button(install));
      const saved = hi ? "सहेजी हुई कॉपी नहीं बदलेगी" : "Your saved copy stays unchanged";
      const draft = hi ? "नया मसौदा" : "New draft for you to review";
      expect(dialog()?.textContent).toContain(status === "saved" ? saved : draft);
      expect(dialog()?.textContent).not.toContain(status === "saved" ? draft : saved);
      expect(fixture.install).not.toHaveBeenCalled();
      await press(button(install, dialog()));
      expect(dialog()?.textContent).toContain(linked);
      expect(dialog()?.textContent).not.toContain(added);
      expect(dialog()?.textContent).toContain(hi ? "टूल अलग से चुनें" : "choose tools separately");

      // A narrow sheet can remount the dialog from the installation alone.
      fixture.page = { ...plugin, installed: receipt };
      fixture.receipt = receipt;
      await render("mcp/notion@chausar");
      expect(dialog()?.textContent).toContain(linked);
      expect(dialog()?.textContent).not.toContain(added);
      expect(fixture.install).toHaveBeenCalledTimes(1);
      expect(fixture.action).not.toHaveBeenCalled();
      expect(fixture.navigate).not.toHaveBeenCalled();
    },
  );

  it(`offers read-only recovery for a namesake or edited copy in ${language}`, async () => {
    prefs.set({ ...initial, language });
    fixture.page = paired("saved");
    await render();
    await press(button(install));
    expect(dialog()).toBeDefined();
    // A matching skill can be edited in another window during review.
    fixture.page = paired("conflict");
    await render();
    expect(dialog()).toBeUndefined();
    expect(button(install)).toBeUndefined();
    expect(host.textContent).toContain(hi ? "इस नाम का" : "already use this name");
    expect(host.textContent).toContain(hi ? "कॉपी बदल गई" : "saved copy may have changed");
    const links = () => host.find((el) => el.tagName === "A").map((el) => el.getAttribute("href"));
    expect(links()).toEqual(["/market?view=installed&kind=skill", "/market?view=apps&app=notion"]);
    expect(button(hi ? "प्रमाण सार की समीक्षा करें" : "Review Evidence brief")).toBeUndefined();

    // A third party with the same ID gets no route to the built-in app.
    fixture.page = {
      ...paired("conflict"),
      identity: { kind: "unsigned" },
      source: { ...plugin.source, kind: "address", id: "other" },
    };
    await render("mcp/notion@other");
    expect(links()).toEqual(["/market?view=installed&kind=skill"]);
    expect(dialog()).toBeUndefined();
    expect(fixture.install).not.toHaveBeenCalled();
    expect(fixture.action).not.toHaveBeenCalled();
    expect(fixture.navigate).not.toHaveBeenCalled();
  });

  it(`preserves the dependency receipt for other packages in ${language}`, async () => {
    prefs.set({ ...initial, language });
    fixture.receipt = { ...receipt, kind: "workflow", with: ["Payment reminder"], steps: [] };
    fixture.page = { ...plugin, kind: "workflow", installed: fixture.receipt };
    await render("workflow/notion@chausar");
    expect(dialog()?.textContent).toContain(added + ": Payment reminder");
    expect(fixture.install).not.toHaveBeenCalled();
  });
}

it("keeps outside skill titles literal on a multi-skill Hindi receipt", async () => {
  prefs.set({ ...initial, language: "hi" });
  fixture.receipt = { ...receipt, with: ["Evidence brief", "<img src='outside'>"] };
  fixture.page = {
    ...plugin,
    installed: fixture.receipt,
    identity: { kind: "unsigned" },
    source: { ...plugin.source, kind: "address", id: "other" },
  };
  await render("mcp/notion@other");
  expect(dialog()?.textContent).toContain("इस ऐप के कौशल · Evidence brief, <img src='outside'>");
  expect(host.find((el) => el.tagName === "IMG")).toHaveLength(0);
  expect(fixture.install).not.toHaveBeenCalled();
  expect(fixture.action).not.toHaveBeenCalled();
});
