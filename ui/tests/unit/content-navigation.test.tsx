import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { ContentNavigation, useContentView } from "@/features/content/navigation";
import { Studio } from "@/features/content/studio";
import { Recent } from "@/features/content/starts";

const state = {
  view: null as string | null,
  posting: true,
  denied: new Set<string>(),
  data: {} as Record<string, unknown>,
  reads: vi.fn(),
};
vi.mock("@/features/chat/send", () => ({ useStartChat: () => vi.fn() }));
vi.mock("@/shell/role", () => ({
  useOwner: () => true,
  useCan: () => (op: string) => !state.denied.has(op),
}));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  useQueryValue: () => [state.view, vi.fn()],
}));
vi.mock("@/engine", () => ({
  useCurrentServer: () => ({ id: "fictional" }),
  useWorkspace: () => ({ id: "ws-1", name: "Pottery shop" }),
  useHasAll: () => true,
  useHas: (op: string) => op !== "social.month" || state.posting,
  useOp: (op: string, input: unknown, opts?: { enabled?: boolean }) => {
    if (opts?.enabled !== false) state.reads(op, input);
    return { data: state.data[op] };
  },
}));

function renderNavigation() {
  let navigation: ReturnType<typeof useContentView>;
  function Navigation() {
    navigation = useContentView();
    return <ContentNavigation {...navigation} />;
  }
  const html = renderToStaticMarkup(<Navigation />);
  return { html, ...navigation! };
}
beforeEach(() => {
  state.view = null;
  state.posting = true;
  state.denied.clear();
  state.reads.mockClear();
  state.data = {};
});

it("keeps all six view links with four main choices and the two histories under Library", () => {
  for (const [view, label, history] of [
    [null, "Create"],
    ["studio", "Create"],
    ["library", "Library", "Files"],
    ["projects", "Library", "Projects"],
    ["generations", "Library", "Generations"],
    ["posts", "Scheduled posts"],
    ["brand", "Brand"],
  ] as const) {
    state.view = view;
    const { html, shown, library } = renderNavigation();
    expect(html.match(/role="radio"/g)).toHaveLength(4);
    expect(html).toMatch(new RegExp('aria-checked="true"[^>]*>' + label + "<"));
    expect(html.includes('role="combobox"')).toBe(Boolean(history));
    expect(shown).toBe(view ?? "studio");
    expect(library.find((item) => item.value === shown)?.label).toBe(history);
  }
});

it("does not fall into an editor or unavailable operations on restricted deep links", () => {
  state.denied = new Set([
    "content.design_from_template",
    "content.project_save",
    "content.generate",
    "content.video_create",
    "content.carousel_create",
    "content.generations",
  ]);
  state.posting = false;
  for (const view of [null, "studio", "generations", "posts", "unknown"]) {
    state.view = view;
    const nav = renderNavigation();
    expect(nav.shown).toBe("library");
    expect(nav.destinations.map((d) => d.value)).toEqual(["library", "brand"]);
    expect(nav.library.map((d) => d.value)).toEqual(["library", "projects"]);
  }
  state.view = "projects";
  expect(renderNavigation().shown).toBe("projects");
});

it("offers video and carousel alongside the post without checking providers or showing empty history", () => {
  state.data = { "people.me": { role: "owner" }, "content.projects": [] };
  const { access } = renderNavigation();
  const html = renderToStaticMarkup(<Studio access={access} />);
  expect(html).toContain("Create a post");
  expect(html).toContain("Reel or video");
  expect(html).toContain("Carousel");
  expect(html).toContain("More tools");
  expect(html).toContain("Study post formats");
  expect(html).not.toContain("Recent projects");
  expect(html).not.toContain("Voiceover");
  expect(html).not.toContain("Connect Atria");
  expect(state.reads.mock.calls.map(([op]) => op)).not.toContain("content.providers");
  expect(state.reads.mock.calls.map(([op]) => op)).not.toContain("mcp.list");
});

it("opens the saved version while distinguishing a source clip from an older export", () => {
  const reel = { id: "reel", title: "Buy two", kind: "video", version: 3, state: "draft" };
  state.data = {
    "content.projects": [reel, { ...reel, id: "hidden", state: "archived", title: "Old reel" }],
    "content.project_get": { ...reel, body: { tracks: [{ kind: "video", clips: [{ asset_id: "clay" }] }] } },
    "content.asset_get": { asset: { meta: { thumb: "thumb" } } },
    "content.thumbnail": { mime: "image/webp", base64: "YWJj" },
  };
  const recent = () => renderToStaticMarkup(<Recent />);
  const html = recent();
  expect(html).toContain("Buy two");
  expect(html).not.toContain("Old reel");
  expect(html).toContain("Version 3");
  expect(html).toContain('alt="Source clip"');
  expect(state.reads.mock.calls).toEqual([
    ["content.projects", { limit: 4 }],
    ["content.project_get", { id: "reel", version: 3 }],
    ["content.asset_get", { id: "clay" }],
    ["content.thumbnail", { id: "clay" }],
  ]);
  state.reads.mockClear();
  state.data["content.projects"] = [{ ...reel, version: 4 }];
  expect(recent()).not.toContain("<img");
  expect(state.reads.mock.calls).toEqual([
    ["content.projects", { limit: 4 }],
    ["content.project_get", { id: "reel", version: 4 }],
  ]);
  state.reads.mockClear();
  state.data["content.projects"] = [{ ...reel, preview_asset_id: "export" }];
  expect(recent()).toContain('alt="Last export"');
  expect(state.reads.mock.calls).toEqual([
    ["content.projects", { limit: 4 }],
    ["content.asset_get", { id: "export" }],
    ["content.thumbnail", { id: "export" }],
  ]);
  state.reads.mockClear();
  state.denied.add("content.thumbnail");
  expect(recent()).not.toContain("<img");
  expect(state.reads.mock.calls).toEqual([["content.projects", { limit: 4 }]]);
});
