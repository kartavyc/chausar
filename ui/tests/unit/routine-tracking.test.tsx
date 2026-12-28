import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { RoutineRow } from "@/contracts";
import { EditRoutine } from "@/features/routines/edit";
import { trackingProblem } from "@/features/routines/tracked-items";
import { said } from "@/i18n/said";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const save = vi.hoisted(() => vi.fn());
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutateAsync: save }),
  useHas: () => false,
  useHasAll: () => false,
  useOp: () => ({}),
  useOperations: () => ({}),
  useWorkspace: () => ({ id: "ws_stock", timezone: "UTC" }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => true }));
vi.mock("@/features/workflows/names", () => ({ useNames: () => ({ team: [] }) }));
vi.mock("@/features/workflows/schedule", async (original) => ({
  ...(await original<typeof import("@/features/workflows/schedule")>()),
  ScheduleEditor: () => null,
}));
vi.mock("@/features/workflows/values", async (original) => ({
  ...(await original<typeof import("@/features/workflows/values")>()),
  ValueField: ({ label, onChange }: { label: string; onChange: (value: string) => void }) => (
    <button onClick={() => onChange(label === "Field" ? "state" : "ready")}>{label}</button>
  ),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Segmented: () => null,
  Switch: () => null,
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <>
      {children}
      {actions}
    </>
  ),
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  }) =>
    options.map(({ value, label }) => (
      <button key={value} onClick={() => onChange(value)}>
        {label}
      </button>
    )),
  Input: (props: { "aria-label"?: string; onChange: (e: { target: { value: string } }) => void }) => (
    <button onClick={() => props.onChange({ target: { value: "state" } })}>{props["aria-label"]}</button>
  ),
}));

const routine: RoutineRow = {
  id: "rtn_stock",
  workspace_id: "ws_stock",
  state: "paused",
  title: "Stock",
  failures: 0,
  schedule: { every: "1h" },
  when: "Hourly",
  do: { prompt: "Review stock." },
  check: { query: { type: "stock" }, only_if: "changed" },
  hash: "stock",
  revision: "revision",
  created_at: 1,
  updated_at: 2,
  reads: [],
  waits: [],
};

const initial = prefs.get();
afterEach(() => {
  prefs.set(initial);
  vi.unstubAllGlobals();
  save.mockReset();
});

it("validates the item keys and repeating schedule in both languages", () => {
  expect(trackingProblem({ track: ["id"] }, false)).toBeUndefined();
  expect(trackingProblem({ track: ["id", "fields.status"] }, false)).toBeUndefined();
  expect(trackingProblem({ track: ["id", "id"] }, false)).toContain("4 different fields");
  expect(trackingProblem({ track: ["id", "fields..status"] }, false)).toContain("100 characters");
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(trackingProblem({ track: ["id"] }, true)).toContain("दोहराने");
  expect(said("The check found too many items.")).toContain("जाँच");
});

it("saves a tracked record check with its condition and removes both when switching back", async () => {
  const page = new Document();
  const view = Object.assign(new EventTarget(), {
    document: page,
    HTMLIFrameElement: class {},
    setTimeout,
    clearTimeout,
  });
  page.defaultView = view;
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", page);
  vi.stubGlobal("getComputedStyle", () => ({ lineHeight: "16px" }));
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const click = async (name: string) => {
    const [target] = host.find((node) => node.tagName === "BUTTON" && node.textContent === name);
    expect(target, name).toBeDefined();
    await act(() => void dispatch(host, target!, "click", { button: 0 }));
  };
  try {
    await act(() =>
      root.render(
        <TipProvider>
          <EditRoutine routine={routine} onClose={() => {}} onSaved={() => {}} />
        </TipProvider>,
      ),
    );
    await click("An item is new or updated");
    await click("Add a field to compare");
    await click("Save");
    expect(save).not.toHaveBeenCalled();
    await click("Field to compare 1");
    await click("Add a check");
    await click("Field");
    await click("Compare with");
    await click("Save");
    expect(save).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        expected: routine.revision,
        paused: true,
        check: {
          query: { type: "stock" },
          only_if: "matches",
          track: ["id", "state"],
          where: [{ field: "state", op: "eq", value: "ready" }],
        },
      }),
    );
    await click("It is different from last time");
    await click("Save");
    expect(save.mock.calls[1]?.[0].check).toEqual(routine.check);
  } finally {
    await act(() => root.unmount());
  }
});
