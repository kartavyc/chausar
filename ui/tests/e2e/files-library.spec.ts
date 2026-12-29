import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import type { Me } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { pairMember } from "./pair-member";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const dialog = (page: Page) => page.getByRole("dialog", { name: "Recent on this device" });
const recent = (page: Page) =>
  page.evaluate(() => Object.entries(localStorage).filter(([key]) => key.startsWith("chausar.recentFiles.")));

test("a recent file follows a move after restart and never opens a replacement", async ({
  page,
  app,
  browser,
}) => {
  const ws = await app.workspace("Fictional tea counter");
  const file = (await app.call("files.write", { path: "Quotes/April.txt", text: "Assam price 73" }, ws)) as {
    id: string;
  };
  await app.open(page, "/files", ws);
  await button(page, "Quotes").click();
  await button(page, "April.txt").click();
  await expect(page.getByText("Assam price 73")).toBeVisible();
  await expect.poll(async () => JSON.stringify(await recent(page))).toContain(file.id);
  const saved = JSON.stringify(await recent(page));
  for (const privateText of ["Quotes", "April.txt", "Assam price", app.token])
    expect(saved).not.toContain(privateText);

  const other = await browser.newPage();
  try {
    await app.open(other, "/files", ws);
    await button(other, "Recent").click();
    await expect(dialog(other)).toContainText("Files and folders you open here will appear in this list.");
  } finally {
    await other.close();
  }

  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  await app.call("files.move", { from: "Quotes/April.txt", to: "Sales/May.txt" }, ws);
  await page.goto(app.url + "/files");
  await button(page, "Recent").click();
  await dialog(page).getByRole("button", { name: "Sales/May.txt", exact: true }).click();
  await expect(page.getByText("Assam price 73")).toBeVisible();
  expect(new URL(page.url()).searchParams.get("path")).toBe("Sales");
  await app.call("files.remove", { path: "Sales/May.txt" }, ws);
  await expect(page.getByText("Assam price 73")).toHaveCount(0);
  await app.call("files.write", { path: "Sales/May.txt", text: "Different order" }, ws);
  await button(page, "Recent").click();
  await expect(dialog(page)).toContainText("Some items are no longer available here.");
  await expect(dialog(page)).not.toContainText("May.txt");
  await dialog(page).getByRole("button", { name: "Clear recent list" }).click();
  await expect(dialog(page)).toContainText("Files and folders you open here will appear in this list.");
  expect(JSON.stringify(await recent(page))).not.toContain(file.id);
});

test("empty folders refresh across clients, survive a rename in Hindi and reject name reuse", async ({
  page,
  app,
}) => {
  test.skip(process.platform !== "darwin", "Directory identity requires a disk with birth times");
  const ws = await app.workspace("Tea receipts");
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/files", ws);
  await expect(button(page, "हाल के")).toBeVisible();
  const member = await pairMember(app, ws);
  await member.call("files.mkdir", { path: "बिक्री/कल" }, ws);
  await button(page, "बिक्री").click();
  await button(page, "कल").click();
  await expect.poll(async () => JSON.stringify(await recent(page))).toMatch(/[a-f0-9]{32}\.[a-f0-9]{32}/);
  await page.goto(app.url + "/files");
  await member.call("files.move", { from: "बिक्री", to: "चाय" }, ws);
  await expect(button(page, "चाय")).toBeVisible();
  await button(page, "हाल के").click();
  const list = page.getByRole("dialog");
  await list.getByRole("button", { name: "चाय/कल", exact: true }).click();
  await expect(page.getByRole("navigation").getByText("कल", { exact: true })).toBeVisible();
  await page.goto(app.url + "/files");
  await button(page, "हाल के").click();
  await expect(list).toContainText("चाय/कल");
  await member.call("files.remove", { path: "चाय/कल" }, ws);
  await expect(list).toContainText("कुछ फ़ाइलें या फ़ोल्डर अब यहाँ उपलब्ध नहीं हैं।");
  await member.call("files.mkdir", { path: "चाय/कल" }, ws);
  await list.getByRole("button", { name: "फिर लोड करें" }).click();
  await expect(list).toContainText("कुछ फ़ाइलें या फ़ोल्डर अब यहाँ उपलब्ध नहीं हैं।");
  await expect(list).not.toContainText("चाय/कल");
});

test("a second login cannot inherit rows and a narrowed grant removes the open list and preview", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Two shopkeepers");
  const file = (await app.call("files.write", { path: "balance.txt", text: "Daily total 328" }, ws)) as {
    id: string;
  };
  const agent = (await app.call("agents.create", { name: "Teapot" }, ws)) as { id: string };
  const member = await pairMember(app, ws);
  await app.open(page, "/files?file=" + file.id, ws);
  await expect.poll(async () => JSON.stringify(await recent(page))).toContain(file.id);
  await page.goto(app.url + "/#token=" + member.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/files");
  await button(page, "Recent").click();
  await expect(dialog(page)).toContainText("Files and folders you open here will appear in this list.");
  await page.keyboard.press("Escape");
  await button(page, "balance.txt").click();
  await expect(page.getByText("Daily total 328")).toBeVisible();
  await button(page, "Recent").click();
  await expect(dialog(page)).toContainText("balance.txt");
  expect(await recent(page)).toHaveLength(2);
  const me = (await member.call("people.me", {}, ws)) as Me;
  await app.call("devices.set_agents", {
    id: me.device_id,
    workspace_id: ws,
    agents: { [agent.id]: "view" },
  });
  await expect(page.getByText("Files are unavailable here.")).toBeVisible();
  await expect(dialog(page)).toHaveCount(0);
  await expect(page.getByText("Daily total 328")).toHaveCount(0);
  await expect(page.getByText("balance.txt")).toHaveCount(0);
});

test("create a workspace folder, refresh an outside change and keep another workspace separate", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("South stationery");
  const other = await app.workspace("North stationery");
  const member = await pairMember(app, ws);
  await app.open(page, "/files", ws);
  await button(page, "New folder").click();
  const form = page.getByRole("dialog", { name: "New folder" });
  await expect(form).toContainText(
    "People and agents with access to Files in South stationery can use this folder.",
  );
  const name = form.getByRole("textbox", { name: "Folder name" });
  await name.fill("../Other");
  await expect(button(page, "Create and open")).toBeDisabled();
  await name.fill("Orders");
  await name.press("Enter");
  await expect(page.getByText("This folder is empty")).toBeVisible();
  expect(await member.call("files.list", { path: "Orders" }, ws)).toEqual([]);
  await expect(member.call("files.list", { path: "Orders" }, other)).rejects.toThrow(
    "That is not in this workspace.",
  );
  mkdirSync(join(app.home, "files", ws, "Orders", "Outside"));
  await button(page, "Refresh files").click();
  await expect(button(page, "Outside")).toBeVisible();
  await member.call("files.write", { path: "Orders/details.txt", text: "100 pens" }, ws);
  await button(page, "details.txt").click();
  await expect(page.getByText("100 pens")).toBeVisible();
  await button(page, "Recent").click();
  const row = dialog(page).getByRole("listitem").filter({ hasText: "Orders/details.txt" });
  await row.hover();
  await row.getByRole("button", { name: "Remove Orders/details.txt from recent" }).click();
  await expect(row).toHaveCount(0);
  expect(await member.call("files.read", { path: "Orders/details.txt" }, ws)).toMatchObject({
    text: "100 pens",
  });
  await page.keyboard.press("Escape");
  // Same browser storage, a different window with its own workspace selection.
  await app.call("files.write", { path: "North.txt", text: "Envelope count" }, other);
  const north = await page.context().newPage();
  try {
    await app.open(north, "/files", other);
    await expect(button(north, "North.txt")).toBeVisible();
    await button(north, "Recent").click();
    await expect(dialog(north)).toContainText("Files and folders you open here will appear in this list.");
  } finally {
    await north.close();
  }
});

test("a different folder at the same path requires a new visit before adding files", async ({
  app,
  page,
}) => {
  test.skip(process.platform !== "darwin", "Directory identity requires a disk with birth times");
  const ws = await app.workspace("Fabric samples");
  await app.call("files.mkdir", { path: "Orders" }, ws);
  await app.open(page, "/files?path=Orders", ws);
  await expect.poll(async () => (await recent(page)).length).toBe(1);
  await app.call("files.move", { from: "Orders", to: "Original" }, ws);
  await app.call("files.write", { path: "Orders/replacement.txt", text: "New folder" }, ws);
  await expect(page.getByText("Another folder has this name now. Open it again from Files.")).toBeVisible();
  await expect(button(page, "Upload")).toHaveCount(0);
  await expect(button(page, "replacement.txt")).toHaveCount(0);
  await button(page, "Recent").click();
  await dialog(page).getByRole("button", { name: "Original", exact: true }).click();
  await expect(page.getByText("This folder is empty")).toBeVisible();
});
