import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import type { RoutineLog, RoutineRow, WorkflowRunView, WorkflowSchedule } from "@/contracts";
import { EditRoutine } from "@/features/routines/edit";
import {
  fileWatchMissingNote,
  fileWatchPathProblem,
  fileWatchPaths,
  fileWatchReason,
  fileWatchRunReason,
} from "@/features/routines/file-watch";
import { RunOrigin } from "@/features/workflows/run-origin";
import type { Names } from "@/features/workflows/names";
import { said } from "@/i18n/said";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const server = vi.hoisted(() => ({ owner: true, supportsWatch: true, replacements: false, save: vi.fn() }));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useAction: () => ({ mutateAsync: server.save }),
  useHas: () => false,
  useHasAll: () => false,
  useOp: () => ({}),
  useOperations: () => ({
    data: new Map(
      server.supportsWatch
        ? [
            [
              "files.watch_paths",
              server.replacements
                ? { input_schema: { properties: { include_replacements: { type: "boolean" } } } }
                : {},
            ],
          ]
        : [],
    ),
  }),
  useWorkspace: () => ({ id: "ws_stock", timezone: "UTC" }),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => server.owner, useCan: () => () => false }));
vi.mock("@/features/workflows/names", () => ({
  useNames: () => ({ team: [{ id: "ag_stock", name: "Stock", state: "active", dir: "Agents/Stock" }] }),
}));
vi.mock("@/features/workflows/schedule", async (original) => ({
  ...(await original<typeof import("@/features/workflows/schedule")>()),
  ScheduleEditor: ({ onChange }: { onChange: (schedule: WorkflowSchedule) => void }) => (
    <button onClick={() => onChange({ at: "2099-01-01T09:00:00Z" })}>Use one-time schedule</button>
  ),
}));
vi.mock("@/features/routines/check-dates", () => ({ CheckDates: () => null }));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Dialog: ({ children, actions }: { children: ReactNode; actions: ReactNode }) => (
    <div>
      {children}
      {actions}
    </div>
  ),
  Segmented: () => null,
  Select: ({
    options,
    onChange,
  }: {
    options: { value: string; label: string }[];
    onChange: (v: string) => void;
  }) =>
    options.map(({ value, label }) => (
      <button key={value} onClick={() => onChange(value)}>
        {label}
      </button>
    )),
  Switch: ({
    label,
    checked,
    hint,
    onChange,
  }: {
    label: string;
    checked: boolean;
    hint?: string;
    onChange: (value: boolean) => void;
  }) =>
    label.startsWith("Also detect") ? (
      <>
        <button onClick={() => onChange(!checked)}>{label}</button>
        {hint}
      </>
    ) : (
      <button onClick={() => onChange(true)}>Look first</button>
    ),
}));

const initialPrefs = prefs.get();
afterEach(() => {
  prefs.set(initialPrefs);
  server.owner = server.supportsWatch = true;
  server.replacements = false;
  server.save.mockReset();
  vi.unstubAllGlobals();
});

const saved: RoutineRow = {
  id: "rtn_stock",
  workspace_id: "ws_stock",
  state: "paused",
  title: "Watch stock sheets",
  failures: 0,
  schedule: { crons: ["0 9 * * *", "0 17 * * 1-5"], timezone: "Asia/Kolkata" },
  when: "Twice a day",
  do: { agent_id: "ag_stock", prompt: "Review the stock sheets." },
  check: {
    op: "files.watch_paths",
    input: { agent_id: "ag_stock", paths: ["Incoming", "Reports/stock.md"] },
    only_if: "changed",
  },
  hash: "stock-hash",
  revision: "stock-revision",
  created_at: 1,
  updated_at: 2,
  reads: [],
  waits: [],
};

async function inEditor(
  run: (ui: {
    draw: (routine?: RoutineRow) => Promise<void>;
    find: (label: string) => ReturnType<Document["createElement"]> | undefined;
    click: (label: string) => Promise<void>;
    text: () => string;
  }) => Promise<void>,
) {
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
  const find = (label: string) =>
    host.find((node) => node.tagName === "BUTTON" && node.textContent === label)[0];
  try {
    await run({
      draw: async (routine) => {
        await act(() =>
          root.render(
            <TipProvider>
              <EditRoutine routine={routine} onSaved={() => {}} onClose={() => {}} />
            </TipProvider>,
          ),
        );
      },
      find,
      click: async (label) => {
        const button = find(label);
        expect(button, label).toBeDefined();
        await act(() => void dispatch(host, button!, "click", { button: 0 }));
      },
      text: () => host.textContent,
    });
  } finally {
    await act(() => root.unmount());
  }
}

it("parses relative paths one per line and enforces the count, syntax and uniqueness", () => {
  expect(fileWatchPaths(" Incoming \r\n\r\nCafe\u0301/stock sheet.md\r\n ")).toEqual([
    "Incoming",
    "Café/stock sheet.md",
  ]);
  expect(fileWatchPathProblem(["Incoming", "Café/stock sheet.md"])).toBeUndefined();
  expect(fileWatchPathProblem([])).toContain("1 and 20");
  const twenty = Array.from({ length: 20 }, (_, i) => `stock-${i}.txt`);
  expect(fileWatchPathProblem(twenty)).toBeUndefined();
  expect(fileWatchPathProblem([...twenty, "extra.txt"])).toContain("1 and 20");
  expect(fileWatchPathProblem(["Incoming", "incoming"])).toBe("Enter each path once.");
  for (const path of [
    "/Incoming",
    "../Incoming",
    "Inside/../Incoming",
    "./Incoming",
    "C:/Incoming",
    "C:\\Incoming",
    "Inside//Incoming",
    "Incoming/",
    "~/Incoming",
  ])
    expect(fileWatchPathProblem([path]), path).toContain("inside the agent’s folder");
});

it("requires an explicit agent even with a single eligible agent, then saves the check with its agent and schedules", async () => {
  await inEditor(async (ui) => {
    await ui.draw({
      ...saved,
      check: { ...saved.check, input: { paths: ["Incoming"] } },
      do: { prompt: "Review the stock sheets." },
    });
    expect(ui.find("Save")?.getAttribute("aria-disabled")).toBe("true");
    await ui.click("Stock");
    expect(ui.find("Save")?.getAttribute("aria-disabled")).toBeNull();
    await ui.click("Save");
    expect(server.save).toHaveBeenCalledExactlyOnceWith(
      expect.objectContaining({
        expected: saved.revision,
        paused: true,
        schedule: saved.schedule,
        do: saved.do,
        check: {
          op: "files.watch_paths",
          input: { agent_id: "ag_stock", paths: ["Incoming"] },
          only_if: "changed",
        },
      }),
    );
    await ui.click("Use one-time schedule");
    expect(ui.text()).toContain("Choose a repeating schedule to watch files or folders.");
    expect(ui.find("Save")?.getAttribute("aria-disabled")).toBe("true");
  });
});

it.each(["older server", "teammate"])(
  "hides file-watch selection with access limited by %s",
  async (without) => {
    if (without === "older server") server.supportsWatch = false;
    else server.owner = false;
    await inEditor(async (ui) => {
      await ui.draw();
      await ui.click("Look first");
      expect(ui.find("Files or folders")).toBeUndefined();
      expect(ui.find("Something else")).toBeDefined();
    });
  },
);

it("hides saved paths and blocks saving after the server stops offering file checks", async () => {
  await inEditor(async (ui) => {
    await ui.draw(saved);
    expect(ui.text()).toContain("Paths to watch");
    server.supportsWatch = false;
    await ui.draw(saved);
    expect(ui.text()).not.toContain("Paths to watch");
    expect(ui.text()).toContain("File checks are unavailable to you on this server.");
    await ui.click("Save");
    expect(server.save).not.toHaveBeenCalled();
  });
});

it("keeps the relative path intact in a Hindi missing-file error", () => {
  prefs.set({ ...initialPrefs, language: "hi" });
  expect(fileWatchMissingNote("Missing files or folders: 14 November.")).toBe(
    "ये फ़ाइलें या फ़ोल्डर नहीं मिले। 14 November",
  );
  expect(said("Missing files or folders: Reports/stock.md.")).toBe(
    "ये फ़ाइलें या फ़ोल्डर नहीं मिले। Reports/stock.md",
  );
});

it("enables replacement checks on new selections when supported and keeps the original baseline on edits", async () => {
  server.replacements = true;
  const label = "Also detect file replacements and empty folder changes";
  await inEditor(async (ui) => {
    await ui.draw(saved);
    await ui.click("Save");
    expect(server.save.mock.lastCall?.[0].check.input).toEqual(saved.check?.input);
    await ui.click(label);
    expect(ui.text()).toContain("The next check will record a new starting point");
    await ui.click("Save");
    expect(server.save.mock.lastCall?.[0].check.input).toEqual({
      ...saved.check?.input,
      include_replacements: true,
    });
  });
  await inEditor(async (ui) => {
    const enhanced = {
      ...saved,
      check: { ...saved.check!, input: { ...saved.check?.input, include_replacements: true } },
    };
    await ui.draw(enhanced);
    await ui.click("Save");
    expect(server.save.mock.lastCall?.[0].check.input).toEqual(enhanced.check.input);
    server.replacements = false;
    await ui.draw(enhanced);
    expect(ui.text()).toContain("File checks are unavailable to you on this server.");
    await ui.click("Save");
    expect(server.save).toHaveBeenCalledTimes(3);
  });
});

it("attributes only real scheduled file changes and keeps the original cause in both languages after edits", () => {
  const log: RoutineLog = {
    id: 1,
    routine_id: saved.id,
    run_id: "first",
    due_at: 1,
    at: 1,
    source: "schedule",
    outcome: "done",
    provenance: { by: "system:routines", schedule: saved.schedule, revision: saved.revision },
  };
  const run = {
    id: "first",
    routine_id: saved.id,
    root_run_id: "first",
    mode: "live",
    cause: { source: "schedule", by: "system:routines" },
    routine_log: log,
    input: { file_mark: "a".repeat(64) },
  } as WorkflowRunView;
  const reason = "A scheduled check found a change in the watched files or folders.";
  expect(fileWatchReason(saved, log)).toBe(reason);
  expect(fileWatchRunReason(run)).toBe(reason);
  const opened = () => renderToStaticMarkup(<RunOrigin run={run} names={{} as Names} />);
  expect(opened()).toContain(reason);
  server.owner = false;
  expect(opened()).not.toContain(reason);
  server.owner = true;
  expect(fileWatchReason({ ...saved, revision: "different" }, log)).toBeUndefined();
  expect(fileWatchReason(saved, { ...log, run_id: null, outcome: "skipped" })).toBeUndefined();
  for (const source of ["manual", "test", "agent", "workflow"]) {
    expect(fileWatchReason(saved, { ...log, source })).toBeUndefined();
    expect(fileWatchRunReason({ ...run, routine_log: { ...log, source } })).toBeUndefined();
  }
  expect(fileWatchRunReason({ ...run, input: { check: { file_mark: "a".repeat(64) } } })).toBeUndefined();
  expect(fileWatchRunReason({ ...run, root_run_id: "other" })).toBeUndefined();
  expect(fileWatchRunReason({ ...run, routine_id: "other" })).toBeUndefined();
  expect(fileWatchRunReason({ ...run, mode: "dry" })).toBeUndefined();
  prefs.set({ ...initialPrefs, language: "hi" });
  expect(fileWatchRunReason(run)).toBe("तय समय पर जाँच में चुनी हुई फ़ाइलों या फ़ोल्डरों में बदलाव मिला।");
  expect(fileWatchReason(saved, log)).toBe(fileWatchRunReason(run));
  expect(opened()).toContain("तय समय पर जाँच में चुनी हुई फ़ाइलों या फ़ोल्डरों में बदलाव मिला।");
});
