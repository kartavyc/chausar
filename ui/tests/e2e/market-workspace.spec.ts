import { cpSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { Locator, Page } from "@playwright/test";
import type { Agent, MarketDetail, MarketInstalled, McpServer, Me, Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { namedAccounts } from "./named-accounts";
import { pairMember } from "./pair-member";

const button = (root: Locator | Page, name: string) => root.getByRole("button", { name, exact: true });
const panel = (page: Page) =>
  page.getByRole("complementary", { name: "Details" }).or(page.getByRole("dialog", { name: "विवरण" }));

async function narrow(page: Page) {
  await page.setViewportSize({ width: 390, height: 780 });
  await page.emulateMedia({ colorScheme: "dark" });
  await page.addInitScript(() => {
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
  });
}

test("a second owner sees a new skill, removes it in Hindi and invalidates the first window without sending its draft", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Meera Stationery");
  const other = await app.workspace("Pine Furniture");
  const phone = await browser.newPage();
  try {
    await narrow(phone);
    await app.open(phone, "/market?view=installed", ws);
    await expect(phone.getByRole("main")).toContainText("कार्यक्षेत्र · Meera Stationery");
    await page.setViewportSize({ width: 1280, height: 850 });
    await app.open(page, "/chat/new", ws);
    const original = page.locator("textarea[data-message]").last();
    await original.fill("Keep the quote for Asha here");
    await page.goto(app.url + "/market");
    await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("payment reminder");
    await button(page, "Payment reminder").press("Enter");
    await button(panel(page), "Install").press("Enter");
    const review = page.getByRole("dialog", { name: "Install Payment reminder?" });
    await expect(review).toContainText("Meera Stationery");
    await button(review, "Install").press("Enter");
    const installed = page.getByRole("dialog", { name: "Payment reminder is installed" });
    await button(installed, "Try in chat").press("Enter");
    const task = page.getByRole("dialog", { name: /New chat with/ });
    await task.locator("textarea").fill("Prepare a reminder for Meera, invoice 12");
    await page.keyboard.press("Escape");
    await expect(button(installed, "Resume task draft")).toBeVisible();
    expect(await app.call("skills.read", { name: "payment-reminder" }, ws)).toMatchObject({
      text: expect.stringContaining("Pick the tone"),
    });
    expect(await app.call("market.installed", {}, other)).toMatchObject({ items: [] });
    const search = phone.getByRole("searchbox", { name: "बाज़ार में खोजें" });
    await search.fill("भुगतान की याद");
    await button(phone, "भुगतान की याद").press("Enter");
    const remove = button(panel(phone), "हटाएँ");
    await remove.press("Enter");
    const question = phone.getByRole("dialog", { name: "भुगतान की याद हटाएँ?" });
    await expect(question).toContainText("Meera Stationery");
    await expect(question).toContainText("संस्करण 1.0.0");
    await expect(question).toContainText("कौशल");
    await button(question, "रद्द करें").press("Enter");
    await expect(remove).toBeFocused();
    await remove.press("Enter");
    await button(question, "हटाएँ").press("Enter");
    const receipt = phone.getByRole("dialog", { name: "हटा दिया गया · भुगतान की याद" });
    await expect(receipt).toContainText("Meera Stationery");
    expect(await receipt.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
    await button(receipt, "हो गया").press("Enter");
    await expect(search).toHaveValue("भुगतान की याद");
    await expect(button(phone, "भुगतान की याद")).toHaveCount(0);
    await expect(page.getByText("This installation changed. Close and review it again.")).toBeVisible();
    await expect(button(page, "Try in chat")).toHaveCount(0);
    await expect(button(page, "Install")).toHaveCount(0);
    expect(await app.call("market.installed", {}, ws)).toMatchObject({ items: [] });
    expect(
      ((await app.call("skills.list", {}, ws)) as Skill[]).some((s) => s.name === "payment-reminder"),
    ).toBe(false);
    expect(await app.call("runs.list", {}, ws)).toEqual([]);
    await page.goto(app.url + "/chat/new");
    await expect(original).toHaveValue("Keep the quote for Asha here");
  } finally {
    await phone.close();
  }
});

test("a Hindi owner runs a local first task, archives just that agent and keeps its skill", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Usha Workshop");
  await narrow(page);
  await app.open(page, "/market", ws);
  await page.getByRole("searchbox", { name: "बाज़ार में खोजें" }).fill("हफ़्ते की रिपोर्ट लिखने वाला");
  const name = "हफ़्ते की रिपोर्ट लिखने वाला";
  await button(page, name).click();
  await button(panel(page), "इंस्टॉल करें").click();
  await button(page.getByRole("dialog", { name: name + " इंस्टॉल करें?" }), "इंस्टॉल करें").click();
  const installed = page.getByRole("dialog", { name: name + " इंस्टॉल हो गया" });
  await expect(installed).toContainText("Usha Workshop");
  await button(installed, "पहला काम शुरू करें").click();
  const task = page.getByRole("dialog", { name: /के साथ पहला काम/ });
  const prompt = "इस हफ़्ते की रिपोर्ट बनाएँ।";
  await task.locator("textarea").fill(prompt);
  const result = "इस हफ़्ते कोई बकाया नहीं है।";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "skills.read", input: { name: "weekly-summary" } } }),
      () => ({ text: result }),
    ],
  });
  await button(task, "काम चलाएँ").click();
  await expect(installed.getByText(result, { exact: true })).toBeVisible();
  const [{ agent_id }] = (await app.call("runs.list", {}, ws)) as [{ agent_id: string }];
  await button(installed, "हो गया").click();
  await button(panel(page), "हटाएँ").click();
  const question = page.getByRole("dialog", { name: name + " हटाएँ?" });
  await expect(question).toContainText("संग्रह");
  await expect(question).toContainText("Weekly summary");
  await button(question, "हटाएँ").click();
  const removed = page.getByRole("dialog", { name: "हटा दिया गया · " + name });
  await expect(removed).toContainText("Weekly summary");
  expect(await app.call("agents.get", { id: agent_id }, ws)).toMatchObject({ state: "archived" });
  expect(await app.call("market.installed", {}, ws)).toMatchObject({ items: [{ id: "weekly-summary" }] });
  expect(await app.call("runs.list", {}, ws)).toHaveLength(1);
});

test("an open removal review never follows a replacement copy", async ({ app, page }) => {
  const ws = await app.workspace("Estimate desk");
  const ref = { kind: "skill", id: "payment-reminder", source: "chausar" };
  const detail = (await app.call("market.get", ref, ws)) as MarketDetail;
  const install = async () =>
    (await app.call("market.install", { ...ref, content: detail.content }, ws)) as MarketInstalled;
  const first = await install();
  await app.open(page, "/market?view=installed", ws);
  await button(page, "Payment reminder").click();
  await button(panel(page), "Remove").click();
  const question = page.getByRole("dialog", { name: "Remove Payment reminder?" });
  await expect(question).toContainText("Estimate desk");
  await app.call("market.remove", { installation: first.installation }, ws);
  const second = await install();
  expect(second.installation).not.toBe(first.installation);
  await expect(question.getByRole("alert")).toContainText("This installation changed");
  await expect(button(question, "Remove")).toHaveCount(0);
  await button(question, "Done").click();
  await expect(button(panel(page), "Remove")).toBeVisible();
  expect(await app.call("market.installation", { installation: second.installation }, ws)).toMatchObject({
    id: ref.id,
  });
});

test("a member with view-only agent access can neither assign the installed skill nor change installations", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Shared invoices");
  const lead = ((await app.call("agents.list", {}, ws)) as Agent[]).find((a) => a.lead)!;
  const ref = { kind: "skill", id: "payment-reminder" };
  const detail = (await app.call("market.get", ref, ws)) as MarketDetail;
  await app.call("market.install", { ...ref, content: detail.content }, ws);
  const member = await pairMember(app, ws);
  const { device_id } = (await member.call("people.me", {}, ws)) as Me;
  await page.goto(app.url + "/#token=" + member.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/market?view=installed&panel=package:skill/payment-reminder@chausar&install=1");
  await expect(panel(page).getByRole("heading", { name: "Payment reminder", exact: true })).toBeVisible();
  await expect(button(page, "Remove")).toHaveCount(0);
  await expect(button(page, "Install")).toHaveCount(0);
  await app.call("devices.set_agents", { id: device_id, workspace_id: ws, agents: { [lead.id]: "view" } });
  await expect(panel(page).getByRole("alert")).toContainText("Agent assignments do not include this action.");
  await expect(panel(page)).not.toContainText("Payment reminder");
  await expect(page.getByRole("main")).not.toContainText("Payment reminder");
  await expect(button(page, "Try in chat")).toHaveCount(0);
  await expect(button(page, "Install")).toHaveCount(0);
  await expect(page.getByRole("link", { name: "View saved apps" })).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("Installed opens the current workspace’s saved apps and removes only the reviewed connection", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio East");
  const other = await app.workspace("Studio West");
  const notes = await namedAccounts();
  try {
    const add = async (workspace: string) =>
      (await app.call(
        "mcp.add",
        {
          name: "Estimates",
          transport: { kind: "http", url: notes.url },
        },
        workspace,
      )) as McpServer;
    const base = await add(ws);
    const keep = await add(other);
    await app.call("mcp.add_account", { id: base.id, label: "Quotes", token: "local-first" }, ws);
    await app.open(page, "/market?view=installed", ws);
    await page.getByRole("link", { name: "View saved apps" }).click();
    await expect(page.getByRole("radio", { name: "Added", exact: true })).toBeChecked();
    await page.getByRole("button", { name: /Estimates · Quotes/ }).click();
    const review = page.getByRole("dialog", { name: "127.0.0.1" });
    await expect(review).toContainText("Studio East");
    await button(review, "Check tools").click();
    await review.getByRole("button", { name: /lookup/ }).click();
    await expect(button(review, "Try in chat")).toBeEnabled();
    await button(review, "Remove from workspace").click();
    await button(page.getByRole("dialog", { name: "Remove this connection?" }), "Remove").click();
    await expect(review.getByRole("status")).toContainText("Removed Estimates · Quotes");
    expect(await app.call("mcp.list", {}, ws)).toMatchObject([{ id: base.id }]);
    expect(await app.call("mcp.list", {}, other)).toMatchObject([{ id: keep.id }]);
    expect(notes.calls).toEqual([]);
  } finally {
    notes.server.close();
    notes.server.closeAllConnections();
  }
});

test("a folder change refreshes the rejected review and requires a new installation decision", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local receipts");
  let holdEvents = false;
  let removes = 0;
  await page.routeWebSocket("**/rpc", (client) => {
    const host = client.connectToServer();
    client.onMessage((raw) => {
      if (JSON.parse(String(raw)).op === "market.remove") removes++;
      host.send(raw);
    });
    host.onMessage((raw) => {
      if (holdEvents && JSON.parse(String(raw)).event) return;
      client.send(raw);
    });
  });
  const folder = join(app.home, "local-skills");
  const item = join(folder, "payment-reminder");
  cpSync(new URL("../../../catalog/skills/payment-reminder", import.meta.url), item, { recursive: true });
  const manifest = join(item, "package.yaml");
  const original = readFileSync(manifest, "utf8").replace(
    "  id: chausar\n  name: Chausar",
    "  id: studio\n  name: Studio",
  );
  writeFileSync(manifest, original);
  const source = (await app.call(
    "market.source_add",
    { kind: "folder", location: folder, title: "Office" },
    ws,
  )) as { id: string };
  await app.open(
    page,
    "/market?panel=package:" + encodeURIComponent("skill/payment-reminder@" + source.id),
    ws,
  );
  await button(panel(page), "Install").click();
  const review = page.getByRole("dialog", { name: "Install Payment reminder?" });
  await expect(review).toContainText("1.0.0");
  writeFileSync(manifest, original.replace("version: 1.0.0", "version: 1.1.0"));
  await button(review, "Install").click();
  const changed = page.getByRole("dialog", { name: "Payment reminder", exact: true });
  await expect(changed).toContainText("This package changed.");
  await expect(button(changed, "Install")).toHaveCount(0);
  expect(await app.call("market.installed", {}, ws)).toMatchObject({ items: [] });
  await button(changed, "Done").click();
  await expect(panel(page)).toContainText("Version 1.1.0");
  await button(panel(page), "Install").click();
  await expect(review).toContainText("1.1.0");
  await button(review, "Install").click();
  await expect(page.getByRole("dialog", { name: "Payment reminder is installed" })).toContainText(
    "Version 1.1.0",
  );
  expect(await app.call("market.installed", {}, ws)).toMatchObject({
    items: [{ installed: { version: "1.1.0" } }],
  });

  // A change to the same installation id must also stop removal, even
  // before the window hears an event. All operation replies are real.
  await button(page.getByRole("dialog", { name: "Payment reminder is installed" }), "Done").click();
  await button(panel(page), "Remove").click();
  const removal = page.getByRole("dialog", { name: "Remove Payment reminder?" });
  await expect(removal).toContainText("Version 1.1.0");
  holdEvents = true;
  writeFileSync(manifest, original.replace("version: 1.0.0", "version: 1.2.0"));
  const newer = (await app.call(
    "market.get",
    { kind: "skill", id: "payment-reminder", source: source.id },
    ws,
  )) as MarketDetail;
  await app.call(
    "market.update",
    { installation: newer.installed!.installation, content: newer.update_changes!.content },
    ws,
  );
  await button(removal, "Remove").click();
  await expect(removal.getByRole("alert")).toContainText("This installation changed");
  expect(removes).toBe(0);
  await button(removal, "Done").click();
  await expect(panel(page)).toContainText("Version 1.2.0");
  await button(panel(page), "Remove").click();
  await expect(removal).toContainText("Version 1.2.0");
});
