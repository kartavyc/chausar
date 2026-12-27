import { test, expect } from "./fixtures";

test("a new workspace exposes the tools, preserves three separate drafts and saves an income target", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("North studio");
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  for (const name of ["Work", "Plans", "Dashboards", "Content", "Inbox", "Files", "Workflows"])
    await expect(page.getByRole("link", { name, exact: true })).toBeVisible();
  await main.getByRole("button", { name: "Set a goal" }).click();
  const dialog = page.getByRole("dialog");
  await dialog.locator("input").first().fill("5600");
  await dialog.getByRole("button", { name: "Save" }).click();
  await expect(dialog).toHaveCount(0);
  await expect
    .poll(async () => ((await app.call("money.goal", {}, ws)) as { goal_minor: number }).goal_minor)
    .toBe(560000);
  const editor = main.locator("textarea").first();
  await editor.fill("A private home draft");
  const open = async (name: string) => page.getByRole("link", { name, exact: true }).click();
  await open("Plans");
  await main.getByRole("button", { name: "Grow an existing business" }).click();
  await expect(editor).toHaveValue(/seven-day test/);
  await open("Chat");
  await main.getByRole("button", { name: "Plan this week" }).click();
  await expect(editor).toHaveValue(/open tasks/);
  await open("Home");
  await expect(editor).toHaveValue("A private home draft");
  await open("Plans");
  await expect(editor).toHaveValue(/seven-day test/);
  await open("Chat");
  await expect(editor).toHaveValue(/open tasks/);
  expect(await app.call("conversations.list", { limit: 5 }, ws)).toEqual([]);
});

test("Gmail opens its own sign-in tab, waits for verification and stays distinct from calendar", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Tab check");
  const server = (await app.call(
    "mcp.add",
    { name: "Composio Connect", transport: { kind: "http", url: "https://connect.composio.dev/mcp" } },
    ws,
  )) as { id: string };
  const link = "https://connect.composio.dev/link/ln_demo";
  await page.context().route(link, (r) => r.fulfill({ body: "Test sign-in" }));
  let linked = false;
  const starts: string[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((msg) => {
      const f = JSON.parse(String(msg));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id: f.id, ok }));
      if (f.op === "mcp.list") return reply([{ ...server, state: "ready", signed_in: true }]);
      if (f.op === "mcp.app_sign_in") {
        starts.push(f.input.app);
        return reply(link);
      }
      if (f.op === "mcp.app_linked")
        return reply(linked && f.input.id === server.id && f.input.app === "gmail");
      host.send(msg);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await app.open(page, "/connections", ws);
  const main = page.getByRole("main");
  await main.getByRole("button", { name: "Mail and calendar" }).click();
  await expect(main.getByRole("button", { name: "Discord", exact: true })).toHaveCount(0);
  await main.getByRole("button", { name: "Gmail", exact: true }).click();
  const tab = page.context().waitForEvent("page");
  await page.getByRole("button", { name: "Connect Gmail", exact: true }).click();
  const opened = await tab;
  await expect(opened).toHaveURL(link);
  await expect(page.getByText("Finish in your browser")).toBeVisible();
  await expect(main.getByText("Ready in chat")).toHaveCount(0);
  linked = true;
  await opened.close();
  await page.evaluate(() => window.dispatchEvent(new Event("focus")));
  await expect(page.getByText("Gmail is linked through Composio")).toBeVisible({ timeout: 10000 });
  await expect(main.getByText("Ready in chat")).toBeVisible();
  expect(starts).toEqual(["gmail"]);
  expect(await app.call("connections.list", {}, ws)).toEqual([]);
  await main.getByRole("button", { name: "Google Calendar", exact: true }).click();
  await expect(page.getByRole("button", { name: "Connect Google Calendar", exact: true })).toBeVisible();
});
