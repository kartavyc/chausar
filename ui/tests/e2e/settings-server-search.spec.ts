import type { Pairing } from "../../src/contracts";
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
    ["members", "Paired with this Chausar"],
    ["custom roles", "Custom roles"],
    ["audit", "Access history"],
    ["two people", "A team of two"],
    ["SCIM", "Company directories"],
    ["disk", "Server storage"],
    ["transfer export", "Take one workspace with you"],
    ["transfer import", "Bring in a workspace"],
  ] as const) {
    await search().fill(words);
    await search().press("Enter");
    const group = page.getByRole("group", { name: title, exact: true });
    await expect(group, words).toBeFocused();
    await expect(group, words).toBeInViewport();
  }

  await search().fill("audit");
  await search().press("Enter");
  await expect(page.getByRole("group", { name: "Access history" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByRole("button", { name: "Access history" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("dialog", { name: "Access history" })).toBeVisible();
  await page.keyboard.press("Escape");

  for (const [words, path, shown] of [
    ["personality", "/agents", page.getByRole("button", { name: /^Shared instructions and style/ })],
    ["defaults for new", "/agents", page.getByRole("button", { name: /^Defaults for new agents/ })],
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
