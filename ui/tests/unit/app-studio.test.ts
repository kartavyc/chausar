import { describe, expect, it, vi } from "vitest";
import { Engine } from "@/engine";
import { hi } from "@/features/app-studio/hi";
import {
  appBlueprintPath,
  applyPreviewAction,
  computeMetricValue,
  createInitialState,
  interpolateText,
  isValidSlug,
  parseAppBlueprint,
  parseProjectMeta,
  projectMetaPath,
  sanitizeSlug,
  scanBlueprintSafety,
  serializeBlueprint,
} from "@/features/app-studio/model";
import { changeApp, projectCall } from "@/features/app-studio/operations";
import { checkRuntimeSupport, runInteractionCheck } from "@/features/app-studio/runner";
import { STARTERS, starterById } from "@/features/app-studio/starters";

describe("App Studio changes", () => {
  it("binds generation and restore to the project and both observed file revisions", async () => {
    const engine = new Engine({ url: "ws://localhost", token: "fixture" });
    const call = vi.spyOn(engine, "call").mockResolvedValue({ version: 4 });
    const app = { id: "file_app", version: 3 };
    const metadata = { id: "file_project", version: 2 };
    const target = { slug: "field-notes", app, metadata };
    const options = { workspace: "ws_fixture" };
    await expect(
      changeApp(engine, options.workspace, target.slug, app, metadata, {
        kind: "generate",
        request: "Add a counter",
      }),
    ).resolves.toEqual({ version: 4 });
    expect(call).toHaveBeenLastCalledWith(
      "app_studio.change",
      { ...target, change: { kind: "generate", request: "Add a counter" } },
      options,
    );
    await changeApp(engine, options.workspace, target.slug, app, metadata, {
      kind: "restore",
      version: 1,
      undo: true,
    });
    expect(call).toHaveBeenLastCalledWith(
      "app_studio.change",
      { ...target, change: { kind: "restore", version: 1, undo: true } },
      options,
    );
  });
});

describe("App Studio project versions", () => {
  it("restores only against the reviewed project state in its own workspace", async () => {
    const engine = new Engine({ url: "ws://localhost", token: "fixture" });
    const call = vi.spyOn(engine, "call").mockResolvedValue({ version: "after", previous: "before" });
    const input = { slug: "field-notes", version: "older", current: "reviewed-state", undo: false };
    await expect(projectCall(engine, "ws_fixture", "app_studio.restore", input)).resolves.toEqual({
      version: "after",
      previous: "before",
    });
    expect(call).toHaveBeenLastCalledWith("app_studio.restore", input, { workspace: "ws_fixture" });
  });
});

describe("App Studio model and safety", () => {
  it("sanitizes project slugs and prevents path traversal", () => {
    expect(sanitizeSlug("Kaveri Tea Counter")).toBe("kaveri-tea-counter");
    expect(sanitizeSlug("../secrets/app")).toBe("secrets-app");
    expect(isValidSlug("kaveri-tea-counter")).toBe(true);
    expect(isValidSlug("../escape")).toBe(false);
    expect(isValidSlug("a/b")).toBe(false);
    expect(isValidSlug("")).toBe(false);
    expect(projectMetaPath("kaveri")).toBe("App Studio/kaveri/project.json");
    expect(appBlueprintPath("kaveri")).toBe("App Studio/kaveri/app.json");
    expect(() => appBlueprintPath("../bad")).toThrow();
  });

  it("validates every built-in starter blueprint cleanly", () => {
    for (const starter of STARTERS) {
      const bp = starter.create("Fictional Sample");
      const parsed = parseAppBlueprint(serializeBlueprint(bp));
      expect(parsed.ok, starter.id).toBe(true);
      expect(scanBlueprintSafety(bp), starter.id).toEqual([]);
    }
  });

  it("rejects malformed blueprints, duplicate ids and unsupported block types", () => {
    expect(parseAppBlueprint("not json").ok).toBe(false);
    expect(parseAppBlueprint(JSON.stringify({ title: "" })).ok).toBe(false);
    expect(
      parseAppBlueprint(
        JSON.stringify({
          title: "Bad app",
          accent: "jade",
          initialState: {},
          blocks: [{ id: "x", type: "raw_html", html: "<script>alert(1)</script>" }],
        }),
      ).ok,
    ).toBe(false);
    expect(
      parseAppBlueprint(
        JSON.stringify({
          title: "Dupes",
          accent: "jade",
          initialState: { a: 0 },
          blocks: [
            { id: "same", type: "counter", label: "One", stateKey: "a" },
            { id: "same", type: "counter", label: "Two", stateKey: "a" },
          ],
        }),
      ).ok,
    ).toBe(false);
  });

  it("detects embedded secrets, raw HTML/script markup and remote URLs locally", () => {
    const bp = starterById("order-pad").create("Secret Test");
    bp.subtitle = "Using sk-fake1234567890abcdef123456 and https://example.test/script.js";
    bp.blocks.push({ id: "unsafe_note", type: "note", text: "<script>alert(1)</script>" });

    const findings = scanBlueprintSafety(bp);
    const codes = findings.map((f) => f.code);
    expect(codes).toContain("secret_pattern");
    expect(codes).toContain("html_markup");
    expect(codes).toContain("remote_script");
  });

  it("applies deterministic local preview actions and computes metrics safely", () => {
    const bp = starterById("quote-calc").create("Narmada Print");
    let state = createInitialState(bp);
    state = applyPreviewAction(bp, state, { type: "increment", key: "units", delta: 10, min: 1, max: 500 });
    state = applyPreviewAction(bp, state, { type: "toggle", key: "rush" });
    state = applyPreviewAction(bp, state, { type: "set", key: "discount", value: "repeat" });

    const metric = bp.blocks.find((b) => b.id === "metric_quote");
    expect(metric?.type).toBe("metric");
    if (metric?.type === "metric") {
      expect(computeMetricValue(metric, state)).toBe("INR 4950");
    }

    const reset = applyPreviewAction(bp, state, { type: "reset" });
    expect(reset.units).toBe(10);
    expect(reset.rush).toBe(false);
    expect(interpolateText("Units={{units}} Rush={{rush}}", state)).toBe("Units=20 Rush=Yes");
  });

  it("parses project metadata including external Godot runtime projects", () => {
    const godotMeta = parseProjectMeta(
      JSON.stringify({
        schemaVersion: 1,
        slug: "godot-sample",
        name: "Godot Sample",
        description: "Imported game project",
        starterId: "imported",
        runtime: "godot",
        runtimeName: "Godot",
        conversationId: "",
        createdAt: 1000,
        updatedAt: 2000,
      }),
    );
    expect(godotMeta.ok).toBe(true);
    if (godotMeta.ok) {
      const support = checkRuntimeSupport(godotMeta.meta);
      expect(support.supported).toBe(false);
      if (!support.supported) {
        expect(support.runtime).toBe("Godot");
      }
    }
  });
});

describe("App Studio bounded interaction runner", () => {
  it("passes all built-in checks for every starter and binds results to build metadata", () => {
    for (const starter of STARTERS) {
      const bp = starter.create("Runner Sample");
      for (const check of bp.checks) {
        const res = runInteractionCheck(bp, check, {
          slug: starter.id,
          version: 3,
          sha256: "abc123def456",
        });
        expect(res.passed, `${starter.id}:${check.id}`).toBe(true);
        expect(res.timedOut).toBe(false);
        expect(res.build).toEqual({ slug: starter.id, version: 3, sha256: "abc123def456" });
      }
    }
  });

  it("enforces step limits and reports assertion mismatches clearly", () => {
    const bp = starterById("order-pad").create("Bounds Test");
    const longCheck = {
      id: "too_long",
      name: "Too many steps",
      steps: Array.from({ length: 10 }, () => ({ kind: "increment" as const, blockId: "boxes_counter" })),
      assertions: [{ kind: "state_equals" as const, stateKey: "boxes", expected: 999 }],
    };
    const res = runInteractionCheck(
      bp,
      longCheck,
      { slug: "bounds", version: 1, sha256: "deadbeef" },
      { maxSteps: 4 },
    );
    expect(res.passed).toBe(false);
    expect(res.timedOut).toBe(true);
    expect(res.steps).toHaveLength(4);
    expect(res.assertions[0]?.passed).toBe(false);
  });

  it("supports keyboard steps in bounded interaction checks", () => {
    const bp = starterById("order-pad").create("Keyboard Test");
    const res = runInteractionCheck(
      bp,
      {
        id: "kb",
        name: "Keyboard control",
        steps: [
          { kind: "press_key", blockId: "boxes_counter", key: "ArrowUp" },
          { kind: "type", blockId: "item_input", text: "Oolong pouch" },
          { kind: "press_key", blockId: "item_input", key: "Enter" },
        ],
        assertions: [
          { kind: "state_equals", stateKey: "boxes", expected: 3 },
          { kind: "list_length", stateKey: "items", expected: 3 },
        ],
      },
      { slug: "kb", version: 1, sha256: "001122" },
    );
    expect(res.passed).toBe(true);
  });

  it("provides Hindi translations for core App Studio copy", () => {
    expect(hi["App Studio"]).toBeTruthy();
    expect(hi["Local preview only"]).toBeTruthy();
    expect(hi["Undo restore"]).toBeTruthy();
  });
});

describe("Untrusted app revisions", () => {
  it.each([
    { steps: [null] },
    { steps: [{ kind: "invoke", blockId: "x" }] },
    { steps: [{ kind: "add_item", blockId: "item_input", label: {} }] },
    { assertions: [null] },
    { assertions: [{ kind: "list_length", stateKey: "items", expected: -1 }] },
    { id: "constructor" },
    { id: "__proto__" },
  ])("refuses malformed checks before rendering or running them (%j)", (patch) => {
    const bp = STARTERS[0]!.create("Orders");
    Object.assign(bp.checks[0]!, patch);
    expect(parseAppBlueprint(serializeBlueprint(bp)).ok).toBe(false);
  });
  it("rejects conflicting item IDs, reserved keys and buttons without an action target", () => {
    const app = STARTERS[0]!.create("Orders");
    for (const patch of [
      { initialState: { constructor: "unsafe" } },
      {
        initialState: {
          items: [
            { label: "A", id: "x" },
            { label: "B", id: "x" },
          ],
        },
      },
      { blocks: [{ type: "action_button", id: "b", action: "increment", label: "Bad" }] },
      { blocks: [{ type: "counter", id: "b", stateKey: "__proto__", label: "Bad" }] },
      { blocks: [{ type: "counter", id: "b", stateKey: "boxes", min: 20, max: 10, label: "Bad" }] },
      { schemaVersion: 2 },
    ])
      expect(parseAppBlueprint(JSON.stringify({ ...app, ...patch })).ok).toBe(false);
  });
  it("keeps repeated items independent after clearing and adding, and clamps button increments", () => {
    const bp = STARTERS[0]!.create("Orders");
    const add = { type: "add_item", listKey: "items", label: "Tea" } as const;
    let state = applyPreviewAction(bp, createInitialState(bp), add);
    state = applyPreviewAction(bp, state, { type: "clear_done", listKey: "items" });
    state = applyPreviewAction(bp, state, add);
    expect(Array.isArray(state.items) && new Set(state.items.map((item) => item.id)).size).toBe(3);
    expect(applyPreviewAction(bp, state, { type: "increment", key: "boxes", delta: 100 }).boxes).toBe(50);
  });
});

it("tests only visible rows and reports an empty Enter as a failed step", () => {
  const bp = STARTERS[0]!.create("Orders");
  bp.initialState.filter = "done";
  const check = runInteractionCheck(
    bp,
    {
      id: "filter",
      name: "Visible row",
      steps: [
        { kind: "toggle_item", blockId: "pack_list", index: 0 },
        { kind: "press_key", blockId: "item_input", key: "Enter" },
      ],
      assertions: [{ kind: "list_done_count", stateKey: "items", expected: 0 }],
    },
    { slug: "orders", version: 1, sha256: "review" },
  );
  expect(check.assertions[0]?.passed).toBe(true);
  expect(check.steps[1]?.ok).toBe(false);
  expect(check.passed).toBe(false);
});
