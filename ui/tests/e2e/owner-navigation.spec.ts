import type { Task } from "@/contracts";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";

for (const width of [1280, 1024]) {
  test(`a task review keeps its unsent result when resized from ${width}`, async ({ app, page }) => {
    const ws = await app.workspace("Indigo Papers");
    const task = (await app.call("tasks.create", { title: "Check the print proof" }, ws)) as Task;
    await desktopComputers(page, app, ws, []);
    await page.setViewportSize({ width, height: 760 });
    await page.goto("http://tauri.localhost/work?panel=task:" + task.id);
    await page.getByRole("button", { name: "Mark as done" }).click();
    const dialog = page.getByRole("dialog", { name: "Mark as done" });
    const text = dialog.getByRole("textbox", { name: "Result" });
    await text.fill("Approved the proof for 120 invitations.");
    const other = width === 1280 ? 1024 : 1280;
    await page.setViewportSize({ width: other, height: 750 });
    await expect.poll(() => page.evaluate(() => innerWidth)).toBe(other);
    await page.keyboard.type(" Friday.");
    await expect(text).toHaveValue("Approved the proof for 120 invitations. Friday.");
    await dialog.getByRole("button", { name: "Cancel" }).click();
    await expect(dialog).toHaveCount(0);
    const panel = page.getByRole(other === 1024 ? "dialog" : "complementary", { name: "Details" });
    await expect(panel.getByRole("button", { name: "Mark as done" })).toBeVisible();
    await panel.getByRole("button", { name: "Mark as done" }).click();
    await expect(text).toHaveValue("");
  });
}

for (const [language, width, label, theme] of [
  ["en", 1280, "All chats", "light"],
  ["hi", 1024, "सभी चैट", "dark"],
  ["en", 390, "All chats", "light"],
] as const) {
  test(`Today opens saved conversations directly at ${width} in ${language}`, async ({ app, page }, info) => {
    const ws = await app.workspace("Ira Paper Co.");
    const titles = ["Wedding stationery quote", "Friday deliveries", "Print samples"];
    for (const title of titles) await app.call("conversations.create", { title }, ws);
    await desktopComputers(page, app, ws, []);
    await page.addInitScript((language) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      localStorage.setItem("chausar.prefs", JSON.stringify({ language }));
    }, language);
    await page.emulateMedia({ colorScheme: theme, reducedMotion: "reduce" });
    await page.setViewportSize({ width, height: 800 });
    await page.goto("http://tauri.localhost/");
    const all = page.getByRole("main").getByRole("link", { name: label, exact: true });
    await expect(all).toBeVisible();
    const draft = page.getByRole("main").locator("textarea[data-message]");
    const note =
      language === "hi" ? "शुक्रवार की डिलीवरी का हिसाब दिखाओ" : "What do we need to deliver on Friday?";
    await draft.fill(note);
    await page.evaluate(() => document.fonts.ready.then(() => undefined));
    await expect(all).toBeInViewport();
    expect(await page.evaluate(() => document.body.scrollWidth)).toBeLessThanOrEqual(width);
    await page.screenshot({ path: info.outputPath(`today-${language}-${width}.png`) });
    await all.press("Enter");
    for (const title of titles) await expect(page.getByText(title, { exact: true }).first()).toBeVisible();
    await page.goBack();
    await expect(draft).toHaveValue(note);
  });
}

test("Back from a tool restores the daily links after the list scrolled", async ({ app, page }) => {
  const ws = await app.workspace("Ira Paper Co.");
  await desktopComputers(page, app, ws, []);
  await page.setViewportSize({ width: 1024, height: 660 });
  await page.goto("http://tauri.localhost/");
  const nav = page.getByRole("navigation", { name: "Main", exact: true });
  const tools = nav.getByRole("button", { name: "Tools", exact: true });
  const today = nav.getByRole("link", { name: "Today", exact: true });
  await tools.click();
  await nav.getByRole("link", { name: "Records", exact: true }).click();
  await expect(page).toHaveURL(/\/records$/);
  await page.goBack();
  await expect(today).toHaveAttribute("aria-current", "page");
  await expect(today).toBeInViewport({ ratio: 1 });
  await expect(tools).toBeInViewport({ ratio: 1 });
});
