import type { RoutinePreview, RoutineRow, SchedulePreview } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("create and edit one routine with independent repeating times", async ({ app, page }) => {
  const ws = await app.workspace("Paper parcel desk");
  const zone = "Asia/Kolkata";
  await app.call("workspaces.update", { id: ws, timezone: zone }, ws);
  await app.open(page, "/routines", ws);
  await page
    .getByRole("heading", { name: "Routines", level: 1 })
    .locator("..")
    .getByRole("button", { name: "New routine", exact: true })
    .click();
  const editor = page.getByRole("dialog", { name: "New routine" });
  await editor.getByLabel("What to do").fill("Tally the paper parcel slips.");
  await editor.getByRole("combobox", { name: "When" }).click();
  await page.getByRole("option", { name: "On weekdays" }).click();
  await editor.getByLabel("At", { exact: true }).fill("08:25");
  await expect(editor.getByRole("group", { name: "Schedule 1" })).toHaveCount(0);
  await editor.getByRole("button", { name: "Add schedule" }).click();

  const first = editor.getByRole("group", { name: "Schedule 1" });
  const second = editor.getByRole("group", { name: "Schedule 2" });
  await expect(first.getByLabel("At", { exact: true })).toHaveValue("08:25");
  await second.getByRole("combobox", { name: "When" }).click();
  await page.getByRole("option", { name: "Every month" }).click();
  await second.getByLabel("At", { exact: true }).fill("16:45");
  await second.getByLabel("On day").fill("32");
  const submit = editor.getByRole("button", { name: "Save", exact: true });
  await expect(editor.getByRole("alert")).toContainText("Choose a day from 1 to 31.");
  await expect(submit).toBeDisabled();
  const next = editor.getByRole("list", { name: "Next scheduled times" }).getByRole("listitem");
  await expect(next).toHaveCount(0);
  await second.getByLabel("On day").fill("22");
  await expect(editor.getByText(/All schedules use the workspace time zone/)).toBeVisible();
  await expect(editor.getByText(/the routine runs once/)).toBeVisible();
  const schedule: RoutinePreview = { crons: ["25 8 * * 1-5", "45 16 22 * *"] };
  const upcoming = (await app.call("routines.schedule_preview", schedule, ws)) as SchedulePreview;
  // Format the engine timestamps using the browser's locale data, which can
  // differ from Node's for the day period and punctuation.
  const dates = await page.evaluate(
    ({ times, zone }) => {
      const format = new Intl.DateTimeFormat("en-IN", {
        dateStyle: "full",
        timeStyle: "short",
        timeZone: zone,
      });
      return times.map((at) => format.format(at));
    },
    { times: upcoming.next, zone },
  );
  await expect(next).toHaveText(dates);
  await expect(editor.getByLabel("Cron expression")).toHaveCount(0);
  await submit.click();
  await expect(editor).toBeHidden();
  const list = async () => (await app.call("routines.list", {}, ws)) as RoutineRow[];
  const rows = await list();
  expect(rows).toHaveLength(1);
  expect(rows[0]?.schedule).toMatchObject(schedule);
  expect(rows[0]?.schedule.cron).toBeFalsy();

  await page.reload();
  await page.getByRole("button", { name: "Change", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Change the routine" });
  const weekdays = edit.getByRole("group", { name: "Schedule 1" });
  const monthly = edit.getByRole("group", { name: "Schedule 2" });
  await expect(weekdays.getByRole("combobox", { name: "When" })).toHaveText("On weekdays");
  await expect(monthly.getByRole("combobox", { name: "When" })).toHaveText("Every month");
  await expect(monthly.getByLabel("On day")).toHaveValue("22");
  await edit.getByRole("button", { name: "Remove schedule 1" }).click();
  await expect(edit.getByRole("group", { name: "Schedule 2" })).toHaveCount(0);
  await expect(edit.getByLabel("At", { exact: true })).toHaveValue("16:45");
  await expect(edit.getByLabel("On day")).toHaveValue("22");
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  const remaining = await list();
  expect(remaining).toHaveLength(1);
  expect(remaining[0]?.id).toBe(rows[0]?.id);
  expect(remaining[0]?.schedule.cron).toBe("45 16 22 * *");
  expect(remaining[0]?.schedule.crons).toBeFalsy();
});

test("show ordered times and the saved time zone in the Hindi editor", async ({ app, page }) => {
  const ws = await app.workspace("Sample returns desk");
  await app.call("workspaces.update", { id: ws, timezone: "Europe/Paris" }, ws);
  const schedule = { crons: ["10 9 * * *", "45 14 * * 1-5"], timezone: "America/New_York" };
  const row = (await app.call(
    "routines.save",
    { title: "डिब्बों की गिनती", paused: true, schedule, do: { prompt: "खाली डिब्बे गिनें।" } },
    ws,
  )) as RoutineRow;
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/routines?open=" + row.id, ws);
  await expect(page.getByText("हर दिन 09:10 बजे · सोमवार से शुक्रवार 14:45 बजे").first()).toBeVisible();
  await page.getByRole("button", { name: "बदलें", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "नियमित काम बदलें" });
  await expect(editor.getByText(/समय America\/New_York के अनुसार/)).toBeVisible();
  await expect(editor.getByText(/सहेजे गए समय क्षेत्र के अनुसार/)).toBeVisible();
  const next = editor.getByRole("list", { name: "आगे के तय समय" }).getByRole("listitem");
  await expect(next).toHaveCount(5);
  await expect(next.filter({ hasText: /9:10/ }).first()).toBeVisible();
  await expect(next.filter({ hasText: /2:45/ }).first()).toBeVisible();
  await editor.getByRole("group", { name: "समय-सारणी 2" }).getByLabel("समय", { exact: true }).fill("15:45");
  await editor.getByRole("button", { name: "सहेजें", exact: true }).click();
  await expect(editor).toBeHidden();
  const saved = (await app.call("routines.get", { id: row.id }, ws)) as RoutineRow;
  expect(saved.schedule).toMatchObject({ ...schedule, crons: ["10 9 * * *", "45 15 * * 1-5"] });
});
