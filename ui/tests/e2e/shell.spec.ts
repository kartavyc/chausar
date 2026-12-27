/**
 * The shell, one walk each: folding the sidebar, back and forward, search that finds what an owner
 * looks for, the command palette, shortcuts, context menus, resizing, several windows and dropping.
 */
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const mod = "ControlOrMeta";
const main = (page: Page) => page.getByRole("main");

test("the sidebar folds and opens by keyboard, and stays so", async ({ page, app }) => {
  const ws = await app.workspace("Folding Tailors");
  await app.open(page, "/", ws);
  await expect(page.getByRole("button", { name: "Hide sidebar" })).toBeVisible();
  await page.keyboard.press(`${mod}+b`);
  await expect(page.getByRole("button", { name: "Show sidebar" })).toBeVisible();
  await page.reload();
  await expect(page.getByRole("button", { name: "Show sidebar" })).toBeVisible();
  await page.keyboard.press(`${mod}+b`);
  await expect(page.getByRole("button", { name: "Hide sidebar" })).toBeVisible();
});

test("back and forward, by button and by keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Walking Tailors");
  await app.open(page, "/agents", ws);
  await page.getByRole("navigation", { name: "Main" }).getByRole("link", { name: "Chat" }).click();
  await expect(page).toHaveURL(/\/chat/);
  await page.keyboard.press(`${mod}+[`);
  await expect(page).toHaveURL(/\/agents$/);
  await page.keyboard.press(`${mod}+]`);
  await expect(page).toHaveURL(/\/chat/);
  await page.getByRole("button", { name: "Back" }).click();
  await expect(page).toHaveURL(/\/agents$/);
  await page.getByRole("button", { name: "Forward" }).click();
  await expect(page).toHaveURL(/\/chat/);
});

for (const s of [
  { language: "en", width: 1440, height: 900, scheme: "light" },
  { language: "hi", width: 390, height: 844, scheme: "dark" },
] as const)
  test(`search finds people, money papers, conversations and agents (${s.language} ${s.width})`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace(`Searching Sweets ${s.language}`);
    await app.call("objects.create", { type: "person", fields: { name: "Farida Qureshi" } }, ws);
    await app.call(
      "money.expense_record",
      { description: "Qureshi cardboard boxes", amount_minor: 120000, spent_on: "2026-12-10" },
      ws,
    );
    await app.call("conversations.create", { title: "Qureshi wedding order" }, ws);
    await page.addInitScript((l) => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: l }));
    }, s.language);
    await page.setViewportSize({ width: s.width, height: s.height });
    await page.emulateMedia({ colorScheme: s.scheme, reducedMotion: "reduce" });
    await app.open(page, "/", ws);

    const box = page.getByRole("dialog").getByRole("combobox");
    // The shortcut works once the page has settled; ask again until it opens.
    await expect(async () => {
      await page.keyboard.press(`${mod}+k`);
      await expect(box).toBeVisible({ timeout: 1000 });
    }).toPass();
    await box.fill("Qureshi");
    const list = page.getByRole("dialog").getByRole("listbox");
    await expect(list.getByRole("option", { name: /Farida Qureshi/ })).toBeVisible();
    await expect(list.getByRole("option", { name: /Qureshi cardboard boxes/ })).toBeVisible();
    await expect(list.getByRole("option", { name: /Qureshi wedding order/ })).toBeVisible();
    if (process.env.OUT)
      await page.screenshot({ path: `${process.env.OUT}/search-${s.width}-${s.language}.png` });
    const found = await new AxeBuilder({ page }).analyze();
    expect
      .soft(
        found.violations.filter((v) => v.impact === "serious" || v.impact === "critical").map((v) => v.id),
      )
      .toEqual([]);
    // Arrows choose, Enter opens.
    await box.fill("Qureshi wedding");
    await expect(list.getByRole("option").first()).toContainText("Qureshi wedding order");
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/\/chat\/[^/?]+/);
  });

test("the command palette does things, and the shortcuts are listed", async ({ page, app }) => {
  const ws = await app.workspace("Commanding Tailors");
  await app.open(page, "/", ws);
  const box = page.getByRole("dialog").getByRole("combobox");
  // The shortcut works once the page has settled; ask again until it opens (as the search test above does).
  await expect(async () => {
    await page.keyboard.press(`${mod}+Shift+p`);
    await expect(box).toBeVisible({ timeout: 1000 });
  }).toPass();
  await expect(box).toHaveValue(">");
  await box.fill(">settings");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/settings/);
  await expect(box).toBeHidden(); // or Escape below would still be for this one
  await page.keyboard.press(`${mod}+/`);
  const keys = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(keys).toBeVisible();
  await expect(keys).toContainText("Search");
  await page.keyboard.press("Escape");
  await expect(keys).toBeHidden();
});

test("a context menu opens a screen in another window, and both windows keep the same look", async ({
  page,
  app,
  context,
}) => {
  const ws = await app.workspace("Two Window Tailors");
  await app.open(page, "/", ws);
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Agents" })
    .click({ button: "right" });
  const other = context.waitForEvent("page");
  await page.getByRole("menuitem", { name: "Open in new window" }).click();
  const second = await other;
  await second.waitForLoadState();
  await expect(second).toHaveURL(/\/agents$/);
  await expect(main(second).getByRole("heading", { level: 1 })).toHaveText("Agents");
  // Folding the sidebar in one window folds it in the other.
  await second.keyboard.press(`${mod}+b`);
  await expect(second.getByRole("button", { name: "Show sidebar" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Show sidebar" })).toBeVisible();
  await second.keyboard.press(`${mod}+b`);
  await expect(page.getByRole("button", { name: "Hide sidebar" })).toBeVisible();
  await second.close();
});

test("the sidebar and a panel are resized by keyboard", async ({ page, app }) => {
  const ws = await app.workspace("Resizing Tailors");
  await app.open(page, "/agents", ws);
  const bar = page.getByRole("separator", { name: "Sidebar width" });
  const before = Number(await bar.getAttribute("aria-valuenow"));
  await bar.focus();
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect.poll(async () => Number(await bar.getAttribute("aria-valuenow"))).toBeGreaterThan(before);
  const [lead] = (await app.call("agents.list", {}, ws)) as { id: string }[];
  await page.goto(`${page.url().split("?")[0]}?panel=agent:${lead?.id}`);
  const panel = page.getByRole("separator", { name: "Panel width" });
  await expect(panel).toBeVisible();
  const was = Number(await panel.getAttribute("aria-valuenow"));
  await panel.focus();
  await page.keyboard.press("ArrowLeft");
  await expect.poll(async () => Number(await panel.getAttribute("aria-valuenow"))).not.toBe(was);
});

test("a file dropped on a conversation is attached", async ({ page, app }) => {
  const ws = await app.workspace("Dropping Tailors");
  const talk = (await app.call("conversations.create", { title: "Price list" }, ws)) as { id: string };
  await app.open(page, `/chat/${talk.id}`, ws);
  const drop = await page.evaluateHandle(() => {
    const d = new DataTransfer();
    d.items.add(new File(["sweet,price\nLadoo,400\n"], "prices.csv", { type: "text/csv" }));
    return d;
  });
  // Dropped anywhere on the conversation: here on its message box.
  const target = page.getByRole("textbox").last();
  await target.dispatchEvent("dragenter", { dataTransfer: drop });
  await target.dispatchEvent("dragover", { dataTransfer: drop });
  await target.dispatchEvent("drop", { dataTransfer: drop });
  await expect(page.getByText("prices.csv")).toBeVisible();
});

test("a file dropped on a new conversation goes with the first message", async ({ page, app }) => {
  const ws = await app.workspace("Dropping First Tailors");
  await app.open(page, "/chat/new", ws);
  const drop = await page.evaluateHandle(() => {
    const d = new DataTransfer();
    d.items.add(new File(["sweet,price\nBarfi,520\n"], "barfi.csv", { type: "text/csv" }));
    return d;
  });
  const box = page.getByRole("textbox", { name: /Message/ });
  for (const kind of ["dragenter", "dragover", "drop"]) await box.dispatchEvent(kind, { dataTransfer: drop });
  await expect(page.getByText("barfi.csv")).toBeVisible();
  await box.fill("Here is the price of barfi");
  const send = page.getByRole("button", { name: "Send" });
  await expect(send).not.toHaveAttribute("aria-disabled", "true");
  await send.click();
  await expect(
    page
      .getByRole("article")
      .first()
      .getByRole("button", { name: /barfi\.csv/ }),
  ).toBeVisible();
});
