import type { Page } from "@playwright/test";
import type { McpServer } from "@/contracts";
import { expect, test } from "./fixtures";

async function offline(page: Page, url: string, accounts: McpServer[] = []) {
  const calls: { op: string; input: unknown }[] = [];
  const outside: string[] = [];
  const origin = new URL(url).origin;
  await page.route("**/*", (route) => {
    if (new URL(route.request().url()).origin === origin) return route.continue();
    outside.push(route.request().url());
    return route.abort();
  });
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const msg = JSON.parse(String(raw));
      if (msg.op === "mcp.list") return socket.send(JSON.stringify({ id: msg.id, ok: accounts }));
      if (/^(mcp\.(add|add_account|test|sign_in|directory)|market\.install|messages\.send)$/.test(msg.op)) {
        calls.push({ op: msg.op, input: msg.input });
        return socket.send(
          JSON.stringify({
            id: msg.id,
            error: { code: "unavailable", message: "Outside calls are disabled in this fixture." },
          }),
        );
      }
      engine.send(raw);
    });
    engine.onMessage((raw) => socket.send(raw));
  });
  return { calls, outside };
}

test("browse all services, filter the pinned categories and open a service with the keyboard", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Directory studio");
  const { calls, outside } = await offline(page, app.url);
  await app.open(page, "/market?view=apps", ws);
  const results = page.getByRole("region", { name: "Included services" });
  await expect(results.getByRole("heading")).toHaveText("Services 1–18 of 267");
  await expect(results.getByRole("link")).toHaveCount(18);
  await results.getByRole("button", { name: "Next page" }).press("Enter");
  await expect(results.getByRole("heading")).toHaveText("Services 19–36 of 267");
  await expect(results.getByRole("heading")).toBeFocused();
  await page.getByRole("combobox", { name: "App category" }).click();
  await page.getByRole("option", { name: "Documents", exact: true }).click();
  await expect(results.getByRole("heading")).toHaveText("Services 1–12 of 12");
  const search = page.getByRole("searchbox", { name: "Search apps, tasks or websites" });
  await search.fill("Google Drive");
  const result = results.getByRole("link", { name: /Google Drive/ });
  await expect(result).toBeVisible();
  await result.press("Enter");
  const review = page.getByRole("dialog", { name: "Google Drive" });
  await expect(review).toContainText("Documents");
  await expect(review).toContainText("Outline a handover document");
  await expect(review).toContainText("Connection depends on a compatible web tool");
  await expect(review.getByRole("button", { name: "Add to workspace" })).toHaveCount(0);
  await expect(review.getByRole("button", { name: "Sign in", exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(result).toBeFocused();
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("a discovery result uses the existing plugin file review and offers no inferred endpoint", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Local files studio");
  const { calls, outside } = await offline(page, app.url);
  await app.open(page, "/market", ws);
  await page.getByRole("searchbox", { name: "Search the marketplace" }).fill("Netlify");
  await page.getByRole("link", { name: /Netlify.*Service listing/ }).click();
  const service = page.getByRole("dialog", { name: "Netlify" });
  await expect(service).toBeVisible();
  await expect(service).not.toContainText(/https?:\/\//);
  await service.getByRole("button", { name: "Import plugin", exact: true }).click();
  const picker = page.getByRole("dialog", { name: "Import plugin" });
  const file = picker.getByLabel("Plugin file", { exact: true });
  const manifest = (server: object) => ({
    name: "plugin.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        apps: [{ name: "Untrusted title", server }],
        skills: [],
        prompts: ["Untrusted instruction"],
      }),
    ),
  });
  await file.setInputFiles(manifest({ transport: "stdio", command: "fixture-only" }));
  await expect(picker.getByRole("alert")).toContainText("needs a local program");
  await file.setInputFiles(manifest({ transport: "http", url: "https://tools.orchard.example/mcp" }));
  const review = page.getByRole("dialog", { name: "Review web tool" });
  await expect(review.getByText("https://tools.orchard.example/mcp", { exact: true })).toBeVisible();
  await expect(review).not.toContainText(/Untrusted title|Untrusted instruction|Netlify/);
  await page.keyboard.press("Escape");
  await expect(service).toBeVisible();
  expect(calls).toEqual([]);
  expect(outside).toEqual([]);
});

test("review a named account explicitly in Hindi without using a name match or another workspace", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("छोटी दुकान");
  const account = (id: string, title: string, url: string, workspace_id = ws): McpServer => ({
    id,
    title,
    workspace_id,
    name: "saved-tool",
    account_of: "saved-tool-parent",
    transport: { kind: "http", url, headers: { Authorization: "" } },
    state: "added",
    enabled: true,
    signed_in: false,
    own_client: false,
    origin: "owner",
    tools: [],
    created_at: 1,
    updated_at: 1,
  });
  const { calls, outside } = await offline(page, app.url, [
    account("similar-000001", "Google Drive", "https://other.orchard.example/mcp"),
    account("team-000002", "Archive · Team", "https://docs.orchard.example/mcp"),
    account("personal-000003", "Archive · Personal", "https://docs.orchard.example/mcp"),
    account("elsewhere-000004", "Another workspace", "https://docs.orchard.example/mcp", "elsewhere"),
    account("private-000005", "Private route", "https://docs.orchard.example/mcp?private=1"),
    {
      ...account("restricted-000006", "Restricted account", "https://docs.orchard.example/mcp"),
      restricted: true,
    },
  ]);
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 390, height: 820 });
  await app.open(page, "/market?view=apps", ws);
  await page.getByRole("searchbox", { name: "ऐप, काम या वेबसाइट खोजें" }).fill("दस्तावेज़ google drive");
  await page.getByRole("link", { name: /Google Drive/ }).click();
  const service = page.getByRole("dialog", { name: "Google Drive" });
  await expect(service).toContainText("काम का सुझाव");
  await expect(service.getByRole("button", { name: "चुना हुआ खाता जाँचें" })).toHaveCount(0);
  await service.getByRole("combobox", { name: "सेव किया हुआ वेब खाता" }).click();
  await expect(page.getByRole("option")).toHaveCount(3);
  await page.getByRole("option", { name: /Archive · Team/ }).click();
  await expect(service).toContainText("https://docs.orchard.example/mcp");
  await expect(service).not.toContainText("other.orchard.example");
  await service.getByRole("button", { name: "चुना हुआ खाता जाँचें" }).click();
  const review = page.getByRole("dialog", { name: "docs.orchard.example" });
  await expect(review).toContainText("Archive · Team");
  await expect(review).not.toContainText("Archive · Personal");
  expect(calls).toEqual([]);
  await review.getByRole("button", { name: "टूल जाँचें", exact: true }).click();
  await expect.poll(() => calls).toEqual([{ op: "mcp.test", input: { id: "team-000002" } }]);
  expect(outside).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
