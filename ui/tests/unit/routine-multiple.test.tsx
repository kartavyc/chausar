import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import type { WorkflowSchedule } from "@/contracts";
import { whenOf } from "@/features/routines/words";
import { ScheduleEditor, partsOf, scheduleOf, scheduleProblem } from "@/features/workflows/schedule";
import { TipProvider } from "@/kit";
import { prefs } from "@/kit/prefs";
import { Document, dispatch } from "./fake-dom";

const preview = vi.hoisted(() => vi.fn(() => ({})));
vi.mock("@/engine", async (original) => ({
  ...(await original<typeof import("@/engine")>()),
  useOp: preview,
  useWorkspace: () => ({ timezone: "Asia/Kolkata" }),
}));
vi.mock("@/kit", async (original) => ({
  ...(await original<typeof import("@/kit")>()),
  Select: ({ value }: { value: string }) => <span>{value}</span>,
}));

const original = prefs.get();
afterEach(() => {
  prefs.set(original);
  vi.unstubAllGlobals();
});

it("keeps each ordinary cadence editable through the existing schedule controls", () => {
  const crons = ["25 8 * * 1-5", "45 16 * * 1,4", "10 19 22 * *", "15 9 * * *"];
  expect(crons.map((cron) => scheduleOf(partsOf({ cron })).cron)).toEqual(crons);
  expect(scheduleProblem({ crons })).toBeUndefined();
});

it("keeps malformed times editable as typed and validates blank and oversized entries", () => {
  for (const cron of ["0 24 * * *", "60 4 * * *", "25 8 * * 8"]) expect(partsOf({ cron }).mode).toBe("cron");
  for (const schedule of [{ at: "" }, { every: " " }, { crons: [] }])
    expect(scheduleProblem(schedule)).toBe("Enter a schedule.");
  prefs.set((p) => ({ ...p, language: "hi" }));
  for (const schedule of [{ cron: "अ".repeat(86) }, { crons: ["0 9 * * *", "x".repeat(257)] }])
    expect(scheduleProblem(schedule)).toBe("हर क्रॉन एक्सप्रेशन को 256 बाइट या उससे कम में लिखें।");
});

it("explains an invalid monthly date or missing entry even when the other cadence is valid", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(scheduleProblem({ crons: ["0 9 * * 1-5", "0 17 0 * *"] })).toBe("1 से 31 के बीच की तारीख चुनें।");
  expect(scheduleProblem({ crons: ["0 9 * * 1-5", " "] })).toBe("समय-सारणी भरें।");
});

it("localizes ordinary cadences in order and preserves the engine wording for an advanced cadence", () => {
  prefs.set((p) => ({ ...p, language: "hi" }));
  expect(
    whenOf({
      schedule: { crons: ["15 8 * * 1-5", "30 16 * * MON-FRI/2", "0 18 22 * *"] },
      when: "Weekdays at 08:15 · Every other weekday at 16:30 · On day 22 of every month at 18:00",
    }),
  ).toBe("सोमवार से शुक्रवार 08:15 बजे · Every other weekday at 16:30 · हर महीने की 22 तारीख को 18:00 बजे");
});

it("previews the edited schedules in order and returns to a single cron after removal", async () => {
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
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = page.createElement("div");
  page.body.appendChild(host);
  const root = createRoot(host as unknown as HTMLElement);
  const timezone = "America/New_York";
  const originalCron = "25 8 * * 1";
  const click = async (name: string) => {
    const [button] = host.find(
      (el) => el.tagName === "BUTTON" && (el.getAttribute("aria-label") ?? el.textContent) === name,
    );
    expect(button, name).toBeDefined();
    await act(async () => void dispatch(host, button!, "click", { button: 0 }));
  };
  let restore!: (value: WorkflowSchedule) => void;
  function Editor() {
    const [schedule, setSchedule] = useState<WorkflowSchedule>({ cron: originalCron, timezone });
    restore = setSchedule;
    return (
      <ScheduleEditor allowMultiple value={{ ...schedule, routine_id: "test" }} onChange={setSchedule} />
    );
  }
  try {
    await act(async () =>
      root.render(
        <TipProvider>
          <Editor />
        </TipProvider>,
      ),
    );
    await click("Add schedule");
    expect(preview).toHaveBeenLastCalledWith("routines.schedule_preview", {
      crons: [originalCron, "0 17 * * *"],
      timezone,
      routine_id: "test",
    });
    await click("Thu");
    expect(preview).toHaveBeenLastCalledWith("routines.schedule_preview", {
      crons: ["25 8 * * 1,4", "0 17 * * *"],
      timezone,
      routine_id: "test",
    });
    await click("Remove schedule 1");
    expect(preview).toHaveBeenLastCalledWith("routines.schedule_preview", {
      cron: "0 17 * * *",
      timezone,
      routine_id: "test",
    });
    expect(host.find((el) => el.tagName === "SPAN" && el.textContent === "day")).toHaveLength(1);
    // Undo and restoring a version replace the schedule outside the controls.
    await act(() => restore({ crons: [originalCron, "15 9 22 * *"], timezone }));
    for (const mode of ["week", "month"])
      expect(host.find((el) => el.tagName === "SPAN" && el.textContent === mode)).toHaveLength(1);
    await click("Remove schedule 1");
    expect(preview).toHaveBeenLastCalledWith("routines.schedule_preview", {
      cron: "15 9 22 * *",
      timezone,
      routine_id: "test",
    });
  } finally {
    await act(() => root.unmount());
  }
});
