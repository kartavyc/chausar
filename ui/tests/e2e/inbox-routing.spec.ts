/**
 * What an owner with a few people does in the inbox and calendar beyond reading and replying: give a
 * conversation to an agent, say two entries are one person, link a customer, set quiet hours, find
 * free time and move an event, and settle a record an agent or workflow moved to another client.
 * Telegram is a stand-in served here with invented people; nothing leaves this computer.
 * With SHOTS=<folder> each step is also photographed at 1440 and 390 wide.
 */
import { join } from "node:path";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { seedConnect } from "../look/connect-seed";
import { expect, test } from "./fixtures";

type Row = { id: string; person_id?: string; person_name?: string; assigned_agent?: string | null };

async function shot(page: Page, name: string) {
  const dir = process.env.SHOTS;
  if (!dir) return;
  for (const [w, h] of [
    [1440, 900],
    [390, 844],
  ] as const) {
    await page.setViewportSize({ width: w, height: h });
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(dir, `${name}-${w}-en.png`) });
  }
  await page.setViewportSize({ width: 1280, height: 720 });
}

async function clean(page: Page, scope = "[role=dialog]") {
  const { violations } = await new AxeBuilder({ page })
    .include(scope)
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(violations.map((v) => `${v.id}: ${v.nodes.map((n) => n.target.join(" ")).join(" | ")}`)).toEqual([]);
}

async function threads(app: { call: (op: string, i?: unknown, w?: string) => Promise<unknown> }, ws: string) {
  return (await app.call("inbox.threads", {}, ws)) as Row[];
}

test("a conversation is given to an agent and taken back", async ({ page, app }) => {
  const ws = await app.workspace("Routing a");
  const stand = await seedConnect(app.call, ws, app.home);
  try {
    const helper = (await app.call("agents.create", { name: "Helper" }, ws)) as { id: string };
    await app.open(page, `/inbox?t=${stand.meera}`, ws);
    await page.getByRole("button", { name: "Conversation details" }).click();
    const pick = page.getByRole("combobox", { name: "Handled by" });
    await expect(pick).toContainText("Nobody");
    await pick.click();
    await page.getByRole("option", { name: "Helper" }).click();
    await expect(pick).toContainText("Helper");
    await expect
      .poll(async () => (await threads(app, ws)).find((x) => x.id === stand.meera)?.assigned_agent)
      .toBe(helper.id);
    await shot(page, "inbox-assigned");
    await pick.click();
    await page.getByRole("option", { name: "Nobody" }).click();
    await expect
      .poll(async () => (await threads(app, ws)).find((x) => x.id === stand.meera)?.assigned_agent)
      .toBeNull();
  } finally {
    stand.stop();
  }
});

test("two entries for one person are joined, and a customer is linked", async ({ page, app }) => {
  const ws = await app.workspace("Routing b");
  const stand = await seedConnect(app.call, ws, app.home);
  try {
    // Meera is already tied to the customer made for her; the owner says it is another one.
    const other = (await app.call(
      "objects.create",
      { type: "customer", fields: { name: "Meera Iyer Studio" } },
      ws,
    )) as {
      id: string;
    };
    await app.open(page, `/inbox?t=${stand.meera}`, ws);
    await page.getByRole("button", { name: "Conversation details" }).click();
    await page.getByRole("button", { name: /Link to a customer|Change customer record/ }).click();
    const link = page.getByRole("dialog", { name: /Which customer is Meera Iyer/ });
    await link.getByRole("searchbox", { name: "Search customers" }).fill("Studio");
    await expect(link.getByRole("button", { name: "Meera Iyer Studio" })).toBeVisible();
    await clean(page);
    await shot(page, "inbox-link");
    await link.getByRole("button", { name: "Meera Iyer Studio" }).click();
    await expect(link).toBeHidden();
    await expect(page.getByRole("definition").filter({ hasText: "Meera Iyer Studio" })).toBeVisible();
    const row = (await threads(app, ws)).find((x) => x.id === stand.meera);
    const person = (await app.call("inbox.person", { id: row?.person_id }, ws)) as { object_id?: string };
    expect(person.object_id).toBe(other.id);

    await page.getByRole("button", { name: "Same person as another" }).click();
    const join = page.getByRole("dialog", { name: /Meera Iyer wrote from two places/ });
    await expect(join.getByRole("button", { name: "Join them" })).toHaveAttribute("aria-disabled", "true");
    await join.getByRole("combobox", { name: "The other entry" }).click();
    await page.getByRole("option", { name: "रोहन शर्मा" }).click();
    await clean(page);
    await shot(page, "inbox-join");
    await join.getByRole("button", { name: /Join रोहन शर्मा into Meera Iyer/ }).click();
    await expect(join).toBeHidden();
    await expect
      .poll(async () => new Set((await threads(app, ws)).map((x) => x.person_name)).has("रोहन शर्मा"))
      .toBe(false);
    const after = await threads(app, ws);
    expect(after.filter((x) => x.person_name === "Meera Iyer").length).toBe(2);
  } finally {
    stand.stop();
  }
});

test("quiet hours are set from the inbox, by keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Routing c");
  await app.open(page, "/inbox", ws);
  await page.getByRole("button", { name: "Channels & settings" }).click();
  const w = page.getByRole("dialog", { name: "Inbox settings" });
  await expect(w).toBeVisible();
  await clean(page);
  await shot(page, "inbox-settings");
  await w.getByRole("combobox", { name: "Quiet from" }).click();
  await page.getByRole("option", { name: "22:00" }).click();
  await w.getByRole("combobox", { name: "Quiet until" }).click();
  await page.getByRole("option", { name: "07:00" }).click();
  await w.getByLabel("Counts as here for (minutes)").fill("45");
  await w.getByRole("button", { name: "Save" }).press("Enter");
  await expect(w).toBeHidden();
  const s = (await app.call("inbox.settings", {}, ws)) as {
    quiet_from: number;
    quiet_to: number;
    active_minutes: number;
  };
  expect(s).toMatchObject({ quiet_from: 22, quiet_to: 7, active_minutes: 45 });
  // Escape closes it without a change, and focus goes back to the button.
  await page.getByRole("button", { name: "Channels & settings" }).click();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("dialog")).toBeHidden();
  await expect(page.getByRole("button", { name: "Channels & settings" })).toBeFocused();
});

test("free time is found and booked, and an event is moved", async ({ page, app }) => {
  const ws = await app.workspace("Routing d");
  await app.open(page, "/calendar", ws);
  await page.getByRole("button", { name: "Find free time" }).click();
  const w = page.getByRole("dialog", { name: "Find free time" });
  await expect(w.getByRole("listitem").first()).toBeVisible();
  await clean(page);
  await shot(page, "calendar-free");
  const first = await w.getByRole("listitem").first().innerText();
  await w.getByRole("button", { name: "Book this" }).first().click();
  const book = page.getByRole("dialog", { name: "Book time" });
  await expect(book.getByLabel("When")).not.toHaveValue("");
  await book.getByLabel("What").fill("Fitting with Meera");
  await book.getByRole("button", { name: "Book", exact: true }).click();
  await expect(book).toBeHidden();
  const now = Date.now();
  const events = (await app.call("calendar.events", { from: now, to: now + 8 * 86_400_000 }, ws)) as {
    id: string;
    title: string;
    start_at: number;
    end_at: number;
  }[];
  const made = events.find((e) => e.title === "Fitting with Meera");
  expect(made, first).toBeTruthy();
  expect(made!.end_at - made!.start_at).toBe(30 * 60_000);

  // Move it an hour later, by the engine's own answer.
  const next = new Date(made!.start_at + 3_600_000);
  const local = new Date(next.getTime() - next.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
  const chip = page.getByRole("listitem").filter({ hasText: "Fitting with Meera" });
  const monday = new Date();
  monday.setHours(0, 0, 0, 0);
  monday.setDate(monday.getDate() - ((monday.getDay() + 6) % 7) + 7);
  if (made!.start_at >= monday.getTime()) await page.getByRole("button", { name: "Next week" }).click();
  await chip.hover();
  await chip.getByRole("button", { name: "Move" }).click();
  const mv = page.getByRole("dialog", { name: /Move Fitting with Meera/ });
  await mv.getByLabel("New time").fill(local);
  await shot(page, "calendar-move");
  await mv.getByRole("button", { name: "Move", exact: true }).click();
  await expect(mv).toBeHidden();
  await expect
    .poll(async () => {
      const l = (await app.call("calendar.events", { from: now, to: now + 9 * 86_400_000 }, ws)) as {
        title: string;
        start_at: number;
      }[];
      return l.find((e) => e.title === "Fitting with Meera")?.start_at;
    })
    .toBe(made!.start_at + 3_600_000);
});

for (const how of ["confirm", "back"] as const)
  test(`a record an agent moved is settled by "${how}" where the refusal is met`, async ({ page, app }) => {
    const ws = await app.workspace(`Routing e ${how}`);
    const stand = await seedConnect(app.call, ws, app.home);
    try {
      const waiting = () => app.call("connections.moved_waiting", {}, ws) as Promise<{ client_id: string }[]>;
      await expect.poll(async () => (await waiting()).length).toBe(1);
      const ids = (await app.call("objects.query", { type: "od_client" }, ws)) as {
        rows: { id: string; title: string }[];
      };
      const id = (name: string) => ids.rows.find((r) => r.title === name)?.id ?? "";
      // Nothing is sent for it while it waits.
      expect(
        (
          (await app.call(
            "connections.record_belongs",
            { record_id: stand.order, client_id: id("Kaveri Textiles") },
            ws,
          )) as { belongs: boolean }
        ).belongs,
      ).toBe(false);

      await app.open(page, `/inbox?t=${stand.meera}`, ws);
      const note = page.getByText(
        /Order 114, fabric was moved from Kaveri Textiles to Tarang Silks by a workflow/,
      );
      await expect(note).toBeVisible();
      await clean(page, "[aria-label='Whose record is it?']");
      await shot(page, "inbox-moved");
      // Home says so too, among what needs the owner.
      await page.goto(`${app.url}/`);
      await expect(page.getByRole("region", { name: "Whose record is it?" })).toBeVisible();
      await shot(page, "home-moved");
      await page.goBack();
      const yes = page.getByRole("button", { name: "Yes, this belongs to Tarang Silks" });
      const back = page.getByRole("button", { name: "Put it back to Kaveri Textiles" });
      await expect(yes).toBeVisible();
      await (how === "confirm" ? yes : back).click();
      await expect(note).toBeHidden();
      const who = how === "confirm" ? "Tarang Silks" : "Kaveri Textiles";
      const answer = (await app.call(
        "connections.record_belongs",
        { record_id: stand.order, client_id: id(who) },
        ws,
      )) as { belongs: boolean };
      expect(answer.belongs).toBe(true);
      await expect.poll(async () => (await waiting()).length).toBe(0);
    } finally {
      stand.stop();
    }
  });
