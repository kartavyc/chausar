import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Locator, Page } from "@playwright/test";
import { type Stage, expect, test as base } from "./fixtures";
import { listenLocal } from "./loopback";

const minute = 60_000;
const day = 24 * 60 * minute;
const calendarName = "Fixture calendar";
const guest = "guest@example.test";
// An impossible Zoom room number with the shape accepted by the link validator.
const originalLink = "https://zoom.us/j/000000000?pwd=fictional-review";
const editedLink = "https://zoom.us/j/000000000?pwd=fictional-replacement";

function invitation(id: string, title: string, start: number, series?: string) {
  return {
    id,
    summary: title,
    status: "confirmed",
    etag: "original",
    recurringEventId: series,
    organizer: { self: true },
    start: { dateTime: new Date(start).toISOString() },
    end: { dateTime: new Date(start + 25 * minute).toISOString() },
    attendees: [{ email: guest }],
    conferenceData: { entryPoints: [{ entryPointType: "video", uri: originalLink }] },
  };
}

type EventRef = { event_id: string; calendar_id: string };
type History = { event_id: string; finding: string }[];
type CalendarFixture = {
  workspace: string;
  recall: string;
  invitations: Map<string, ReturnType<typeof invitation> | { id: string; status: "cancelled" }>;
  exactReads: string[];
  call(op: string, input?: unknown): Promise<unknown>;
  history(): Promise<History>;
  event(id: string): Promise<EventRef>;
};

const test = base.extend<{ calendar: CalendarFixture }>({
  calendar: async ({ fresh, page }, give) => {
    const workspace = await fresh.workspace("Synthetic calendar attendance");
    const call = (op: string, input?: unknown) => fresh.call(op, input, workspace);
    const invitations: CalendarFixture["invitations"] = new Map();
    const exactReads: string[] = [];
    const writes: string[] = [];
    const server = createServer((req, res) => {
      const path = new URL(req.url ?? "/", "http://127.0.0.1").pathname;
      const send = (value: unknown, status = 200) => {
        res.writeHead(status, { "content-type": "application/json" });
        res.end(JSON.stringify(value));
      };
      if (req.method !== "GET") {
        writes.push(req.method + " " + path);
        return send({}, 405);
      }
      if (path === "/v1/models") return send({ data: [] });
      if (path === "/api/v1/bot/") return send({ results: [] });
      if (path === "/users/me/calendarList")
        return send({ items: [{ id: "fixture", summary: calendarName, accessRole: "owner" }] });
      if (path === "/calendars/fixture/events") return send({ items: [...invitations.values()] });
      const id = /^\/calendars\/fixture\/events\/([^/]+)$/.exec(path)?.[1];
      if (id) {
        exactReads.push(id);
        const event = invitations.get(id);
        if (event) return send(event);
      }
      send({}, 404);
    });
    const baseUrl = "http://127.0.0.1:" + (await listenLocal(server, 0));
    try {
      // Store the synthetic calendar credential through an existing key-based connector.
      // Only the connection row is adapted for Google Calendar. All calendar data
      // and attendance choices then go through the real engine and its normal APIs.
      const { connection_id: google } = (await call("connections.start", {
        connector: "openai",
        config: { base_url: baseUrl },
        values: { token: "calendar-loopback-fixture" },
      })) as { connection_id: string };
      const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
      try {
        db.exec("PRAGMA busy_timeout=5000");
        db.prepare("UPDATE connections SET connector='gcal',account=? WHERE workspace_id=? AND id=?").run(
          JSON.stringify({ id: "calendar-fixture", name: calendarName }),
          workspace,
          google,
        );
      } finally {
        db.close();
      }
      const { connection_id: recall } = (await call("connections.start", {
        connector: "recall",
        label: "Fixture note taker",
        config: { base_url: baseUrl },
        values: { region: "local-test", token: "recall-loopback-fixture" },
      })) as { connection_id: string };
      await page.route("**/*", (route) =>
        new URL(route.request().url()).origin === fresh.url ? route.continue() : route.abort(),
      );
      await give({
        workspace,
        recall,
        invitations,
        exactReads,
        call,
        history: async () => (await call("calendar.attendance_history", {})) as History,
        async event(id) {
          const at = Date.now();
          const events = (await call("calendar.events", { from: at - day, to: at + 4 * day })) as {
            id: string;
            external_id: string;
            calendar_id: string;
          }[];
          const event = events.find((entry) => entry.external_id === id);
          if (!event) throw new Error(`Synthetic calendar occurrence ${id} was not synced`);
          return { event_id: event.id, calendar_id: event.calendar_id };
        },
      });
      expect(writes, "Calendar and Recall stand-ins must receive no writes").toEqual([]);
    } finally {
      await new Promise<void>((resolve) => server.close(() => resolve()));
    }
  },
});

async function openCalendar(fresh: Stage, page: Page, workspace: string, query: string, language = "en") {
  await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
    lookedAround: [workspace],
    language,
  });
  await fresh.open(page, "/calendar?" + query, workspace);
}

function button(scope: Locator | Page, name: string) {
  return scope.getByRole("button", { name, exact: true });
}

async function choose(page: Page, dialog: Locator, field: string, option: string) {
  const select = dialog.getByRole("combobox", { name: field, exact: true });
  await select.click();
  await page.getByRole("option", { name: option, exact: true }).click();
  await expect(select).toHaveText(option);
}

async function openEvent(page: Page, title: string, hindi = false) {
  const item = page.getByRole("listitem").filter({ has: page.getByText(title, { exact: true }) });
  const attendance = button(item, hindi ? "उपस्थिति" : "Attendance");
  await expect(attendance).toBeVisible();
  await attendance.click({ timeout: 5_000 });
  const dialog = page.getByRole("dialog", { name: hindi ? `${title} में उपस्थिति` : `Attendance for ${title}` });
  await expect(dialog).toBeVisible();
  return dialog;
}

async function closeDialog(page: Page, dialog: Locator) {
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
}

async function review(calendar: CalendarFixture, event: EventRef) {
  const meeting = { event_id: event.event_id, connection_id: calendar.recall };
  const { review } = (await calendar.call("calendar.attendance_review", meeting)) as { review: string };
  return {
    meeting,
    review,
    notice_given: true,
    everyone_agreed: true,
    approve_invite: true,
    confirm_cost: true,
  };
}

test("English Calendar applies series and individual choices and keeps them after restart", async ({
  calendar,
  fresh,
  page,
}) => {
  const start = Date.now() + day;
  calendar.invitations.set("first", invitation("first", "Series briefing", start, "briefings"));
  calendar.invitations.set("second", invitation("second", "Next briefing", start + day, "briefings"));
  calendar.invitations.set("single", invitation("single", "One-off briefing", start));
  await calendar.call("calendar.book", {
    title: "Local planning",
    start_at: start,
    duration_minutes: 20,
    key: "local-planning",
  });
  await openCalendar(fresh, page, calendar.workspace, "view=agenda");
  const attendance = button(page, "Meeting attendance");
  await expect(attendance).toBeVisible();
  await attendance.click();
  const settings = page.getByRole("dialog", { name: "Meeting attendance", exact: true });
  await button(settings, "Refresh connected calendars").click();
  await choose(page, settings, "Calendar", calendarName);
  await choose(page, settings, "This calendar", "Skip");
  await closeDialog(page, settings);

  const local = page.getByRole("listitem").filter({ hasText: "Local planning" });
  await expect(local).toBeVisible();
  await expect(button(local, "Attendance")).toHaveCount(0);
  const oneOff = await openEvent(page, "One-off briefing");
  await expect(oneOff.getByRole("status").filter({ hasText: "Skip · This calendar" })).toBeVisible();
  await expect(oneOff.getByRole("combobox", { name: "Recurring series" })).toHaveCount(0);
  await closeDialog(page, oneOff);

  const first = await openEvent(page, "Series briefing");
  await choose(page, first, "Recurring series", "Select for attendance");
  await expect(first.getByText("Select for attendance · Recurring series")).toBeVisible();
  await expect(button(first, "Review meeting")).toBeVisible();
  await choose(page, first, "This meeting", "Skip");
  await expect(first.getByText("Skip · This meeting")).toBeVisible();
  await expect(button(first, "Review meeting")).toHaveCount(0);
  await closeDialog(page, first);

  const second = await openEvent(page, "Next briefing");
  await expect(second.getByText("Select for attendance · Recurring series")).toBeVisible();
  await expect(button(second, "Review meeting")).toBeVisible();
  await expect(button(second, "Schedule one automatic visit")).toHaveCount(0);
  expect(await calendar.history()).toEqual([]);
  expect(calendar.exactReads).toEqual([]);

  await fresh.kill();
  await fresh.restart();
  await page.reload();
  await expect((await openEvent(page, "Series briefing")).getByText("Skip · This meeting")).toBeVisible();
  await closeDialog(page, first);
  await expect(
    (await openEvent(page, "Next briefing")).getByText("Select for attendance · Recurring series"),
  ).toBeVisible();
  expect(await calendar.history()).toEqual([]);
  await closeDialog(page, second);
  await page.goto(fresh.url + `/calendar?week=${start}`);
  // Week chips also have Move and Cancel controls. The Attendance button must accept a pointer click.
  await expect((await openEvent(page, "One-off briefing")).getByText("Skip · This calendar")).toBeVisible();
});

test("Hindi review requires every consent and rejects an edited invitation", async ({
  calendar,
  fresh,
  page,
}) => {
  const event = invitation("review", "नमूना बैठक", Date.now() + day);
  calendar.invitations.set(event.id, event);
  await calendar.call("calendar.sync");
  await page.setViewportSize({ width: 390, height: 844 });
  await openCalendar(fresh, page, calendar.workspace, "view=agenda", "hi");

  const dialog = await openEvent(page, event.summary, true);
  await choose(page, dialog, "यह बैठक", "शामिल होने के लिए चुनें");
  const openReview = button(dialog, "बैठक का विवरण जाँचें");
  await openReview.click();
  await expect(dialog.getByText(originalLink, { exact: true })).toBeVisible();
  await expect(dialog.getByText(guest, { exact: true })).toBeVisible();
  await expect(dialog.getByText(/भुगतान करने वाला खाता · Fixture note taker · local-test/)).toBeVisible();

  const schedule = button(dialog, "एक बार अपने आप शामिल होने का समय तय करें");
  const consents = [
    "मैंने सभी को सूचना दी कि चौसर इस बैठक में शामिल होगा और उसे रिकॉर्ड करेगा।",
    "सभी ने इस प्रतिभागी को शामिल करने और Recall.ai को बैठक रिकॉर्ड करके उसे लिखने की अनुमति दी है।",
    "मैं एक बार शामिल होने के लिए बैठक का यही लिंक Recall.ai के साथ साझा करने की मंज़ूरी देता हूँ।",
    "मैं इस बैठक के लिए Recall.ai का शुल्क मंज़ूर करता हूँ।",
  ].map((name) => dialog.getByRole("checkbox", { name, exact: true }));
  await expect(schedule).toBeDisabled();
  for (const consent of consents) await consent.check();
  await expect(schedule).toBeEnabled();
  for (const consent of consents) {
    await consent.uncheck();
    await expect(schedule).toBeDisabled();
    await consent.check();
  }
  const approval = await review(calendar, await calendar.event(event.id));
  for (const flag of ["notice_given", "everyone_agreed", "approve_invite", "confirm_cost"]) {
    await expect(
      calendar.call("calendar.attendance_authorize", { ...approval, [flag]: false }),
    ).rejects.toThrow(
      "Confirm the recording notice, everyone’s consent, the exact invitation and Recall.ai charges.",
    );
  }

  calendar.invitations.set(event.id, {
    ...event,
    etag: "edited",
    conferenceData: { entryPoints: [{ entryPointType: "video", uri: editedLink }] },
  });
  await calendar.call("calendar.sync");
  await schedule.click();
  await expect(
    dialog.getByText("बैठक की उपस्थिति बदल गई है। कैलेंडर ताज़ा करें और बैठक की फिर से समीक्षा करें।"),
  ).toBeVisible();
  expect(await calendar.history()).toEqual([]);

  await openReview.click();
  await expect(dialog.getByText(editedLink, { exact: true })).toBeVisible();
  for (const consent of consents) await expect(consent).not.toBeChecked();
  await expect(schedule).toBeDisabled();
  for (const consent of consents) await consent.check();
  await schedule.click();
  await expect(dialog.getByText("अपने आप शामिल होने का समय तय है")).toBeVisible();
  expect(await calendar.history()).toEqual([expect.objectContaining({ finding: "scheduled" })]);
});

test("a saved visit rechecks an unsynced cancellation after the engine restarts", async ({
  calendar,
  fresh,
  page,
}) => {
  test.setTimeout(60_000);
  await openCalendar(fresh, page, calendar.workspace, "view=agenda");
  const event = invitation("cancelled", "Cancelled at the source", Date.now() + 20_000);
  calendar.invitations.set(event.id, event);
  await calendar.call("calendar.sync");
  const dialog = await openEvent(page, event.summary);
  await choose(page, dialog, "This meeting", "Select for attendance");
  const ref = await calendar.event(event.id);
  await calendar.call("calendar.attendance_authorize", await review(calendar, ref));
  await expect(dialog.getByText("Automatic visit scheduled")).toBeVisible();
  expect(calendar.exactReads).toEqual([event.id]);

  await fresh.kill();
  // The source changes while the engine is stopped. Leave the local event untouched.
  calendar.invitations.set(event.id, { id: event.id, status: "cancelled" });
  await fresh.restart();
  await expect
    .poll(() => calendar.history(), { timeout: 40_000 })
    .toEqual([expect.objectContaining({ event_id: ref.event_id, finding: "cancelled" })]);
  expect(calendar.exactReads).toEqual([event.id, event.id]);
  expect(await calendar.event(event.id)).toEqual(ref);

  await page.reload();
  const attendance = button(page, "Meeting attendance");
  await expect(attendance).toBeVisible();
  await attendance.click();
  const history = page.getByRole("dialog", { name: "Meeting attendance", exact: true });
  const cancelled = history.getByRole("listitem").filter({ hasText: event.summary });
  await expect(cancelled.getByText("The calendar meeting was cancelled")).toBeVisible();
});
