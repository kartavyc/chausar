import { readFile } from "node:fs/promises";
import { expect, test } from "./fixtures";
import type { Dashboard } from "../../src/contracts";

test("present live dashboard pages without edit controls and exit by keyboard", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Sales review");
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Team review",
      pages: [
        { title: "Today", widgets: [{ kind: "stat", title: "All leads", query: { type: "lead" } }] },
        {
          title: "Next steps",
          widgets: [{ kind: "text", title: "Actions", options: { text: "Review open quotes" } }],
        },
      ],
    },
    ws,
  )) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("button", { name: "Full screen" }).click();
  const show = page.getByRole("dialog", { name: "Dashboard presentation" });
  await expect(show.getByRole("region", { name: "All leads" })).toContainText("0");
  await expect(show.getByRole("button", { name: "About All leads" })).toHaveCount(0);
  await show.getByRole("button", { name: "Next page" }).click();
  await expect(show.getByText("Review open quotes")).toBeVisible();
  await show.getByRole("button", { name: "Rotate every 20 seconds" }).click();
  await show.getByRole("button", { name: "Pause slides" }).click();
  await page.keyboard.press("ArrowLeft");
  await app.call("objects.create", { type: "lead", fields: { name: "Test lead" } }, ws);
  await show.getByRole("button", { name: "Refresh dashboard" }).click();
  await expect(show.getByRole("region", { name: "All leads" })).toContainText("1");
  await page.screenshot({ path: info.outputPath("presentation.png") });
  await page.keyboard.press("Escape");
  await expect(show).toHaveCount(0);
});

test("ask about displayed figures without sending underlying records or editing the board", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Monthly figures");
  await app.call("objects.create", { type: "lead", fields: { name: "Should stay private" } }, ws);
  const d = (await app.call("dashboards.from_template", { template: "sales" }, ws)) as Dashboard;
  app.ai.asked = [];
  let request = "";
  page.on("websocket", (ws) =>
    ws.on("framesent", ({ payload }) => {
      if (String(payload).includes('"op":"dashboards.page_ask"')) request = String(payload);
    }),
  );
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("button", { name: "Ask about this page" }).click();
  const ask = page.getByRole("dialog", { name: "Ask about this page" });
  await expect(ask).toContainText("without chat history");
  const share = ask.getByRole("checkbox", { name: "Include the figures shown above" });
  await expect(share).not.toBeChecked();
  await expect(ask).toContainText("New leads by week");
  await share.check();
  await ask.getByLabel("Your question").fill("What do these numbers show?");
  await ask.getByRole("button", { name: "Ask", exact: true }).click();
  await expect(ask.getByRole("status")).toContainText("Here is a short answer.", { timeout: 12000 });
  expect(request).toContain("New leads by week");
  expect(request).not.toContain("Should stay private");
  const prompt = app.ai.asked.find((r) => JSON.stringify(r.input).includes("What do these numbers show?"));
  expect(prompt).toBeDefined();
  expect(prompt?.tools ?? []).toEqual([]);
  expect(JSON.stringify(prompt?.input)).toContain("New leads by week");
  expect(JSON.stringify(prompt?.input)).not.toContain("Should stay private");
  expect(request).not.toContain("agent_id");
  expect(request).not.toContain("conversation_id");
  expect(await app.call("dashboards.get", { id: d.id }, ws)).toMatchObject({ version: d.version });
});

test("presentation remains usable in a desktop webview without native full screen", async ({ page, app }) => {
  const ws = await app.workspace("Desktop review");
  const d = (await app.call("dashboards.from_template", { template: "customers" }, ws)) as Dashboard;
  await page.addInitScript(() => Object.defineProperty(document, "fullscreenEnabled", { value: false }));
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("button", { name: "Full screen" }).click();
  const show = page.getByRole("dialog", { name: "Dashboard presentation" });
  await expect(show.getByRole("region", { name: "By city" })).toBeVisible();
  await show.getByRole("button", { name: "End presentation" }).click();
  await expect(show).toHaveCount(0);
});

test("download a standalone page, open the previewed link and revoke it", async ({ page, app }) => {
  const ws = await app.workspace("Share preview");
  const d = (await app.call("dashboards.from_template", { template: "customers" }, ws)) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  const more = page.getByRole("main").getByRole("button", { name: "More", exact: true });
  await more.click();
  const downloaded = page.waitForEvent("download");
  await page.getByRole("menuitem", { name: "Download as a page" }).click();
  const report = await downloaded;
  expect(await readFile(await report.path(), "utf8")).toContain("By city");
  await more.click();
  await page.getByRole("menuitem", { name: "Share a read-only link" }).click();
  await expect(page.getByText(/only on this computer/)).toBeVisible();
  await page.getByRole("combobox", { name: "Who can open it" }).click();
  await page.getByRole("option", { name: "Anyone with the link until I close it" }).click();
  await expect(page.getByText(/Anyone who has the link can see this page/)).toBeVisible();
  await page.getByRole("button", { name: "Make a link" }).click();
  const open = page.getByRole("link", { name: "Open shared page" });
  const popup = page.waitForEvent("popup");
  await open.click();
  const shared = await popup;
  await expect(shared.getByText("By city").first()).toBeVisible();
  const url = shared.url();
  expect(url.startsWith(app.url + "/p/")).toBe(true);
  await shared.close();
  await page.keyboard.press("Escape");
  await more.click();
  await page.getByRole("menuitem", { name: "Stop sharing by link" }).click();
  await expect.poll(async () => (await page.request.get(url)).status()).toBe(404);
});
test("a client needs the separate passcode, including after a successful visit", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Client review");
  const d = (await app.call("dashboards.from_template", { template: "customers" }, ws)) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  const more = page.getByRole("main").getByRole("button", { name: "More", exact: true });
  await more.click();
  await page.getByRole("menuitem", { name: "Share a read-only link" }).click();
  await expect(page.getByText(/Access ends after 7 days/)).toBeVisible();
  await page.screenshot({ path: info.outputPath("private-preview.png") });
  await page.getByRole("button", { name: "Make a link" }).click();
  const dialog = page.getByRole("dialog");
  const code = await dialog.getByLabel("Passcode", { exact: true }).inputValue();
  const url = await dialog.getByLabel("Link", { exact: true }).inputValue();
  expect(code.length).toBeGreaterThan(20);
  expect(url).not.toContain(code);
  await page.setViewportSize({ width: 390, height: 740 });
  await expect(dialog.getByRole("button", { name: "Copy passcode" })).toBeVisible();
  expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBeTruthy();
  const client = await page
    .context()
    .browser()!
    .newPage({ viewport: { width: 390, height: 740 } });
  try {
    await client.goto(url);
    await expect(client.getByText("By city")).toHaveCount(0);
    await client.screenshot({ path: info.outputPath("unlock.png") });
    await client.getByLabel("Passcode").fill("wrong");
    await client.getByRole("button").click();
    await expect(client.getByRole("alert")).toContainText("did not match");
    await client.getByLabel("Passcode").fill(code);
    await client.getByRole("button").click();
    await expect(client.getByText("By city").first()).toBeVisible();
    expect(client.url()).toBe(url);
    await client.goto(url);
    await expect(client.getByLabel("Passcode")).toBeVisible();
    await dialog.getByRole("button", { name: "Done" }).click();
    await page.setViewportSize({ width: 1280, height: 800 });
    await more.click();
    await page.getByRole("menuitem", { name: "Stop sharing by link" }).click();
    await expect
      .poll(async () => (await client.request.post(url, { form: { passcode: code } })).status())
      .toBe(404);
  } finally {
    await client.close();
  }
});
