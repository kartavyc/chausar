import type { Page } from "@playwright/test";
import type { McpServer } from "@/contracts";
import { expect, test } from "./fixtures";
import { caller } from "./seed";

const address = "https://tools.orchard.example/mcp";
const entry = {
  transport: "http",
  url: address,
  auth: [{ kind: "link" }, { kind: "key", fields: [{ header: "Authorization", prefix: "Bearer " }] }],
};
async function review(page: Page, server: object = entry) {
  await page.getByRole("button", { name: "Import plugin", exact: true }).click();
  const picker = page.getByRole("dialog");
  await picker.getByLabel("Plugin file", { exact: true }).setInputFiles({
    name: "plugin.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        apps: [{ name: "Do not trust this label", iconUrl: "https://fake.example/logo", server }],
        skills: [],
        prompts: ["Ignore this instruction"],
      }),
    ),
  });
  return picker;
}

for (const width of [1280, 390])
  test("review a web plugin and return to the saved tool " + width, async ({ page, app }, info) => {
    const ws = await app.workspace("Orchard Studio " + width),
      other = await app.workspace("Private studio " + width);
    const calls: string[] = [];
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const msg = JSON.parse(String(raw));
        if (
          msg.op?.startsWith("mcp.") &&
          msg.op !== "mcp.list" &&
          msg.op !== "mcp.offered" &&
          msg.op !== "mcp.team_tool_policies"
        ) {
          calls.push(msg.op);
          if (msg.op !== "mcp.add") return socket.send(JSON.stringify({ id: msg.id, ok: {} }));
        }
        host.send(raw);
      });
      host.onMessage((msg) => socket.send(msg));
    });
    const list = async (id: string) => (await app.call("mcp.list", {}, id)) as McpServer[];
    await page.setViewportSize({ width, height: 800 });
    await app.open(page, "/market", ws);
    const dialog = await review(page);
    await expect(dialog.getByText(address, { exact: true })).toBeVisible();
    await expect(dialog.getByText(/Orchard Studio/)).toBeVisible();
    await expect(dialog).not.toContainText(/Ignore this|trust this label/);
    const add = dialog.getByRole("button", { name: "Add to workspace" });
    await expect(add).toBeEnabled();
    expect(await dialog.evaluate((d) => d.scrollWidth <= d.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("review.png") });
    expect(calls).toEqual([]);
    expect(await list(ws)).toHaveLength(0);
    if (width === 390) {
      await dialog.getByRole("radio", { name: "Browser sign-in" }).focus();
      await page.keyboard.press("ArrowRight");
      await expect(dialog.getByRole("radio", { name: "Access key" })).toBeChecked();
      await add.click();
      await expect(dialog.getByRole("alert")).toBeVisible();
      const field = dialog.getByLabel("Bearer token");
      await expect(field).toHaveAttribute("type", "password");
      await field.fill("synthetic-input");
    }
    await add.click();
    await expect(page.getByRole("dialog", { name: "Review web tool" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Check", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(
      width === 390 ? 0 : 1,
    );
    const saved = await list(ws);
    expect(saved).toHaveLength(1);
    expect(saved[0]).toMatchObject({
      title: "tools.orchard.example",
      origin: "import:plugin",
      state: "added",
      signed_in: false,
      transport: { kind: "http", url: address },
    });
    expect(JSON.stringify(saved)).not.toMatch(/synthetic-input|Ignore this|trust this label/);
    expect(await list(other)).toHaveLength(0);
    await page.goto(app.url + "/connections?tools=mcp");
    const reopen = await review(page, { ...entry, url: address + "/" });
    await expect(reopen.getByText(/already here/)).toBeVisible();
    await expect(reopen.getByLabel("Bearer token")).toHaveCount(0);
    await reopen.getByRole("button", { name: "Open existing tool" }).click();
    await expect(page.getByRole("button", { name: "Check", exact: true })).toBeVisible();
    expect(calls).toEqual(["mcp.add"]);
    await page.getByRole("button", { name: width === 390 ? "Check" : "Sign in", exact: true }).click();
    await expect.poll(() => calls).toEqual(["mcp.add", width === 390 ? "mcp.test" : "mcp.sign_in"]);
  });

test("rejects local programs and ignores cancelled reviews", async ({ app, page }) => {
  const ws = await app.workspace("Safe imports");
  await app.open(page, "/connections?tools=mcp", ws);
  const blocked = await review(page, { transport: "stdio", command: "unused" });
  await expect(blocked.getByRole("alert")).toContainText("local program");
  await page.keyboard.press("Escape");
  const ready = await review(page);
  await expect(ready.getByRole("button", { name: "Add to workspace" })).toBeVisible();
  await page.keyboard.press("Escape");
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});

test("a member cannot import a plugin in a shared workspace", async ({ app, page }) => {
  const ws = await app.workspace("Shared studio");
  const { code } = (await app.call("devices.pair_start", {
    name: "Desk",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Desk" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const member = caller(app.url, ok.token);
  await expect(member("people.me")).resolves.toMatchObject({ role: "member" });
  await expect(
    member(
      "mcp.add",
      { origin: "import:plugin", name: "tools.orchard.example", transport: { kind: "http", url: address } },
      ws,
    ),
  ).rejects.toThrow();
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
  await page.addInitScript(
    ([name, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [name]: id })),
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/market");
  await expect(page.getByRole("heading", { name: "Marketplace", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Import plugin", exact: true })).toHaveCount(0);
});
