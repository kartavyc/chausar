import { expect, test } from "./fixtures";
import type { Page } from "@playwright/test";
import type { RoutineRow, WorkflowSchedule, WorkflowView } from "../../src/contracts";
import type { TimezoneReview } from "../../src/engine/ops";

// A context override would own the device clock and prevent a later timezone change.
test.use({
  timezoneId: async ({ browserName: _browser }, provide) => {
    await provide(undefined);
  },
});
test.beforeEach(async ({ page }) => {
  await (
    await watchDeviceClock(page)
  )("Europe/Paris");
});

const doRead = { op: "objects.query", input: { type: "customer" } };
const calendar = "/routines?show=week";
const reviewTitle = "Device time zone changed";
const definition = (schedule: WorkflowSchedule, result = "Live proof") => ({
  nodes: [
    {
      id: "clock",
      kind: "trigger",
      config: { on: "schedule", schedule, catch_up: "skip", skip_if_running: true },
    },
    { id: "done", kind: "end", config: { result } },
  ],
  edges: [{ from: "clock", to: "done" }],
});

function weekRequests(page: Page, workspace: string) {
  const calls: number[] = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) => {
      const call = JSON.parse(String(payload));
      if (call.op === "routines.week" && call.workspace === workspace) calls.push(call.input.from);
    }),
  );
  return calls;
}

const deviceClocks = new WeakMap<Page, (zone: string) => Promise<void>>();
async function watchDeviceClock(page: Page) {
  const active = deviceClocks.get(page);
  if (active) return active;
  const session = await page.context().newCDPSession(page);
  const change = async (timezoneId: string) => {
    await session.send("Emulation.setTimezoneOverride", { timezoneId });
    await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  };
  deviceClocks.set(page, change);
  return change;
}

function nextSpringSunday() {
  for (let year = new Date().getUTCFullYear(); ; year++) {
    const first = new Date(Date.UTC(year, 2, 1));
    const sunday = new Date(Date.UTC(year, 2, 8 + ((7 - first.getUTCDay()) % 7)));
    if (sunday.getTime() > Date.now() + 14 * 86_400_000) return sunday.toISOString().slice(0, 10);
  }
}

test("inspect a busy week by keyboard, switch clocks and schedule only the reviewed day", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Weekly desk");
  for (const [i, title] of ["Lead review", "Brief", "Send notes", "Late payments"].entries()) {
    await app.call(
      "routines.save",
      {
        title,
        schedule: { cron: `30 ${8 + i * 2} * * *` },
        do: doRead,
      },
      ws,
    );
  }
  const { id } = (await app.call(
    "workflows.save",
    { title: "Saturday proof", definition: definition({ cron: "0 10 * * SAT" }) },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id }, ws);
  const calls = weekRequests(page, ws);
  await app.open(page, "/routines", ws);
  await page.getByRole("radio", { name: "Week", exact: true }).click();
  const days = page.getByRole("group", { name: "Choose a day" });
  await expect(days.getByRole("button")).toHaveCount(7);
  await expect.poll(() => calls.length).toBe(1);
  await page.getByRole("button", { name: "Next week", exact: true }).click();
  const mon = days.getByRole("button", { name: /Monday.*4 events/ });
  await expect(mon).toBeVisible();
  await mon.press("ArrowRight");
  const tue = days.getByRole("button", { name: /Tuesday.*4 events/ });
  await expect(tue).toBeFocused();
  await expect(tue).toHaveAttribute("aria-pressed", "true");
  const agenda = page.getByRole("list", { name: /Tuesday/ });
  await expect(agenda.getByRole("listitem")).toHaveCount(4);
  await expect(agenda.getByText("Scheduled").filter({ visible: true })).toHaveCount(4);
  await expect(tue.getByText("+2 more")).toBeVisible();
  await expect(days.getByRole("button", { name: /Saturday.*5 events/ })).toBeVisible();
  await tue.press("End");
  const sun = days.getByRole("button", { name: /Sunday.*4 events/ });
  await expect(sun).toBeFocused();
  await sun.press("ArrowLeft");
  await expect(page.getByRole("list", { name: /Saturday/ }).getByText("Saturday proof")).toBeVisible();
  await days.getByRole("button", { name: /Saturday.*5 events/ }).press("Home");
  await expect(mon).toBeFocused();
  await mon.press("ArrowRight");
  await expect(tue).toBeFocused();
  expect(calls).toHaveLength(2);
  expect(calls[1]! - calls[0]!).toBe(7 * 86_400_000);

  await page.screenshot({ path: info.outputPath("week.png") });
  await page.getByRole("button", { name: "Show my time" }).click();
  await expect(page.getByText("Device time · Europe/Paris")).toBeVisible();
  await expect(agenda.getByRole("listitem")).toHaveCount(4);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("phone.png") });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.getByRole("button", { name: "Add on this day" }).click();
  const editor = page.getByRole("dialog", { name: "New routine" });
  const at = await editor.locator('input[type="datetime-local"]').inputValue();
  expect(new Date(at + "Z").getUTCDay()).toBe(2);
  expect(at).toMatch(/T09:00$/);
  await expect(editor.getByText("Scheduled in Europe/Paris")).toBeVisible();
  await editor.getByLabel("What to do").fill("Review interview notes.");
  const list = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  expect(await list()).toHaveLength(4);
  await editor.getByRole("button", { name: "Save", exact: true }).click();
  await expect(page).toHaveURL(/panel=routine/);
  expect((await list()).find((r) => r.schedule.at === at)?.schedule.timezone).toBe("Europe/Paris");
});

test("browse empty weeks in either direction and return to today", async ({ app, page }) => {
  const ws = await app.workspace("Empty calendar");
  await app.open(page, "/routines?show=week", ws);
  const days = page.getByRole("group", { name: "Choose a day" });
  await expect(page.getByText("No individual events on this day.")).toBeVisible();
  await page.getByRole("button", { name: "Previous week" }).click();
  await expect(days.locator('[aria-current="date"]')).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Add on this day" })).toHaveCount(0);
  await days.getByRole("button").first().press("ArrowLeft");
  await expect(days.getByRole("button").last()).toBeFocused();
  await page.getByRole("button", { name: "Today", exact: true }).click();
  await expect(days.locator('[aria-current="date"]')).toHaveAttribute("aria-pressed", "true");
});

test("keeping the old clock in Hindi survives focus and reopening the calendar", async ({ app, page }) => {
  const ws = await app.workspace("परिवहन");
  await app.call("workspaces.update", { id: ws, timezone: "Europe/Paris" }, ws);
  const { id } = (await app.call(
    "routines.save",
    { title: "सुबह की सूची", schedule: { at: nextSpringSunday() + "T02:30" }, do: doRead },
    ws,
  )) as RoutineRow;
  const read = () => app.call("routines.get", { id }, ws);
  const before = await read();
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  const setZone = await watchDeviceClock(page);
  await app.open(page, calendar, ws);
  const prompt = page.getByRole("region", { name: "डिवाइस का समय क्षेत्र बदल गया" });
  await expect(page.getByRole("button", { name: "मेरा समय देखें" })).toHaveCount(0);
  await expect(page.getByText("कार्यक्षेत्र का समय · Europe/Paris")).toBeVisible();
  await expect(page.getByText("इस दिन कोई अलग काम तय नहीं है।")).toBeVisible();
  await expect(prompt).toHaveCount(0);
  await setZone("America/New_York");
  await expect(prompt.getByText("सुबह की सूची")).toBeVisible();
  expect(await read()).toEqual(before);
  await prompt.getByRole("button", { name: "मौजूदा समय रखें" }).click();
  await expect(prompt).toHaveCount(0);
  await setZone("America/New_York");
  await page.reload();
  await expect(page.getByRole("button", { name: "मेरा समय देखें" })).toBeVisible();
  await expect(prompt).toHaveCount(0);
  expect(await read()).toEqual(before);
});

test("moving only the reviewed workspace schedules keeps wall time, fixed dates and workflow drafts", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Dispatch desk");
  const other = await app.workspace("Another desk");
  await app.call("workspaces.update", { id: ws, timezone: "Europe/Paris" }, ws);
  const sunday = nextSpringSunday();
  const at = sunday + "T02:30";
  const oldZone = "Europe/Paris";
  const newZone = "America/New_York";
  const save = (title: string, schedule: WorkflowSchedule, workspace = ws, extra?: object) =>
    app.call("routines.save", { title, schedule, do: doRead, ...extra }, workspace) as Promise<RoutineRow>;
  const read = (id: string, workspace = ws) =>
    app.call("routines.get", { id }, workspace) as Promise<RoutineRow>;

  const reminder = await save("Dispatch reminder", { at }, ws, { quiet: true });
  const interval = await save("Interval check", { every: "1w", timezone: oldZone });
  const fixed = await save("Fixed moment", { at: sunday + "T14:00:00Z", timezone: oldZone });
  const elsewhere = await save("Other time zone", { at, timezone: "Asia/Tokyo" });
  const outside = await save("Another workspace reminder", { at, timezone: oldZone }, other);
  const config: WorkflowSchedule = { at: sunday + "T09:00", timezone: oldZone };
  const { id } = (await app.call(
    "workflows.save",
    { title: "Check dispatch proofs", definition: definition(config) },
    ws,
  )) as { id: string };
  await app.call("workflows.publish", { id }, ws);
  await app.call("workflows.save", { id, definition: definition(config, "Unpublished proof") }, ws);
  const workflow = (version?: number) =>
    app.call("workflows.get", { id, version }, ws) as Promise<WorkflowView>;
  const draft = await workflow();
  const change = { from: oldZone, to: newZone };
  const preview = async () =>
    (
      (await app.call(
        "routines.week",
        { from: Date.now(), days: 7, device_timezone_change: change },
        ws,
      )) as {
        timezone_review: TimezoneReview;
      }
    ).timezone_review;
  const stale = await preview();

  const setZone = await watchDeviceClock(page);
  await app.open(page, calendar, ws);
  await expect(page.getByText("Workspace time · Europe/Paris")).toBeVisible();
  await expect(page.getByText("No individual events on this day.")).toBeVisible();
  const review = page.getByRole("region", { name: reviewTitle });
  await expect(review).toHaveCount(0);
  await setZone(newZone);
  await expect(review.getByRole("listitem")).toHaveCount(2);
  await expect(review.getByText(reminder.title)).toBeVisible();
  await expect(review.getByText("Check dispatch proofs")).toBeVisible();
  expect((await read(reminder.id)).next_at).toBe(reminder.next_at);
  expect((await workflow()).next_at).toBe(draft.next_at);

  await expect(
    app.call("routines.move_timezone", { change, revision: stale.revision }, other),
  ).rejects.toThrow("The schedules changed");
  await save("Reviewed dispatch reminder", { at }, ws, { id: reminder.id, quiet: true });
  await expect(app.call("routines.move_timezone", { change, revision: stale.revision }, ws)).rejects.toThrow(
    "The schedules changed",
  );
  await expect(review.getByText("Reviewed dispatch reminder")).toBeVisible();
  await review.getByRole("button", { name: "Move schedules" }).click();
  await expect(review).toHaveCount(0);

  expect(await read(reminder.id)).toMatchObject({
    quiet: true,
    schedule: { at, timezone: newZone },
    next_at: Date.parse(sunday + "T07:00:00Z"),
  });
  for (const original of [interval, fixed, elsewhere]) {
    expect(await read(original.id)).toMatchObject({ schedule: original.schedule, next_at: original.next_at });
  }
  expect(await read(outside.id, other)).toMatchObject({
    schedule: outside.schedule,
    next_at: outside.next_at,
  });
  const saved = await workflow();
  expect(saved.definition).toEqual(draft.definition);
  expect(saved.unpublished).toBe(true);
  const live = await workflow(saved.live_version!);
  expect(live.definition.nodes?.[0]?.config).toMatchObject({
    on: "schedule",
    schedule: { ...config, timezone: newZone },
    catch_up: "skip",
    skip_if_running: true,
  });
  expect(live.next_at).toBe(Date.parse(sunday + "T13:00:00Z"));
  await expect(page.getByText("Workspace time · Europe/Paris")).toBeVisible();
  await page.reload();
  await expect(page.getByRole("button", { name: "Show my time" })).toBeVisible();
  await expect(review).toHaveCount(0);
});
