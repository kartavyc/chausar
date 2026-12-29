import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { SharePanel } from "@/features/app-studio/share-panel";
import { afterEach, expect, it, vi } from "vitest";
import type { Dashboard, Event, File, Save2, Version } from "@/contracts";
import type { useCall } from "@/engine";
import {
  publishSnapshot,
  reviewSnapshot,
  shareStatus,
  snapshot,
  stopSnapshot,
} from "@/features/app-studio/sharing";
import { STARTERS } from "@/features/app-studio/starters";
import { prefs } from "@/kit/prefs";

const app: File = {
  id: "file_counter",
  workspace_id: "ws_fixture",
  path: "App Studio/example/app.json",
  name: "app.json",
  version: 3,
  sha256: "a".repeat(64),
  state: "live",
  size: 400,
  mime: "application/json",
  by: "owner",
  created_at: 1,
  updated_at: 2,
};
const metadata = { ...app, id: "file_metadata", path: "App Studio/example/project.json" };
const starter = () => STARTERS[0]!.create("Fictional counter");
const original = prefs.get();
afterEach(() => prefs.set(original));

it("exports only visible text, with no private inputs, hidden rows, checks, queries or chat", () => {
  const bp = starter();
  bp.initialState.customer_note = "private input";
  bp.initialState.other = "hidden value";
  bp.initialState.filter = "open";
  bp.checks[0]!.name = "private check";
  const doc = snapshot(app, bp, "Workshop")!;
  expect(doc.pages).toHaveLength(1);
  expect(doc.pages[0]?.widgets?.every((w) => w.kind === "text" && !w.query)).toBe(true);
  const text = JSON.stringify(doc);
  expect(text).toContain("Assam loose leaf");
  expect(text).toContain("Boxes: 2");
  expect(text).not.toMatch(/private|hidden value|Cardamom|customer_note|conversation|clear_done|check_add/);
  prefs.set({ ...original, language: "hi" });
  expect(JSON.stringify(snapshot(app, bp, "Workshop"))).toContain("नहीं");
});

it("checks the final displayed values including assembled text and workspace before saving", () => {
  const bp = starter();
  expect(snapshot({ ...app, draft: true }, bp, "Workshop")).toBeNull();
  expect(snapshot({ ...app, withheld: "Private" }, bp, "Workshop")).toBeNull();
  expect(snapshot(app, bp, "https://example.invalid")).toBeNull();
  bp.blocks = [{ type: "metric", id: "count", label: "Count", stateKey: "boxes", prefix: "<script>" }];
  expect(snapshot(app, bp, "Workshop")).toBeNull();
  bp.initialState.api_key = "short fixture";
  bp.blocks = [{ type: "note", id: "n", text: "{{api_key}}" }];
  expect(snapshot(app, bp, "Workshop")).toBeNull();
  delete bp.initialState.api_key;
  bp.initialState.first = "sk-";
  bp.initialState.second = "x".repeat(24);
  bp.blocks = [{ type: "note", id: "n", text: "{{first}}{{second}}" }];
  expect(snapshot(app, bp, "Workshop")).toBeNull();
  bp.blocks = [{ type: "action_button", id: "reset", action: "reset_state", label: "Reset" }];
  expect(snapshot(app, bp, "Workshop")).toBeNull();
});

// Synthetic operation responses mirror the different events on first publish
// and replacement. No engine, network, browser or clipboard.
function fixture() {
  const state = {
    app,
    metadata,
    host: true,
    board: null as Dashboard | null,
    versions: [] as Version[],
    events: [] as Event[],
    plainPreview: false,
  };
  function emit(kind: string, data: unknown) {
    state.events.unshift({
      seq: state.events.length + 1,
      topic: "dashboards",
      entity_id: "d_fixture",
      workspace_id: app.workspace_id,
      kind,
      actor: "owner",
      at: 1,
      data,
    });
  }
  const invoke = vi.fn(async (op: string, input: Save2 & { path?: string }) => {
    switch (op) {
      case "people.me":
        return { host_owner: state.host };
      case "files.get":
        return input.path === app.path ? state.app : state.metadata;
      case "dashboards.list":
        return state.board ? [state.board] : [];
      case "dashboards.versions":
        return state.versions;
      case "activity.list":
        return state.events;
      case "dashboards.get":
        return state.board;
      case "dashboards.save": {
        const version = state.versions.length + 1;
        state.board = {
          created_by: "owner",
          created_at: 1,
          updated_at: 1,
          id: "d_fixture",
          published: false,
          ...state.board,
          title: input.title,
          pages: input.pages,
          version,
        };
        state.versions.unshift({ actor: "owner", at: 1, title: input.title, version, note: input.note });
        emit(version === 1 ? "created" : "updated", { version });
        return state.board;
      }
      case "dashboards.publish_preview":
        return { protection: state.plainPreview ? null : "week", html: "<p>Draft</p>", content: "reviewed" };
      case "dashboards.publish":
        emit("published", {});
        state.board = { ...state.board!, published: true, protected_until: 700 };
        return { path: "/p/fixture", passcode: "fictional", expires_at: 700 };
      case "dashboards.update_link_preview":
        return {
          html: "<p>Next</p>",
          content: "replacement",
          expires_at: 700,
          version: state.board!.version,
        };
      case "dashboards.update_link":
        emit("published", { version: state.board!.version });
        return state.board!.version;
      case "dashboards.unpublish":
        emit("unpublished", {});
        state.board = { ...state.board!, published: false, protected_until: null };
        return { closed: 1 };
      default:
        throw new Error(op);
    }
  });
  const call = invoke as unknown as ReturnType<typeof useCall>;
  const review = () =>
    reviewSnapshot(
      call,
      { app: state.app, metadata },
      snapshot(state.app, starter(), "Workshop")!,
      state.board,
    );
  return { state, call, review, invoke };
}

it("requires explicit review, keeps the published hash through a cancelled replacement, then updates and revokes", async () => {
  const { state, call, review, invoke } = fixture();
  const first = await review();
  expect(first.html).toContain("Draft");
  expect(state.board?.published).toBe(false);
  expect(invoke).toHaveBeenLastCalledWith("dashboards.get", { id: "d_fixture" });
  await publishSnapshot(call, { app, metadata }, first);
  expect(invoke).toHaveBeenLastCalledWith("dashboards.publish", {
    id: "d_fixture",
    protection: "week",
    content: "reviewed",
  });
  state.app = { ...app, version: 4, sha256: "b".repeat(64) };
  await review();
  const old = await shareStatus(call, state.app);
  expect(old.build).toEqual({ version: 3, sha256: app.sha256 });
  expect(old.build?.sha256).not.toBe(state.app.sha256);
  const next = await review();
  expect(invoke).toHaveBeenCalledWith(
    "dashboards.save",
    expect.objectContaining({ id: "d_fixture", version: 2 }),
  );
  await publishSnapshot(call, { app: state.app, metadata }, next);
  expect(invoke).toHaveBeenLastCalledWith("dashboards.update_link", {
    id: "d_fixture",
    content: "replacement",
  });
  expect((await shareStatus(call, state.app)).build?.sha256).toBe(state.app.sha256);
  await stopSnapshot(call, state.board!);
  expect(invoke).toHaveBeenLastCalledWith("dashboards.unpublish", { id: "d_fixture" });
  expect((await shareStatus(call, state.app)).build).toBeNull();
  await expect(publishSnapshot(call, { app: state.app, metadata }, next)).rejects.toMatchObject({
    code: "conflict",
  });
  expect(invoke.mock.calls.filter(([op]) => op === "dashboards.update_link")).toHaveLength(1);
});

it("blocks an unprotected preview and rejects a dashboard modified outside App Studio", async () => {
  const { state, review, invoke } = fixture();
  state.plainPreview = true;
  await expect(review()).rejects.toMatchObject({ code: "conflict" });
  state.board!.pages.push({ title: "Other page", id: "other" });
  await expect(review()).rejects.toMatchObject({ code: "conflict" });
  expect(invoke.mock.calls.filter(([op]) => op === "dashboards.save")).toHaveLength(1);
});

it.each(["owner", "workspace", "app", "metadata", "dashboard", "withheld"])(
  "rejects a change to %s after review",
  async (what) => {
    const { state, call, review, invoke } = fixture();
    const seen = await review();
    if (what === "owner") state.host = false;
    if (what === "workspace") state.app = { ...app, workspace_id: "ws_other" };
    if (what === "app") state.app = { ...app, sha256: "c".repeat(64) };
    if (what === "metadata") state.metadata = { ...metadata, version: 9 };
    if (what === "dashboard") state.board = { ...state.board!, version: 9 };
    if (what === "withheld") state.app = { ...app, withheld: "Private" };
    await expect(publishSnapshot(call, { app, metadata }, seen)).rejects.toMatchObject({ code: "conflict" });
    expect(invoke.mock.calls.some(([op]) => op === "dashboards.publish")).toBe(false);
  },
);

const device = vi.hoisted(() => ({ host: true }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useStatus: () => ({ state: "online" }),
  useOp: (op: string) => ({ data: op === "people.me" ? { host_owner: device.host } : app }),
  useHasAll: () => true,
  useWorkspace: () => ({ id: app.workspace_id, name: "Workshop" }),
  useCurrentServer: () => ({ id: "local", url: "http://localhost" }),
  useCall: () => vi.fn(),
}));

it("shows a stale link and keeps revocation available with unsaved edits, only for the host owner", () => {
  const client = new QueryClient();
  client.setQueryData(["app-studio", "sharing", app.workspace_id, app.id], {
    board: { published: true, protected_until: Date.now() + 50000 },
    managed: true,
    build: { version: 2, sha256: "b".repeat(64) },
  });
  const panel = (blocked: string | null) =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <SharePanel
          app={app}
          metadata={metadata}
          blueprint={starter()}
          blocked={blocked}
          reload={async () => {}}
        />
      </QueryClientProvider>,
    );
  expect(panel(null)).toContain("Readers still see version 2");
  expect(panel(null)).toContain("Save and review version 3");
  expect(panel("Save first")).not.toContain("Save and review");
  expect(panel("Save first")).toContain("Stop sharing");
  prefs.set({ ...original, language: "hi" });
  expect(panel(null)).toContain("संस्करण 3 सहेजें और जाँचें");
  expect(panel(null)).toContain("साझा करना रोकें");
  device.host = false;
  expect(panel(null)).not.toContain("साझा करना रोकें");
  device.host = true;
});

it("does not export private input text or unused strings through a note or metric", () => {
  for (const key of ["customer_note", "hidden"]) {
    const bp = starter();
    bp.initialState[key] = "Unsent text";
    bp.blocks.push({ type: "note", id: "copy", text: "{{" + key + "}}" });
    expect(snapshot(app, bp, "Studio")).toBeNull();
    bp.blocks.pop();
    bp.blocks.push({ type: "metric", label: "Text", id: "copy", stateKey: key });
    expect(snapshot(app, bp, "Studio")).toBeNull();
  }
});

it("shows the interactive link only to the host and keeps closing it available during edits", () => {
  const client = new QueryClient();
  client.setQueryData(
    ["app-studio", "links", "local", app.workspace_id],
    [{ app_id: app.id, version: 2, sha256: "older", generation: "revision", expires_at: Date.now() + 20000 }],
  );
  const panel = () =>
    renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <SharePanel
          app={app}
          metadata={metadata}
          blueprint={starter()}
          blocked="Save first"
          reload={async () => {}}
        />
      </QueryClientProvider>,
    );
  expect(panel()).toContain("The interactive link shows version 2.");
  expect(panel()).toContain("Close interactive link");
  expect(panel()).not.toContain("Review interactive version");
  prefs.set({ ...original, language: "hi" });
  expect(panel()).toContain("इंटरैक्टिव लिंक बंद करें");
  device.host = false;
  try {
    expect(panel()).not.toContain("इंटरैक्टिव लिंक बंद करें");
  } finally {
    device.host = true;
  }
});
