import { randomUUID } from "node:crypto";
import type { DeviceTeam, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("search opens each server panel, on the control itself or the page that has it", async ({
  app,
  page,
}) => {
  test.setTimeout(90000);
  const ws = await app.workspace("Server panels");
  await app.open(page, "/settings", ws);
  const search = () => page.getByRole("searchbox", { name: "Search settings" });
  for (const [words, title] of [
    ["Workspace name", "Workspace name"],
    ["compaction", "Automatic summaries"],
    ["reviewer", "Automatic approval review"],
    ["steer", "Messages while an agent is working"],
    ["personality", "Instructions for every agent on this server"],
    ["members", "Paired with this Chausar"],
    ["custom roles", "Custom roles"],
    ["audit log changes", "Access history"],
    ["two people", "A team of two"],
    ["SCIM", "Company directories"],
    ["managed hosting", "Managed server"],
    ["disk", "Server storage"],
    ["labs", "Background reviews"],
    ["restore", "Backups"],
    ["diagnostics", "Diagnostics"],
    ["erasure cleanup", "Past candidate erasures"],
    ["transfer export", "Take one workspace with you"],
    ["transfer import", "Bring in a workspace"],
    ["bubble style", "Bubble style"],
    ["chat background", "Chat background"],
    ["connection status", "Connection on this device"],
  ] as const) {
    await search().fill(words);
    await search().press("Enter");
    const group = page.locator('[id^="setting-"]').and(page.getByRole("group", { name: title, exact: true }));
    await expect(group, words).toBeFocused();
    await expect(group, words).toBeInViewport();
  }

  // Team-only controls stay hidden in a standalone workspace; their section still opens cleanly.
  await search().fill("Allow personal integrations");
  await expect(page.getByText("No matching settings")).toBeVisible();
  await search().fill("Shared workspace naming");
  await expect(page.getByText("No matching settings")).toBeVisible();

  await search().fill("Access history");
  await search().press("Enter");
  await expect(page.getByRole("group", { name: "Access history" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Access history" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "Access history" })).toBeVisible();
  await page.keyboard.press("Escape");

  for (const [words, path, shown] of [
    ["billing", "/settings/billing", page.getByRole("heading", { name: "Plans and credits" })],
    [
      "google calendar",
      "/settings/calendar-reminders",
      page.getByRole("link", { name: /Connect Google Calendar/ }),
    ],
    [
      "integration count",
      "/settings/integration-inventory",
      page.getByRole("heading", { name: "Integration inventory" }),
    ],
    [
      "team policy",
      "/settings/team-integration-policy",
      page.getByRole("heading", { name: "Team integration settings" }),
    ],
    [
      "Shared instructions and style",
      "/agents",
      page.getByRole("button", { name: /^Shared instructions and style/ }),
    ],
    ["defaults for new", "/agents", page.getByRole("button", { name: /^Defaults for new agents/ })],
    ["approval mode", "/permissions", page.getByRole("heading", { name: "Permissions", level: 1 })],
    ["memory facts", "/agents/known", page.getByRole("heading", { name: "What your agents know" })],
    ["vault", "/connections", page.getByRole("heading", { name: "Connections", level: 1 })],
    ["publish", "/websites", page.getByRole("heading", { name: "Websites", level: 1 })],
  ] as const) {
    await app.open(page, "/settings", ws);
    await search().fill(words);
    await search().press("Enter");
    await expect(shown, words).toBeVisible();
    expect(new URL(page.url()).pathname).toBe(path);
    // Still the workspace the search was made in.
    await page.goBack();
    await expect(search()).toBeVisible();
  }
});

test("desktop host and platform-specific settings appear only when supported and focus the right control", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Mac desktop host");
  await page.addInitScript(
    ({ url, token }) => {
      Object.defineProperty(navigator, "platform", { value: "MacIntel" });
      Object.assign(window, {
        __CHAUSAR__: { url, token, platform: "desktop" },
        __TAURI__: {
          core: {
            invoke: async (name: string) => {
              if (name === "desktop_update")
                return {
                  current: "1.0.0",
                  enabled: true,
                  available: null,
                  prepared: null,
                  restart_later: false,
                };
              if (name === "activity_strip") return false;
              if (name === "keep_awake")
                return { mode: "off", supply: "plugged", active: false, unsaved: false };
              if (name === "desktop_page_manage") return true;
              if (name === "screen_shortcut") return { combo: "mod+alt+shift+s", enabled: true };
              throw new Error("unsupported");
            },
          },
        },
      });
    },
    { url: app.url, token: app.token },
  );
  await app.open(page, "/settings/this-device", ws);
  const search = () => page.getByRole("searchbox", { name: "Search settings" });
  for (const [words, title] of [
    ["upgrade", "App updates"],
    ["caffeinate", "Keep this Mac awake"],
    ["activity strip", "Show activity above other windows"],
    ["desktop page launcher", "Desktop page launchers"],
    ["private ip", "Private addresses only"],
    ["point and ask", "Ask about screen from any app"],
    ["local scripts", "Local scripts by default on this server"],
    ["hourly requests", "Requests an hour per agent"],
    ["mcp client", "MCP client keys"],
    ["openai compatible", "Model API keys"],
  ] as const) {
    await search().fill(words);
    await search().press("Enter");
    const group = page.locator('[id^="setting-"]').and(page.getByRole("group", { name: title, exact: true }));
    await expect(group, words).toBeFocused();
    await expect(group, words).toBeInViewport();
  }

  // Non-Mac web session cannot search or open desktop/platform/host-only settings.
  const webContext = await browser.newContext();
  try {
    const webPage = await webContext.newPage();
    await webPage.addInitScript(() => {
      Object.defineProperty(navigator, "platform", { value: "Linux x86_64" });
    });
    await app.open(webPage, "/settings/this-device", ws);
    const webSearch = webPage.getByRole("searchbox", { name: "Search settings" });
    for (const words of [
      "caffeinate",
      "activity strip",
      "desktop page launcher",
      "mcp client",
      "point and ask",
    ]) {
      await webSearch.fill(words);
      await expect(webPage.getByText("No matching settings"), words).toBeVisible();
    }
    await webPage.goto(app.url + "/settings/this-device?show=keep-awake");
    await expect(webPage.getByRole("alert")).toContainText("unavailable here");
    await webPage.goto(app.url + "/settings/client-keys?show=mcp-client-keys");
    await expect(webPage.getByRole("alert")).toContainText("unavailable here");
  } finally {
    await webContext.close();
  }
});

test("team-only administrator settings appear in a saved team workspace and focus their controls", async ({
  app,
  page,
}) => {
  const solo = await app.workspace("Solo studio");
  const team = (await app.call(
    "devices.team_create",
    {
      id: randomUUID(),
      shared: { name: "Shared studio" },
      first_name: "Fictional member one",
      first: { name: "Member one desk" },
      second_name: "Fictional member two",
      second: { name: "Member two desk" },
    },
    solo,
  )) as DeviceTeam;
  await app.open(page, "/settings/workspace", team.shared_id);
  const search = () => page.getByRole("searchbox", { name: "Search settings" });

  await search().fill("Allow personal integrations");
  await search().press("Enter");
  const policyGroup = page.getByRole("group", { name: "Allow personal integrations", exact: true });
  await expect(policyGroup).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(policyGroup.getByRole("switch", { name: "Allow personal integrations" })).toBeFocused();

  await search().fill("Shared workspace naming");
  await search().press("Enter");
  const namingGroup = page.getByRole("group", { name: "Shared workspace naming", exact: true });
  await expect(namingGroup).toBeFocused();
});

test("Hindi search opens server panels and a teammate is offered none of the owner’s", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("साझी दुकान");
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/settings", ws);
  const search = page.getByRole("searchbox", { name: "सेटिंग्स खोजें" });
  for (const title of ["सर्वर स्टोरेज", "कस्टम भूमिकाएँ", "कार्यक्षेत्र का नाम"]) {
    await search.fill(title);
    await search.press("Enter");
    await expect(page.getByRole("group", { name: title, exact: true })).toBeFocused();
  }

  const { code } = (await app.call("devices.pair_start", {
    name: "Helper",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const context = await browser.newContext();
  try {
    const member = await context.newPage();
    await member.goto(app.url + "/settings/devices?show=custom-roles#token=" + ok.token);
    await expect(member.getByRole("alert")).toContainText("unavailable here");
    const find = member.getByRole("searchbox", { name: "Search settings" });
    for (const words of ["members", "custom roles", "disk", "vault", "personality", "invoice"]) {
      await find.fill(words);
      await expect(member.getByText("No matching settings"), words).toBeVisible();
    }
  } finally {
    await context.close();
  }
});
