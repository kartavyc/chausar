/**
 * Windows and inline find, walked with the keyboard only: each opener is reached with Tab, opens with Enter, takes
 * focus inside, has nothing axe objects to, and gives focus back to its opener when Escape closes it.
 * Run in English at 1440 in light and in Hindi at 390 in dark.
 */
import AxeBuilder from "@axe-core/playwright";
import type { Locator, Page } from "@playwright/test";
import { expect, test } from "./fixtures";
import { reach } from "./reach";

type Message = { id: string; run_id?: string | null; sender: { kind: string } };
const sizes = [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const;

async function fine(page: Page, inside: Locator, name: string, width: number) {
  await expect(inside, `${name}: visible`).toBeVisible();
  // `OUT=folder` keeps a picture of each window, to look at.
  if (process.env.OUT) await page.waitForTimeout(400);
  if (process.env.OUT) await page.screenshot({ path: `${process.env.OUT}/${name}-${width}.png` });
  // Focus moved in, so a keyboard user is where the window is.
  expect(await inside.evaluate((el) => el.contains(document.activeElement)), `${name}: focus inside`).toBe(
    true,
  );
  const found = await new AxeBuilder({ page }).analyze();
  const serious = found.violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  expect
    .soft(
      serious.map((v) => `${v.id}: ${v.nodes[0]?.target}`),
      `${name}: axe`,
    )
    .toEqual([]);
  expect
    .soft(await page.evaluate(() => document.body.scrollWidth), `${name}: width`)
    .toBeLessThanOrEqual(width);
}
async function closesBack(page: Page, inside: Locator, opener: Locator) {
  await page.keyboard.press("Escape");
  await expect(inside).toBeHidden();
  await expect(opener).toBeFocused();
}

for (const s of sizes)
  test(`every window opens, works and closes with the keyboard (${s.language} ${s.scheme} ${s.width})`, async ({
    page,
    app,
  }) => {
    const hi = s.language === "hi";
    const say = (en: string, hindi: string) => (hi ? hindi : en);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    const ws = await app.workspace(`Champak Sweets ${s.language}`);
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await app.open(page, "/agents", ws);

    // New agent.
    await page.reload();
    const newAgent = page.getByRole("button", { name: say("New agent", "नया एजेंट"), exact: true });
    await reach(page, newAgent);
    await page.keyboard.press("Enter");
    const agentWindow = page.getByRole("dialog");
    await fine(page, agentWindow, "new agent", s.width);
    await closesBack(page, agentWindow, newAgent);

    // The defaults button also contains the words “new agent” in English.
    const title = say("Defaults for new agents", "नए एजेंट की शुरुआती सेटिंग");
    const defaults = page.getByRole("button").filter({ has: page.getByText(title, { exact: true }) });
    await reach(page, defaults);
    await page.keyboard.press("Enter");
    const settings = page.getByRole("dialog", { name: title, exact: true });
    await fine(page, settings, "agent defaults", s.width);
    await closesBack(page, settings, defaults);

    // A conversation with a question, a run behind the answer, and the side chat.
    const c = (await app.call("conversations.create", {}, ws)) as { id: string };
    await app.call("messages.send", { conversation_id: c.id, text: "which colour should the boxes be" }, ws);
    await expect
      .poll(async () => JSON.stringify(await app.call("messages.list", { conversation_id: c.id }, ws)))
      .toContain("Which colour for the sweet boxes?");
    await page.goto(`${app.url}/chat/${c.id}`);

    // The question is answered with the keyboard.
    const gold = page.getByRole("button", { name: "Gold" }).first();
    await reach(page, gold);
    await page.keyboard.press("Enter");
    await expect(page.getByRole("button", { name: "Gold" })).toHaveCount(0);

    // How the answer was made: the message's own menu, then the run panel.
    const said = (await app.call("messages.list", { conversation_id: c.id }, ws)) as Message[];
    const theirs = said.findLast((m) => m.run_id);
    await page.goto(`${app.url}/chat/${c.id}?panel=run:${theirs?.run_id}`);
    const panel = page.getByRole("complementary").or(page.getByRole("dialog")).last();
    await expect(panel).toBeVisible();
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
        "run panel: axe",
      )
      .toEqual([]);

    // The side chat, from the conversation's menu.
    await page.goto(`${app.url}/chat/${c.id}`);
    const more = page.getByRole("button", { name: say("More for this conversation", "इस बातचीत के लिए और") });
    await reach(page, more);
    await page.keyboard.press("Enter");
    const side = page.getByRole("menuitem", { name: say("Ask something on the side", "साथ में कुछ और पूछें") });
    await expect(side).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(more).toBeFocused();

    // Find opens an inline search bar with focus in its field.
    const findName = say("Find in this conversation", "इस बातचीत में खोजें");
    const findButton = page.getByRole("button", { name: findName, exact: true });
    await reach(page, findButton);
    await page.keyboard.press("Enter");
    const find = page.getByRole("search", { name: findName, exact: true });
    await fine(page, find, "Find in this conversation", s.width);
    await expect(find.getByRole("searchbox")).toBeFocused();
    await page.keyboard.type("sweet boxes");
    await expect(find.getByRole("status")).toHaveText(say("1 of 1 matches", "1 में से 1 नतीजा"));
    await closesBack(page, find, findButton);

    if (s.width < 768) {
      const tools = page.getByRole("button", { name: say("Chat tools", "चैट के साधन"), exact: true });
      await reach(page, tools);
      await page.keyboard.press("Enter");
    }
    const pinsName = say("Pinned messages", "पिन किए संदेश");
    const pinsButton = page.getByRole("button", { name: pinsName, exact: true });
    await reach(page, pinsButton);
    await page.keyboard.press("Enter");
    const pins = page.getByRole("dialog", { name: pinsName, exact: true });
    await fine(page, pins, "Pinned messages", s.width);
    await closesBack(page, pins, pinsButton);

    // What waits in line: paused, so what is written waits.
    await app.call("conversations.pause", { id: c.id }, ws);
    await app.call("messages.send", { conversation_id: c.id, text: "And then the prices" }, ws);
    const line = page.getByRole("region", { name: say("Waiting in line", "कतार में") });
    await expect(line).toBeVisible();
    const change = line.getByRole("button").first();
    await reach(page, change);

    // The goal on Home.
    await app.call("money.goal_save", { monthly_minor: 5_000_000 }, ws);
    await page.goto(`${app.url}/`);
    const goal = page.getByRole("button", { name: say("Change the goal", "लक्ष्य बदलें") });
    await reach(page, goal);
    await page.keyboard.press("Enter");
    const w = page.getByRole("dialog");
    await fine(page, w, "goal", s.width);
    await closesBack(page, w, goal);
  });

test("in a window one press of an arrow key moves the choice, not only the focus", async ({ page, app }) => {
  const ws = await app.workspace("Arrow Opticians");
  await app.open(page, "/settings/devices", ws);
  await page.getByRole("button", { name: "Add a device" }).click();
  const group = page.getByRole("dialog").getByRole("radiogroup");
  await group.getByRole("radio", { checked: true }).focus();
  await expect(group.getByRole("radio", { checked: true })).toContainText("Work with it");
  await page.keyboard.press("ArrowDown");
  await expect(group.getByRole("radio", { checked: true })).toContainText("Look only");
  await expect(group.getByRole("radio", { checked: true })).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(group.getByRole("radio", { checked: true })).toContainText("Work with it");
});

test("on a phone a note goes above an open window, in the room it leaves", async ({ page, app }) => {
  const ws = await app.workspace("Toast Opticians");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/settings/devices", ws);
  await page.getByRole("button", { name: "Add a device" }).click();
  const box = await page.getByRole("dialog").boundingBox();
  const notes = page.locator(".toasts");
  const top = await notes.evaluate((n) => parseFloat(getComputedStyle(n).top));
  expect(top).toBeLessThan(20);
  // A note of two lines is about 70 pixels; the window starts below that.
  expect(box?.y ?? 0).toBeGreaterThanOrEqual(top + 70);
});
