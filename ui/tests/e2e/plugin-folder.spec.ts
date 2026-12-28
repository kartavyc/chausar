import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "./fixtures";
import type { McpServer } from "@/contracts";

function put(root: string, folder: string, server: object) {
  const dir = join(root, folder);
  mkdirSync(dir, { recursive: true });
  writeFileSync(
    join(dir, "plugin.json"),
    JSON.stringify({
      name: "Private label",
      prompts: ["Untrusted instructions"],
      apps: [{ server }],
    }),
  );
}
const tool = (url: string, auth: object[] = []) => ({ url, auth, transport: "http" });
const withKey = { kind: "key", fields: [{ header: "X-API-Key" }] };
const login = { kind: "link" };
const first = "https://tools.orchard.example/mcp";
const second = "https://tools.orchard.example/api";

for (const width of [1280, 390])
  test("a local folder is searchable without touching a provider " + width, async ({ app, page }, info) => {
    const ws = await app.workspace("Pear Studio");
    const other = await app.workspace("Private studio");
    const root = join(app.home, "fixtures-" + width);
    put(root, "private-folder", tool(first, [login, withKey]));
    put(root, "other", tool(second, [withKey]));
    put(root, "key", tool("https://notes.example/mcp", [withKey]));
    put(root, "notion", tool("https://mcp.notion.com/mcp", [login]));
    put(root, "duplicate", tool(first, [login, withKey]));
    put(root, "bad", tool("https://example.org/private-secret?token=ignore"));
    put(root, "local", { transport: "stdio", command: "never-run" });
    writeFileSync(join(root, "unrelated.txt"), "excluded");
    const list = async (id = ws) => (await app.call("mcp.list", {}, id)) as McpServer[];
    await app.call("mcp.add", { name: "Old address", transport: { kind: "http", url: second } }, ws);
    const calls: string[] = [];
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const request = JSON.parse(String(raw));
        if (
          request.op?.startsWith("mcp.") &&
          request.op !== "mcp.list" &&
          request.op !== "mcp.offered" &&
          request.op !== "mcp.team_tool_policies"
        ) {
          calls.push(request.op);
          if (request.op !== "mcp.add") {
            return socket.send(
              JSON.stringify({
                id: request.id,
                error: { code: "unavailable", message: "Unexpected MCP call in this test." },
              }),
            );
          }
        }
        host.send(raw);
      });
      host.onMessage((msg) => socket.send(msg));
    });
    await page.setViewportSize({ width, height: 808 });
    await app.open(page, width === 390 ? "/connections?tools=mcp" : "/market", ws);
    await page.getByRole("button", { name: "Import plugin", exact: true }).click();
    const box = page.getByRole("dialog");
    const pick = page.waitForEvent("filechooser");
    await box.getByRole("button", { name: "Browse a folder" }).click();
    await (await pick).setFiles(root);
    await expect(box.getByText("4 web tools")).toBeVisible();
    await box.getByText("3 files skipped").click();
    await expect(box.getByText("Duplicate tools")).toBeVisible();
    await expect(box.getByText("Needs a local program")).toBeVisible();
    await expect(box).not.toContainText(
      /Private label|private-secret|private-folder|never-run|Untrusted instructions/,
    );
    await expect(box.getByText(first, { exact: true })).toBeVisible();
    expect(await box.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("folder.png") });
    await box.getByRole("button", { name: "Already added", exact: true }).click();
    await expect(box.getByText(first, { exact: true })).not.toBeVisible();
    await box.getByText(second, { exact: true }).click();
    await expect(box.getByRole("button", { name: "Open existing tool" })).toBeVisible();
    await box.getByRole("button", { name: "Back to tools" }).click();
    await box.getByRole("button", { name: "Browser sign-in", exact: true }).click();
    const find = box.getByRole("searchbox");
    await find.fill("never-run");
    await expect(box.getByRole("status")).toContainText("No matches");
    await find.fill("Orchard");
    await expect(box.getByRole("status")).toHaveText("Showing 1 of 1");
    await box.getByText(first, { exact: true }).click();
    await box.getByRole("radio", { name: "Access key" }).click();
    await box.locator('input[type="password"]').fill("private-input");
    await box.getByRole("button", { name: "Back to tools" }).click();
    await expect(find).toHaveValue("Orchard");
    await expect(box.getByRole("button", { name: /tools.orchard.example.*Browser or key/ })).toBeFocused();
    await expect(box.getByRole("button", { name: "Browser sign-in", exact: true })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
    expect(calls).toEqual([]);
    expect(await list()).toHaveLength(1);
    await box.getByText(first, { exact: true }).click();
    await expect(box.getByRole("radio", { name: "Browser sign-in" })).toBeChecked();
    await box.getByRole("button", { name: "Add to workspace" }).click();
    await expect(page.getByRole("dialog", { name: "Review web tool" })).not.toBeVisible();
    await expect(page.getByRole("button", { name: "Sign in", exact: true })).toBeVisible();
    await expect(page.getByText(first, { exact: true }).and(page.locator("p"))).toBeVisible();
    await expect.poll(async () => (await list()).length).toBe(2);
    expect(calls).toEqual(["mcp.add"]);
    const saved = await list();
    expect(JSON.stringify(saved)).not.toMatch(/private-input|Private label|Untrusted instructions/);
    expect(saved.find((s) => s.origin === "import:plugin")).toMatchObject({
      state: "added",
      signed_in: false,
      transport: { kind: "http", url: first },
    });
    expect(await list(other)).toEqual([]);
  });

for (const [reason, response] of [
  ["invalid list", {}],
  ["missing offer", [null]],
  [
    "missing tool",
    [
      {
        id: "bad",
        grant: "test",
        title: "Desk",
        transport: { kind: "http", url: "https://desk.example" },
        tools: [null],
      },
    ],
  ],
] as const)
  test(`a malformed workspace offers reply leaves plugin import available (${reason})`, async ({
    app,
    page,
  }) => {
    const ws = await app.workspace("Pear Studio");
    let malformed = true;
    await page.routeWebSocket(/.*/, (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((raw) => {
        const request = JSON.parse(String(raw));
        if (malformed && request.op === "mcp.offered") {
          malformed = false;
          return socket.send(JSON.stringify({ id: request.id, ok: response }));
        }
        host.send(raw);
      });
      host.onMessage((msg) => socket.send(msg));
    });
    await page.setViewportSize({ width: 390, height: 808 });
    await app.open(page, "/connections?tools=mcp", ws);
    const offersError = page.getByRole("alert").filter({ hasText: "Something went wrong." });
    await expect(offersError).toBeVisible();
    await page.getByRole("button", { name: "Import plugin", exact: true }).click();
    await expect(page.getByRole("dialog", { name: "Import plugin" })).toBeVisible();
    await page.keyboard.press("Escape");
    await offersError.getByRole("button", { name: "Try again" }).click();
    await expect(offersError).toBeHidden();
  });

test("the Hindi picker explains excluded tools, changes folders and forgets the list on close", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio");
  const root = join(app.home, "local-import");
  put(root, "local", { transport: "stdio", command: "do-not-run" });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.setViewportSize({ width: 390, height: 785 });
  await app.open(page, "/market", ws);
  const choose = page.getByRole("button", { name: "प्लगइन लाएँ", exact: true });
  await choose.click();
  const picker = page.getByLabel("प्लगइन फ़ोल्डर", { exact: true });
  const box = page.getByRole("dialog");
  await picker.setInputFiles(root);
  await expect(box.getByRole("status")).toContainText("कोई उपयुक्त वेब टूल नहीं मिला");
  await box.getByRole("button", { name: "स्रोत बदलें" }).click();
  for (let i = 0; i < 16; i++) put(root, String(i), tool("https://example" + i + ".example/mcp", [login]));
  await picker.setInputFiles(root);
  await expect(box.getByRole("status")).toHaveText("16 में से 12 दिख रहे हैं");
  await page.screenshot({ path: info.outputPath("hi.png") });
  await box.getByRole("button", { name: "और दिखाएँ" }).click();
  await expect(box.getByRole("status")).toHaveText("16 में से 16 दिख रहे हैं");
  await page.keyboard.press("Escape");
  await choose.click();
  await expect(picker).toBeAttached();
  await expect(box).not.toContainText("example");
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
});
