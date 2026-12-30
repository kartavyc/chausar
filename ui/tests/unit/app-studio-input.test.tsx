import { act, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { File } from "@/contracts";
import { parseProjectMeta, validateBlueprint } from "@/features/app-studio/model";
import type { AppBlueprint, InteractionCheck, TestAssertion, TestStep } from "@/features/app-studio/model";
import { AppPreview } from "@/features/app-studio/preview";
import { runInteractionCheck } from "@/features/app-studio/runner";
import { starterById } from "@/features/app-studio/starters";
import { SavedTests, TestsPanel } from "@/features/app-studio/tests-panel";
import { prefs } from "@/kit/prefs";
import { dispatch, Document, type Element } from "./fake-dom";

const files = vi.hoisted(() => ({ get: vi.fn(), call: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: files.get,
  useEngine: () => ({ call: files.call }),
}));

// The test document has no Radix portals or native input change tracking.
// Keep the preview, tester, button disabling and React event handlers mounted.
vi.mock("@/kit", async (original) => {
  const kit = await original<typeof import("@/kit")>();
  const options = ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (v: string) => void;
  }) =>
    options.map((o) => (
      <button key={o.value} onClick={() => onChange(o.value)}>
        {o.label}
      </button>
    ));
  const toggle = ({
    label,
    checked,
    onChange,
  }: {
    label: string;
    checked: boolean;
    onChange: (v: boolean) => void;
  }) => <button onClick={() => onChange(!checked)}>{label}</button>;
  return {
    ...kit,
    Select: options,
    Segmented: options,
    Checkbox: toggle,
    Switch: toggle,
    IconButton: (props: ComponentProps<typeof kit.IconButton>) => <kit.IconButton {...props} plainTip />,
    Input: ({ onChange, ...props }: ComponentProps<"input">) => (
      <kit.Input {...props} readOnly onInput={(e) => onChange?.({ ...e, target: e.currentTarget })} />
    ),
  };
});

const build = { slug: "tea", version: 2, sha256: "saved" };
const meta = { runtime: "declarative" } as const;
const order = () => starterById("order-pad").create("Fictional tea shop");
const check = (steps: TestStep[], assertions: TestAssertion[] = []): InteractionCheck => ({
  id: "packing",
  name: "Packing",
  steps,
  assertions,
});
const boxes: TestAssertion = { kind: "state_equals", stateKey: "boxes", expected: 50 };
const plus: TestStep = { kind: "increment", blockId: "boxes_counter" };
const enter: TestStep = { kind: "press_key", blockId: "item_input", key: "Enter" };

let host: Element;
let root: Root;
const original = prefs.get();
beforeEach(() => {
  const document = new Document();
  vi.stubGlobal("document", document);
  vi.stubGlobal("window", Object.assign(new EventTarget(), { document, HTMLIFrameElement: class {} }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.body;
  root = createRoot(host as never);
});
afterEach(() => {
  act(() => root.unmount());
  prefs.set(original);
  vi.unstubAllGlobals();
});
function find(match: (e: Element) => boolean) {
  const el = host.find(match)[0];
  if (!el) throw Error(host.textContent);
  return el;
}
const button = (name: string) =>
  find((e) => e.tagName === "BUTTON" && (e.textContent === name || e.getAttribute("aria-label") === name));
const click = (name: string) => act(() => void dispatch(host, button(name), "click"));
const input = () => find((e) => e.tagName === "INPUT");
const type = (value: string) => act(() => void dispatch(host, Object.assign(input(), { value }), "input"));
const key = (target: Element, key: string, isComposing = false) =>
  act(() => void dispatch(host, target, "keydown", { key, isComposing }));
const preview = (bp: AppBlueprint) => act(() => root.render(<AppPreview blueprint={bp} meta={meta} />));
function inspect() {
  click("Inspect state");
  return JSON.parse(find((e) => e.tagName === "PRE").textContent);
}

it("matches the order preview through keyboard entry, pointer controls, filtering and clearing", () => {
  const bp = order();
  preview(bp);
  click("Increase Order boxes");
  key(
    find((e) => e.getAttribute("role") === "spinbutton"),
    "ArrowDown",
  );
  click("Local courier");
  click("Same-day rush");
  type("  Mint tea  ");
  key(input(), "Enter", true);
  expect(button("Add item").attributes.has("disabled")).toBe(false);
  key(input(), "Enter");
  type("Rose tea");
  click("Add item");
  click("Open");
  click("Mint tea");
  click("Clear packed items");
  const result = runInteractionCheck(
    bp,
    check(
      [
        plus,
        { kind: "press_key", blockId: "boxes_counter", key: "ArrowDown" },
        { kind: "choose", blockId: "delivery_mode", value: "courier" },
        { kind: "toggle", blockId: "rush_toggle" },
        { kind: "type", blockId: "item_input", text: "  Mint tea  " },
        enter,
        { kind: "add_item", blockId: "item_input", label: "Rose tea" },
        { kind: "choose", blockId: "filter_choice", value: "open" },
        { kind: "toggle_item", blockId: "pack_list", index: 1 },
        { kind: "press_action", blockId: "clear_packed" },
      ],
      [{ kind: "metric_equals", blockId: "metric_open", expected: "2" }],
    ),
    build,
  );
  expect(result.passed).toBe(true);
  expect(result.finalState).toEqual(inspect());
  expect(result.finalState.items).toEqual([
    expect.objectContaining({ label: "Assam loose leaf 500g" }),
    expect.objectContaining({ label: "Rose tea" }),
  ]);
  expect(bp.initialState.delivery).toBe("pickup");
});

it("does not count a disabled click inside a repeated step, or an arrow past the limit", () => {
  const bp = order();
  bp.initialState.boxes = 49;
  preview(bp);
  click("Increase Order boxes");
  expect(button("Increase Order boxes").attributes.has("disabled")).toBe(true);
  key(
    find((e) => e.getAttribute("role") === "spinbutton"),
    "ArrowUp",
  );
  for (const steps of [
    [{ ...plus, times: 2 }],
    [plus, { kind: "press_key", blockId: "boxes_counter", key: "ArrowUp" }],
  ] as TestStep[][]) {
    const result = runInteractionCheck(bp, check(steps, [boxes]), build);
    expect(result.finalState.boxes).toBe(50);
    expect(result.steps.at(-1)?.ok).toBe(false);
    expect(result.passed).toBe(false);
  }
  expect(inspect().boxes).toBe(50);
});

it.each(["a".repeat(201), "one\ntwo", "one\rtwo"])("refuses impossible single-line entry (%#)", (text) => {
  const bp = order();
  preview(bp);
  expect(input().getAttribute("maxLength")).toBe("200");
  for (const step of [
    { kind: "type", blockId: "item_input", text },
    { kind: "add_item", blockId: "item_input", label: text },
  ] as TestStep[]) {
    const result = runInteractionCheck(
      bp,
      check([step], [{ kind: "state_equals", stateKey: "boxes", expected: 2 }]),
      build,
    );
    expect(result.steps[0]?.ok).toBe(false);
    expect(result.finalState).toEqual(bp.initialState);
  }
});

it("keeps a blank or full-list draft and never invents an item", () => {
  const bp = order();
  bp.initialState.items = Array.from({ length: 100 }, (_, i) => ({
    id: String(i),
    label: "Box " + i,
    done: false,
  }));
  preview(bp);
  type("Mint");
  key(input(), "Enter");
  expect(button("Add item").attributes.has("disabled")).toBe(true);
  const result = runInteractionCheck(
    bp,
    check(
      [{ kind: "add_item", blockId: "item_input", label: "Mint" }],
      [{ kind: "list_length", stateKey: "items", expected: 100 }],
    ),
    build,
  );
  expect(result.passed).toBe(false);
  expect(result.finalState).toEqual(inspect());
});

it("cannot pass by mistaking missing or invalid values for expected defaults", () => {
  const bp = order();
  delete bp.initialState.items;
  const result = runInteractionCheck(
    bp,
    check(
      [],
      [
        { kind: "list_length", stateKey: "missing", expected: 0 },
        { kind: "list_done_count", stateKey: "boxes", expected: 0 },
        { kind: "metric_equals", blockId: "removed", expected: "missing" },
        { kind: "metric_equals", blockId: "boxes_counter", expected: "missing" },
        { kind: "metric_equals", blockId: "metric_open", expected: "0" },
      ],
    ),
    build,
  );
  expect(result.assertions.map((a) => a.passed)).toEqual([false, false, false, false, false]);
  expect(result.passed).toBe(false);
});

it("separates trying steps from verifying an expected result", () => {
  for (const steps of [[], [plus]])
    expect(runInteractionCheck(order(), check(steps), build).passed).toBe(false);
});

it("checks elapsed time after the final step and assertions", () => {
  let clock = 0;
  const result = runInteractionCheck(
    order(),
    check([plus], [{ kind: "state_equals", stateKey: "boxes", expected: 3 }]),
    build,
    { now: () => clock++, maxDurationMs: 3 },
  );
  expect(result.timedOut).toBe(true);
  expect(result.passed).toBe(false);
});

it("never substitutes sample text for blank custom input and lets the owner try Enter", () => {
  act(() => root.render(<TestsPanel blueprint={order()} meta={meta} build={build} />));
  click("Add list item");
  type("   ");
  expect(button("Add step").attributes.has("disabled")).toBe(true);
  click("Type text");
  type("Mint");
  click("Add step");
  click("Press Enter");
  click("Add step");
  click("Run sequence");
  expect(host.textContent).toContain("Mint");
  expect(host.textContent).toContain("Items left to pack");
  expect(host.textContent).not.toContain("Passed");
  expect(host.textContent).not.toContain("press_key");
  click("Remove last step");
  expect(host.textContent).not.toContain("Items left to pack");
});

it("clears saved and custom results on a new version, hash or project", () => {
  const bp = order();
  const render = (b: typeof build) =>
    act(() => root.render(<TestsPanel blueprint={bp} meta={meta} build={b} />));
  render(build);
  for (const next of [
    { ...build, version: 3 },
    { ...build, version: 3, slug: "another" },
    { ...build, version: 3, slug: "another", sha256: "other" },
  ]) {
    click("Run all checks");
    click("Add step");
    click("Run sequence");
    expect(host.textContent).toContain("Passed");
    render(next);
    expect(host.textContent).not.toContain("Passed");
    expect(button("Run sequence").attributes.has("disabled")).toBe(true);
  }
});

it("explains unsupported runtimes without guessing what is installed", () => {
  for (const runtime of ["godot", "external"] as const) {
    act(() =>
      root.render(
        <>
          <AppPreview blueprint={order()} meta={{ runtime }} />
          <TestsPanel blueprint={order()} meta={{ runtime }} build={build} />
        </>,
      ),
    );
    expect(host.textContent).toContain("Testing not supported here");
    expect(host.textContent).not.toContain("not installed");
    expect(host.find((e) => e.tagName === "BUTTON")).toHaveLength(0);
  }
});

it("translates step diagnostics, keyboard names and assertion labels in Hindi", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  const result = runInteractionCheck(
    order(),
    check(
      [
        { kind: "press_key", blockId: "boxes_counter", key: "ArrowUp" },
        { kind: "toggle_item", blockId: "pack_list", index: 5 },
      ],
      [{ kind: "list_length", stateKey: "items", expected: 3 }],
    ),
    build,
  );
  expect(result.steps[0]?.summary).toContain("ऊपर");
  expect(result.steps[1]?.summary).toContain("6");
  expect(result.steps[1]?.summary).toMatch(/[अ-ह]/);
  expect(result.assertions[0]?.label).toMatch(/[अ-ह]/);
});

it("rechecks both file identities on run and removes a pass when the project is replaced", async () => {
  const app: File = {
    ...build,
    id: "app",
    path: "App Studio/tea/app.json",
    workspace_id: "shop",
    state: "live",
    name: "app.json",
    mime: "application/json",
    size: 100,
    by: "owner",
    created_at: 1,
    updated_at: 1,
  };
  const metadata = { ...app, id: "project", path: "App Studio/tea/project.json" };
  const appRead = { data: app, refetch: vi.fn().mockResolvedValue({ data: app }) };
  const metaRead = { data: metadata, refetch: vi.fn().mockResolvedValue({ data: metadata }) };
  const directory = {
    data: [] as { kind: string; name: string }[],
    refetch: vi.fn().mockResolvedValue({ data: [] }),
  };
  const bp = order();
  files.call.mockImplementation(
    (op: string, input: { check_id?: string; steps?: TestStep[]; source: unknown }) => {
      expect(op).toBe("app_studio.test");
      const saved = bp.checks.find((c) => c.id === input.check_id);
      const run = runInteractionCheck(bp, saved ?? check(input.steps ?? []), build);
      return Promise.resolve({
        slug: build.slug,
        source: input.source,
        status: run.passed ? "passed" : "steps_completed",
        result: {
          check_id: input.check_id ?? null,
          steps: run.steps,
          assertions: run.assertions,
          final_state: run.finalState,
          duration_ms: 1,
        },
      });
    },
  );
  files.get.mockImplementation((op: string, { path }: { path: string }) => {
    if (op === "files.list") return directory;
    expect(op).toBe("files.get");
    return path === metadata.path ? metaRead : appRead;
  });
  const reload = vi.fn().mockResolvedValue(undefined);
  const render = () =>
    act(() =>
      root.render(
        <SavedTests
          blueprint={order()}
          meta={meta}
          build={build}
          app={app}
          metadata={metadata}
          reload={reload}
        />,
      ),
    );
  render();
  const run = () => act(async () => void dispatch(host, button("Run all checks"), "click"));
  await run();
  expect(host.textContent).toContain("Passed");
  expect(appRead.refetch).toHaveBeenCalledOnce();
  expect(metaRead.refetch).toHaveBeenCalledOnce();
  expect(files.call).toHaveBeenCalledWith(
    "app_studio.test",
    {
      slug: "tea",
      source: {
        app: { id: "app", version: 2, sha256: "saved" },
        metadata: { id: "project", version: 2, sha256: "saved" },
      },
      check_id: "check_add_and_count",
    },
    { workspace: "shop" },
  );
  click("Add step");
  await act(async () => void dispatch(host, button("Run sequence"), "click"));
  expect(host.textContent).toContain("Steps completed");
  expect(host.textContent).toContain("No expected result was set.");
  directory.data = [{ kind: "file", name: "project.godot" }];
  render();
  expect(host.textContent).not.toContain("Passed");
  expect(host.textContent).not.toContain("Steps completed");
  directory.data = [];
  render();
  await run();
  expect(host.textContent).toContain("Passed");

  metaRead.data = { ...metadata, id: "replacement" };
  render();
  expect(host.textContent).not.toContain("Passed");
  expect(host.textContent).toContain("Reload latest");
  metaRead.data = metadata;
  render();
  appRead.refetch.mockResolvedValueOnce({ data: { ...app, sha256: "different" } });
  await run();
  expect(host.textContent).toContain("Reload latest");
  expect(host.textContent).not.toContain("Passed");
  await act(async () => void dispatch(host, button("Reload latest"), "click"));
  expect(reload).toHaveBeenCalledOnce();
  metaRead.refetch.mockRejectedValueOnce(new Error("Unavailable"));
  await run();
  expect(host.textContent).not.toContain("Passed");
  expect(host.textContent).toContain("Reload latest");
});

it("distinguishes an earlier build and drops its results when returning to identical content", () => {
  const back = vi.fn();
  act(() =>
    root.render(<TestsPanel blueprint={order()} meta={meta} build={build} onExitHistorical={back} />),
  );
  click("Run all checks");
  expect(host.textContent).toContain("Version 2 from history");
  click("Back to current");
  expect(back).toHaveBeenCalledOnce();
  act(() => root.render(<TestsPanel blueprint={order()} meta={meta} build={build} />));
  expect(host.textContent).not.toContain("Passed");
});

it("offers only relevant shift controls and numbers filtered rows from one", () => {
  const blueprint = starterById("shift-checklist").create("Evening tea shift");
  act(() => root.render(<TestsPanel blueprint={blueprint} meta={meta} build={build} />));
  expect(host.textContent).not.toContain("Increase counter");
  click("Choose an option");
  click("Open");
  click("Add step");
  click("Check or uncheck a row");
  for (const v of ["0", "-1", "3.5", "101"]) {
    type(v);
    expect(button("Add step").attributes.has("disabled")).toBe(true);
  }
  type("1");
  click("Add step");
  click("Run sequence");
  expect(host.textContent).toContain("Checked “Confirm courier pickup slot”");
  expect(host.textContent).toContain("Remaining · 1");
  expect(host.textContent).not.toContain("Passed");
});

it.each([
  {},
  { runtime: null },
  { runtime: 42 },
  { runtime: "" },
  { schemaVersion: 2, runtime: "declarative" },
])("does not assume a supported project from malformed metadata (%j)", (patch) => {
  expect(parseProjectMeta(JSON.stringify({ schemaVersion: 1, slug: "tea", name: "Tea", ...patch })).ok).toBe(
    false,
  );
});

it("refuses a text field that would clear its own list when adding an item", () => {
  const bp = order();
  const field = bp.blocks.find((b) => b.type === "text_input")!;
  field.addToListKey = field.stateKey;
  expect(validateBlueprint(bp).ok).toBe(false);
});

it("does not write a missing value by clicking a radio option already selected by default", () => {
  const bp = order();
  delete bp.initialState.delivery;
  const result = runInteractionCheck(
    bp,
    check(
      [{ kind: "choose", blockId: "delivery_mode", value: "pickup" }],
      [{ kind: "state_equals", stateKey: "delivery", expected: "pickup" }],
    ),
    build,
  );
  expect(result.passed).toBe(false);
  expect(result.finalState.delivery).toBeUndefined();
});
