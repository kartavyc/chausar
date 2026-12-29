import { createServer } from "node:http";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { type Stage, expect, test as base } from "./fixtures";
import { closeLocal, listenLocal } from "./loopback";

const minute = 60_000;
const calendarName = "Fixture calendar";

function invitation(id: string, title: string, start: number) {
  return {
    id,
    summary: title,
    status: "confirmed",
    start: { dateTime: new Date(start).toISOString() },
    end: { dateTime: new Date(start + 25 * minute).toISOString() },
    attendees: [{ email: "guest@example.test" }],
  };
}

type Fixture = {
  workspace: string;
  events: Map<string, ReturnType<typeof invitation> | { id: string; status: "cancelled" }>;
  reads: string[];
  revoke(): void;
  bookings(): Promise<unknown>;
};

const test = base.extend<{ calendar: Fixture }>({
  calendar: async ({ fresh, page }, give) => {
    const workspace = await fresh.workspace("Private calendar reminder fixture");
    const events: Fixture["events"] = new Map();
    const reads: string[] = [];
    const writes: string[] = [];
    let revoked = false;
    const server = createServer((req, res) => {
      const path = new URL(req.url ?? "/", "http://127.0.0.1").pathname;
      const send = (value: unknown, status = 200) => {
        res.writeHead(status, { "content-type": "application/json" });
        res.end(JSON.stringify(value));
      };
      if (req.method !== "GET") {
        writes.push(`${req.method} ${path}`);
        return send({}, 405);
      }
      reads.push(path);
      if (path === "/v1/models") return send({ data: [] });
      if (path === "/users/me/calendarList")
        return send({ items: [{ id: "fixture", summary: calendarName, accessRole: "reader" }] });
      if (path === "/calendars/fixture/events")
        return revoked ? send({}, 403) : send({ items: [...events.values()] });
      send({}, 404);
    });
    const baseUrl = "http://127.0.0.1:" + (await listenLocal(server, 0));
    try {
      // Use the existing key connector to put a fixture credential in the vault.
      const { connection_id } = (await fresh.call(
        "connections.start",
        { connector: "openai", config: { base_url: baseUrl }, values: { token: "reminder-fixture" } },
        workspace,
      )) as { connection_id: string };
      const db = new DatabaseSync(join(fresh.home, "chausar.sqlite"));
      try {
        db.exec("PRAGMA busy_timeout=5000");
        db.prepare("UPDATE connections SET connector='gcal',account=? WHERE workspace_id=? AND id=?").run(
          JSON.stringify({ id: "calendar-fixture", name: "Fixture account" }),
          workspace,
          connection_id,
        );
      } finally {
        db.close();
      }
      await page.route("**/*", (route) =>
        new URL(route.request().url()).origin === fresh.url ? route.continue() : route.abort(),
      );
      await give({
        workspace,
        events,
        reads,
        revoke: () => (revoked = true),
        bookings: () =>
          fresh.call(
            "calendar.events",
            { from: Date.now() - minute, to: Date.now() + 90 * minute },
            workspace,
          ),
      });
      expect(writes).toEqual([]);
    } finally {
      await closeLocal(server);
    }
  },
});

async function open(fresh: Stage, page: Page, workspace: string, path: string, language: "en" | "hi") {
  await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
    lookedAround: [workspace],
    language,
  });
  await fresh.open(page, path, workspace);
}

test("Settings opts in a read-only calendar and Calendar shows move, cancellation and revoked access after restart", async ({
  fresh,
  page,
  calendar,
}) => {
  test.setTimeout(60_000);
  const start = Date.now() + 15 * minute;
  calendar.events.set("move", invitation("move", "Fixture briefing", start));
  calendar.events.set("cancel", invitation("cancel", "Fixture cancellation", start));
  calendar.events.set("remove", invitation("remove", "Fixture disappearance", start));
  await open(fresh, page, calendar.workspace, "/settings", "en");
  await page.getByRole("button", { name: "Work and apps", exact: true }).click();
  await page.getByRole("link", { name: "Private meeting reminders", exact: true }).click();
  await page.getByRole("button", { name: "Refresh calendar list", exact: true }).click();
  const choice = page.getByRole("checkbox", { name: calendarName, exact: true });
  await expect(choice).toBeVisible();
  await expect(choice).not.toBeChecked();
  expect(calendar.reads.filter((path) => path.includes("/events"))).toEqual([]);
  await choice.click();
  await expect(choice).toBeChecked();
  const first = page.getByRole("listitem").filter({ hasText: "Fixture briefing" });
  await expect(first.locator("time")).toHaveAttribute("datetime", new Date(start).toISOString());
  await expect(page.getByText("Fixture cancellation", { exact: true })).toBeVisible();
  const bookings = await calendar.bookings();
  expect(bookings).toEqual([]);

  await fresh.kill();
  const moved = start + 40 * minute;
  calendar.events.set("move", invitation("move", "Fixture briefing", moved));
  calendar.events.set("cancel", { id: "cancel", status: "cancelled" });
  calendar.events.delete("remove");
  await fresh.restart();
  await page.goto(fresh.url + "/calendar?view=agenda");
  await page.getByRole("button", { name: "Private meeting reminders", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Private meeting reminders", exact: true });
  await expect(dialog.getByRole("checkbox", { name: calendarName, exact: true })).toBeChecked();
  const reminder = dialog.getByRole("listitem").filter({ hasText: "Fixture briefing" });
  await expect(reminder).toHaveCount(1);
  await expect(reminder.locator("time")).toHaveAttribute("datetime", new Date(moved).toISOString());
  await expect(dialog.getByText("Fixture cancellation", { exact: true })).toHaveCount(0);
  await expect(dialog.getByText("Fixture disappearance", { exact: true })).toHaveCount(0);

  calendar.events.set("due", invitation("due", "Fixture meeting due", Date.now() + 4_000));
  await dialog.getByRole("button", { name: "Refresh reminders", exact: true }).click();
  await expect(dialog.getByText("Fixture meeting due", { exact: true })).toBeVisible();
  await page.goto(fresh.url + "/");
  const due = page.getByRole("listitem").filter({ hasText: "Fixture meeting due" });
  await expect(due).toHaveCount(1, { timeout: 25_000 });
  await page.getByRole("link", { name: "Private meeting reminders", exact: true }).click();
  await expect(dialog.getByText("Fixture meeting due", { exact: true })).toHaveCount(1);

  calendar.revoke();
  await dialog.getByRole("button", { name: "Refresh reminders", exact: true }).click();
  await expect(dialog.getByText("Calendar access is unavailable", { exact: true })).toBeVisible();
  await expect(reminder).toHaveCount(0);
  expect(await calendar.bookings()).toEqual(bookings);
});

test("Hindi Calendar opens the same opt-in and removes reminders when turned off", async ({
  fresh,
  page,
  calendar,
}) => {
  calendar.events.set("one", invitation("one", "नमूना बैठक", Date.now() + 30 * minute));
  await page.setViewportSize({ width: 390, height: 844 });
  await open(fresh, page, calendar.workspace, "/calendar?view=agenda", "hi");
  const name = "बैठकों के निजी रिमाइंडर";
  await page.getByRole("button", { name, exact: true }).click();
  const panel = page.getByRole("dialog", { name, exact: true });
  await panel.getByRole("button", { name: "कैलेंडर की सूची ताज़ा करें", exact: true }).click();
  const choice = panel.getByRole("checkbox", { name: calendarName, exact: true });
  await choice.click();
  await expect(choice).toBeChecked();
  await expect(panel.getByText("आने वाली बैठकों के रिमाइंडर", { exact: true })).toBeVisible();
  const reminder = panel.getByText("नमूना बैठक", { exact: true });
  await expect(reminder).toBeVisible();
  await choice.click();
  await expect(choice).not.toBeChecked();
  await expect(reminder).toHaveCount(0);
});
