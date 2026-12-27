import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import type { Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";

const site = createServer((_, res) => {
  res.setHeader("content-type", "text/html; charset=utf-8");
  res.end(`<!doctype html><title>Private page heading</title>
    <style>body{background:#ba0013;height:3600px;margin:0;font-family:sans-serif}
    article{position:absolute;top:1100px;left:48px;width:460px;height:260px;background:#00df84}
    </style><p>Do not copy this section</p><article>Orders this week</article>`);
});
test.beforeAll(async () => {
  await new Promise<void>((done) => site.listen(0, "127.0.0.1", done));
});
test.afterAll(() => site.close());

const fixtureUrl = () => "http://127.0.0.1:" + (site.address() as AddressInfo).port + "/";
async function createTab(app: Stage, ws: string) {
  const url = fixtureUrl();
  return ((await app.call("browser.open", { url }, ws)) as { id: string }).id;
}

const review = (page: Page) => page.getByRole("button", { name: "Review selection" });
const attach = (page: Page) => page.getByRole("button", { name: "Add to draft" });
const image = (page: Page) => page.getByRole("img", { name: /Live view of/ });
async function start(page: Page) {
  await expect(image(page)).toBeVisible({ timeout: 20000 });
  await page.getByRole("button", { name: "Ask about an area" }).click();
  await expect(page.locator('canvas[aria-label="Frozen page"]')).toBeVisible();
}
async function green(page: Page) {
  return page.locator('img[alt^="Live view of"]').evaluate((el) => {
    const ctx = new OffscreenCanvas(1, 1).getContext("2d")!;
    ctx.drawImage(el as HTMLImageElement, 151, 166, 1, 1, 0, 0, 1, 1);
    const [r, g] = ctx.getImageData(0, 0, 1, 1).data;
    return r! < 40 && g! > 180;
  });
}

test("only chosen pixels from a scrolled frame reach chat and only after Send", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Textile team");
  const tab = await createTab(app, ws);
  await app.call("browser.take", { tab }, ws);
  await app.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Compare this with last month.");
  await page.goto(app.url + "/browser?tab=" + tab);
  await expect(image(page)).toBeVisible({ timeout: 20000 });
  await app.call("browser.scroll", { tab, dy: 1000 }, ws);
  await expect.poll(() => green(page)).toBe(true);
  let uploads = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && new URL(r.url()).pathname === "/files") uploads++;
  });
  const before = await app.call("files.list", {}, ws);
  await start(page);
  await expect(review(page)).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Ask about an area" })).toBeFocused();
  await start(page);
  const expected = await page.locator('canvas[aria-label="Frozen page"]').evaluate((el) => {
    const c = document.createElement("canvas");
    c.width = 123;
    c.height = 67;
    c.getContext("2d")!.drawImage(el as HTMLCanvasElement, 120, 140, 123, 67, 0, 0, 123, 67);
    return c.toDataURL();
  });
  await app.call("browser.scroll", { tab, dy: 1000 }, ws);
  await expect.poll(() => green(page)).toBe(false);
  await page.getByText("Set the area in pixels").press("Enter");
  for (const [name, value] of [
    ["Left edge", "120"],
    ["Top edge", "140"],
    ["Width", "123"],
    ["Height", "67"],
  ] as const)
    await page.getByRole("spinbutton", { name }).fill(value);
  await review(page).press("Enter");
  const modal = page.getByRole("dialog", { name: "Review selection" });
  await expect(modal.getByText(/Textile team/)).toBeVisible();
  await expect(modal.getByText("Owner devices only")).toBeVisible();
  await expect(modal.getByText(/Your current draft will be kept/)).toBeVisible();
  await modal.getByLabel("Add a question").fill("What changed?");
  await expect(modal.locator("canvas")).toHaveJSProperty("width", 123);
  expect(
    (await modal.locator("canvas").evaluate((c) => (c as HTMLCanvasElement).toDataURL())) === expected,
  ).toBe(true);
  await page.screenshot({ path: info.outputPath("review.png") });
  await attach(page).press("Enter");
  await expect(box).toHaveValue("Compare this with last month.\n\nWhat changed?");
  await expect(page.getByText("On device", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Save in Files" })).toHaveCount(0);
  expect(uploads).toBe(0);
  expect(await app.call("files.list", {}, ws)).toEqual(before);
  expect(await app.call("browser.annotations", { tab }, ws)).toEqual([]);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(await app.call("browser.tab", { tab }, ws)).toMatchObject({ state: "person" });
  expect(
    await page.evaluate(() =>
      Object.entries(localStorage)
        .filter(([k]) => k.startsWith("chausar.chat-draft"))
        .some(([, v]) => /data:image|Private page|127\.0\.0\.1|selection\.png/.test(v)),
    ),
  ).toBe(false);
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const sent = await page.getByRole("img", { name: "Page selection.png" }).evaluate(async (el) => {
    const pic = el as HTMLImageElement;
    await pic.decode();
    const copy = document.createElement("canvas");
    copy.width = pic.naturalWidth;
    copy.height = pic.naturalHeight;
    copy.getContext("2d")!.drawImage(pic, 0, 0);
    return copy.toDataURL();
  });
  expect(sent === expected).toBe(true);
  expect(uploads).toBe(1);
});

test("a crop beside a shared conversation stays in that conversation and can be discarded", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Trading room");
  const tab = await createTab(app, ws);
  const { id } = (await app.call("conversations.create", { title: "Order check" }, ws)) as { id: string };
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/chat/" + id + "?panel=browser-tab:" + tab, ws);
  await start(page);
  const select = async () => {
    const canvas = page.locator('canvas[aria-label="Frozen page"]');
    const { width, height } = (await canvas.boundingBox())!;
    // Wait for the phone dialog to settle and let the canvas receive the drag.
    await canvas.dragTo(canvas, {
      sourcePosition: { x: width * 0.7, y: height * 0.65 },
      targetPosition: { x: width * 0.3, y: height * 0.35 },
    });
    await expect(review(page)).toBeEnabled();
    await review(page).click();
  };
  await select();
  const modal = page.getByRole("dialog", { name: "Review selection" });
  await expect(modal.getByText(/Trading room.*Order check/)).toBeVisible();
  await expect(modal.getByText("Open invitation")).toBeVisible();
  await expect(modal.getByText(/Sending adds the picture/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("phone.png") });
  await modal.getByRole("button", { name: "Discard" }).click();
  await expect(modal).toBeHidden();
  await expect(page.getByRole("button", { name: "Remove Page selection.png" })).toHaveCount(0);
  const joined = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Order viewer" }),
  });
  expect((await joined.json()).ok.role).toBe("viewer");
  await start(page);
  await select();
  await expect(modal.getByText("Shared workspace · One other device")).toBeVisible();
  await expect(modal.getByText("Open invitation")).toHaveCount(0);
  await modal.getByLabel("Add a question").fill("Check these orders.");
  await attach(page).click();
  await expect(page.getByRole("button", { name: "Remove Page selection.png" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: /Message/ }).last()).toHaveValue("Check these orders.");
  expect(await app.call("messages.list", { conversation_id: id }, ws)).toEqual([]);
  expect(await app.call("browser.annotations", { tab }, ws)).toEqual([]);
});

test("a watched page settles at the last scroll and same-title tabs keep distinct profiles", async ({
  app,
  page,
}, info) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Pattern research");
  const tab = await createTab(app, ws);
  await app.open(page, "/browser?tab=" + tab, ws);
  await expect(image(page)).toBeVisible({ timeout: 20000 });
  await expect.poll(() => green(page)).toBe(false);
  await app.call("browser.scroll", { tab, dy: 1000 }, ws);
  await expect.poll(() => green(page)).toBe(true);
  await expect(await app.call("browser.tab", { tab }, ws)).toMatchObject({ state: "agent" });
  const newTab = page.getByRole("button", { name: "New tab", exact: true });
  const dialog = page.getByRole("dialog", { name: "New tab" });
  const address = dialog.getByLabel("Address");
  const picker = dialog.getByRole("combobox", { name: "Browser profile" });
  await newTab.press("Enter");
  await expect(picker).toHaveText("Shared");
  await address.fill(fixtureUrl());
  await dialog.getByRole("button", { name: "New profile" }).press("Enter");
  const profile = page.getByRole("dialog", { name: "New profile" });
  await profile.getByLabel("Name", { exact: true }).fill("Samples");
  await profile.getByRole("button", { name: "Make profile" }).press("Enter");
  await expect(address).toHaveValue(fixtureUrl());
  await expect(picker).toHaveText("Samples");
  await expect(dialog.getByText("No agents may use it")).toBeVisible();
  await page.screenshot({ path: info.outputPath("profile.png") });
  await address.press("Enter");
  await expect(dialog).toHaveCount(0, { timeout: 20000 });
  const first = page.getByRole("button", { name: /Private page heading.*Shared/ });
  const second = page.getByRole("button", { name: /Private page heading.*Samples/ });
  await expect(first).toBeVisible();
  await expect(second).toBeVisible();
  await expect(image(page)).toBeVisible({ timeout: 20000 });
  await expect.poll(() => green(page)).toBe(false);
  const profiles = (await app.call("browser.profiles", {}, ws)) as { id: string; name: string }[];
  const id = profiles.find((p) => p.name === "Samples")!.id;
  const tabs = (await app.call("browser.tabs", {}, ws)) as { id: string; profile_id: string }[];
  expect(tabs).toHaveLength(2);
  expect(tabs.find((x) => x.id !== tab)?.profile_id).toBe(id);
  expect(tabs.find((x) => x.id === tab)?.profile_id).not.toBe(id);
  const badge = page.getByRole("button", { name: "Manage browser profile Samples" });
  await badge.click();
  const details = page.getByRole("dialog", { name: "Samples" });
  await expect(details.getByText("Agents that may use it")).toBeVisible();
  await details.getByRole("button", { name: "Done" }).click();
  await expect(details).toHaveCount(0);
  await expect(image(page)).toBeVisible();
  await page.setViewportSize({ width: 390, height: 844 });
  await newTab.click();
  await expect(picker).toHaveText("Samples");
  await picker.click();
  await page.getByRole("option", { name: "Shared", exact: true }).click();
  await expect(dialog.getByText("Shared by all agents")).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Open tab", exact: true })).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await first.click();
  await expect(image(page)).toBeVisible({ timeout: 20000 });
  await expect.poll(() => green(page)).toBe(true);
  await page.screenshot({ path: info.outputPath("profile-phone.png") });
  await second.click();
  await expect.poll(() => green(page)).toBe(false);
  await badge.click();
  await expect(details).toBeVisible();
  await details.getByLabel("Name", { exact: true }).fill("Campaign");
  await details.getByRole("button", { name: "Rename", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Campaign" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "Manage browser profile Campaign" })).toBeVisible();
  await expect(image(page)).toBeVisible();
  await expect.poll(() => green(page)).toBe(false);
  await app.open(page, "/settings/browser", ws);
  await page.getByRole("button", { name: "Campaign", exact: true }).click();
  await expect(
    page.getByRole("dialog", { name: "Campaign" }).getByLabel("Name", { exact: true }),
  ).toHaveValue("Campaign");
});
