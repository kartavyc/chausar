import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { MarketDetail } from "@/contracts";
import {
  matchesPreview,
  PreviewButton,
  PreviewLinks,
  previewTarget,
  ReviewFromPreview,
} from "@/features/market/public-preview";
import { prefs } from "@/kit/prefs";
import { dispatch, Document } from "./fake-dom";

const f = vi.hoisted(() => ({
  call: vi.fn(),
  revoke: vi.fn(),
  canReview: true,
  current: true,
  read: vi.fn(),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/engine", async (load) => ({
  ...(await load<typeof import("@/engine")>()),
  useWorkspace: () => ({ id: "studio" }),
  useEngine: () => ({}),
  useCurrentServer: () => ({ url: "http://127.0.0.1:4680" }),
  useHasAll: () => true,
  useHas: () => true,
  useCall: () => f.call,
  useAction: () => ({ mutate: f.revoke }),
  useOp: (op: string, input: unknown) =>
    op === "market.submissions" ? { data: { can_review: f.canReview, items: [] } } : f.read(op, input),
}));
vi.mock("@tanstack/react-query", async (load) => ({
  ...(await load<typeof import("@tanstack/react-query")>()),
  useQuery: () => ({ data: previewTarget(app), isFetchedAfterMount: f.current }),
}));
vi.mock("@/kit", async (load) => ({
  ...(await load<typeof import("@/kit")>()),
  useNow: () => 1_799_999_000_000,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <>
      {children}
      {actions}
    </>
  ),
}));

const app = {
  id: "notion",
  kind: "mcp",
  title: "Notion",
  summary: "Review notes",
  version: "1.0.0",
  source: { id: "chausar", kind: "chausar" },
  publisher: { id: "chausar" },
  identity: { kind: "built_in" },
  blocked: [],
  needs: [],
  install_via: "market",
  content: "a".repeat(64),
  about: { server: "private app setup" },
} as unknown as MarketDetail;
const link = {
  id: "b".repeat(32),
  title: app.title,
  kind: app.kind,
  version: app.version,
  expires_at: 1_800_000_000_000,
};
afterEach(() => {
  f.canReview = true;
  f.current = true;
  vi.clearAllMocks();
  vi.unstubAllGlobals();
  prefs.set({ ...prefs.get(), language: "en" });
});

it("offers only exact shipped apps or approved packages in the publishing workspace", () => {
  const target = previewTarget(app)!;
  expect(target).toEqual({ kind: "mcp", id: "notion", source: "chausar", content: app.content });
  expect(matchesPreview(target, { ...app, content: "b".repeat(64) })).toBeFalsy();
  expect(previewTarget({ ...app, kind: "dashboard" })).toBeUndefined();
  expect(previewTarget({ ...app, blocked: ["blocked"] })).toBeUndefined();
  const shared = {
    ...app,
    kind: "skill" as const,
    source: { ...app.source, id: "shared-" + "c".repeat(32), kind: "shared" },
  };
  const needs = [
    { kind: "package", id: "skill/weekly-summary", title: "Weekly summary", ready: false, words: "" },
  ];
  expect(previewTarget({ ...app, kind: "agent", needs })).toBeDefined();
  expect(previewTarget({ ...shared, kind: "agent", needs })).toBeUndefined();
  expect(previewTarget(shared)).toBeDefined();
  expect(previewTarget({ ...shared, kind: "agent" })).toBeDefined();
  expect(previewTarget({ ...shared, kind: "mcp" })).toBeUndefined();
  for (const kind of ["copy", "folder", "imported", "address"]) {
    expect(previewTarget({ ...shared, source: { ...shared.source, kind } })).toBeUndefined();
  }
  expect(renderToStaticMarkup(<PreviewButton d={shared} />)).toBe("");
  f.canReview = false;
  expect(renderToStaticMarkup(<PreviewButton d={app} />)).toBe("");
});

it("ignores invalid handles and cached grants, then hands off only the exact local review", () => {
  const render = (id: string) =>
    renderToStaticMarkup(<ReviewFromPreview id={id}>{(d) => <span>{d.title}</span>}</ReviewFromPreview>);
  expect(render("a".repeat(64))).toContain("unavailable");
  expect(render(link.id + "?install=1")).toContain("unavailable");
  f.current = false;
  expect(render(link.id)).not.toContain("Notion");
  expect(f.read).not.toHaveBeenCalled();
  f.current = true;
  f.read.mockReturnValue({ data: app });
  expect(render(link.id)).toContain("Notion");
  expect(f.read).toHaveBeenCalledWith("market.get", { kind: app.kind, id: app.id, source: "chausar" });
  f.read.mockReturnValue({ data: { ...app, content: "changed" } });
  prefs.set({ ...prefs.get(), language: "hi" });
  expect(render(link.id)).toContain("नया लिंक माँगें");
  expect(renderToStaticMarkup(<PreviewLinks links={[link]} refresh={vi.fn()} />)).toContain("लिंक बंद करें");
  expect(renderToStaticMarkup(<PreviewLinks links={[{ ...link, expires_at: 1 }]} refresh={vi.fn()} />)).toBe(
    "",
  );
  expect(f.call).not.toHaveBeenCalled();
  expect(f.revoke).not.toHaveBeenCalled();
});

it("shows the exact public fields before making a link and revokes by independent handle", async () => {
  const doc = new Document();
  doc.defaultView = Object.assign(new EventTarget(), { document: doc, HTMLIFrameElement: class {} });
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("document", doc);
  vi.stubGlobal("window", doc.defaultView);
  const host = doc.createElement("div");
  doc.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const click = (name: string) =>
    act(async () => {
      const button = host.find((el) => el.tagName === "BUTTON" && el.textContent === name)[0]!;
      dispatch(host, button, "click", { button: 0 });
    });
  try {
    await act(() => root.render(<PreviewButton d={app} />));
    await click("Share a public preview");
    expect(host.textContent).toContain("Review notes");
    expect(host.textContent).toContain("only on this computer");
    expect(host.textContent).not.toContain("private app setup");
    expect(f.call).not.toHaveBeenCalled();
    f.call.mockResolvedValue({ path: "/market-preview/" + "a".repeat(64), link });
    await click("Create one-hour link");
    expect(f.call.mock.calls).toEqual([["market.preview_link_create", previewTarget(app)]]);
    expect(host.textContent).toContain("Copy link");
    await act(() => root.render(<PreviewLinks links={[link]} refresh={vi.fn()} />));
    await click("Revoke link");
    expect(f.revoke).toHaveBeenCalledWith({ id: link.id }, expect.anything());
  } finally {
    await act(() => root.unmount());
  }
});
