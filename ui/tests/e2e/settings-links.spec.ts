import type { Conversation, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { destinations, settingPath } from "../../src/features/settings/targets";
const settings = (source: string) => "\x60\x60\x60settings\n" + source + "\n\x60\x60\x60";

test("a completed reply points to the exact control, keeps a draft and never changes it", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Preference shortcuts");
  const c = (await app.call("conversations.create", { title: "Privacy questions" }, ws)) as Conversation;
  const prompt = "Where can I hide chat previews?";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({
        text: [
          "You can choose what appears here.",
          settings("chat-previews\nphoto-previews\nsend-key"),
          settings("appearance\nhttps://unused.invalid/"),
          "\x60\x60\x60settings\nlanguage",
        ].join("\n\n"),
      }),
    ],
  });
  await app.open(page, "/chat/" + c.id, ws);
  const text = page.getByRole("textbox", { name: /Message/ }).last();
  await text.fill(prompt);
  await text.press("Enter");
  const cards = page.getByRole("region", { name: "Open settings" });
  await expect(cards).toHaveCount(1);
  await expect(cards.getByRole("button")).toHaveCount(3);
  expect(new URL(page.url()).pathname).toBe("/chat/" + c.id);
  await text.fill("Keep this draft.");
  await page.screenshot({ path: info.outputPath("settings-reply.png"), animations: "disabled" });
  await cards.getByRole("button", { name: "Show chat excerpts" }).click();
  const focused = page.getByRole("group", { name: "Show chat excerpts" });
  await expect(focused).toBeFocused();
  await expect(focused).toBeInViewport();
  await page.keyboard.press("Tab");
  await expect(focused.getByRole("switch")).toBeFocused();
  await expect(focused.getByRole("switch")).toBeChecked();
  await page.goBack();
  await expect(text).toHaveValue("Keep this draft.");
  app.ai.turns.push({
    when: settings("language"),
    steps: [() => ({ text: "Keeping your example as text." })],
  });
  await text.fill(settings("language"));
  await text.press("Enter");
  await expect(page.getByRole("article").getByText("Keeping your example as text.").last()).toBeVisible();
  await expect(cards).toHaveCount(1);
});

test("keyboard search opens even the current setting and stale or mismatched links stay local", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Local choices");
  await app.open(page, "/settings/this-device", ws);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("timezone");
  await search.press("ArrowDown");
  await expect(page.getByRole("button", { name: /Time zone Workspace/ })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(search).toBeFocused();
  await expect(search).toHaveValue("");
  for (let i = 0; i < 2; i++) {
    await search.fill("timezone");
    await search.press("Enter");
    await expect(page.getByRole("group", { name: "Time zone" })).toBeFocused();
  }
  await page.screenshot({ path: info.outputPath("workspace-setting.png"), animations: "disabled" });
  for (const url of [
    "/settings/this-device?show=timezone",
    "/settings/privacy?show=chat-previews&show=language",
    "/settings/ai?show=https%3A%2F%2Funused.invalid",
    "/settings/no-section?show=__proto__",
  ]) {
    await page.goto(app.url + url);
    await expect(page.getByRole("alert")).toContainText("unavailable here");
    expect(new URL(page.url()).origin).toBe(new URL(app.url).origin);
    await expect(page.locator('[id^="setting-"]')).toHaveCount(0);
  }
});

test("every offered destination is present and takes focus on the owner’s phone", async ({
  app,
  page,
}, info) => {
  test.setTimeout(120000);
  const ws = await app.workspace("Small screen");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/settings", ws);
  // Desktop, host-only, platform-only and team-only controls are verified in their own environments.
  for (const d of destinations.filter(
    (d) =>
      !("desktop" in d) &&
      !("desktopApp" in d) &&
      !("desktopHost" in d) &&
      (!("available" in d) || d.available === "online" || d.available === "active-workspace"),
  )) {
    await page.goto(app.url + settingPath(d.id));
    const group = page.getByRole("group", { name: d.title, exact: true });
    await expect(group, d.id).toBeFocused();
    await expect(group, d.id).toBeInViewport();
    expect(await page.locator("#page-scroll").evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
    if (d.id === "send-key")
      await page.screenshot({ path: info.outputPath("send-shortcut.png"), animations: "disabled" });
  }
});

test("a viewer sees local settings only for links they can use", async ({ app, page }) => {
  const ws = await app.workspace("Shared room");
  const { code } = (await app.call("devices.pair_start", {
    name: "Reader",
    role: "viewer",
    workspaces: [ws],
  })) as Pairing;
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  await page.goto(app.url + "/settings/workspace?show=currency#token=" + ok.token);
  await expect(page.getByRole("alert")).toContainText("unavailable here");
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("currency");
  await expect(page.getByText("No matching settings")).toBeVisible();
  await search.fill("dark");
  await search.press("Enter");
  await expect(page.getByRole("group", { name: "Appearance", exact: true })).toBeFocused();
});

test("Settings opens with the language and appearance controls and groups can be used from the keyboard", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Studio preferences");
  await page.setViewportSize({ width: 1024, height: 768 });
  await app.open(page, "/", ws);
  await page
    .getByRole("navigation", { name: "Main", exact: true })
    .getByRole("link", { name: "Settings", exact: true })
    .click();
  const nav = page.getByRole("navigation", { name: "Settings", exact: true });
  await expect(page.getByRole("radio", { name: "हिन्दी", exact: true })).toBeInViewport();
  await expect(page.getByRole("radio", { name: "Dark", exact: true })).toBeInViewport();
  await expect(nav.getByRole("link", { name: "This device" })).toHaveAttribute("aria-current", "page");
  await page.getByRole("button", { name: "Chausar green", exact: true }).click();
  const palette = page.getByRole("dialog").getByLabel("Palette name");
  await palette.fill("Studio blue");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(palette).toHaveValue("Studio blue");
  await page.setViewportSize({ width: 1024, height: 768 });
  await expect(palette).toHaveValue("Studio blue");
  await page.getByRole("dialog").getByRole("button", { name: "Cancel", exact: true }).click();
  const advanced = nav.getByRole("button", { name: "Advanced", exact: true });
  await expect(advanced).toHaveAttribute("aria-expanded", "false");
  await advanced.press("Enter");
  await expect(advanced).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Tab");
  await expect(nav.getByRole("link", { name: "Computer control", exact: true })).toBeFocused();
  const search = nav.getByRole("searchbox");
  await search.fill("भाषा");
  await search.press("ArrowDown");
  await expect(nav.getByRole("button", { name: "Language This device" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(search).toBeFocused();
  await expect(advanced).toHaveAttribute("aria-expanded", "true");
  await search.fill("logo color");
  await search.press("Enter");
  await expect(page.getByRole("group", { name: "Logo colour", exact: true })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(page.getByLabel("Logo colour", { exact: true }).and(page.locator("input"))).toBeFocused();
});

test("the narrow Settings index lets a Hindi reader switch language and theme before opening any page", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("दुकान");
  await page.setViewportSize({ width: 360, height: 740 });
  await app.open(page, "/settings", ws);
  const hindi = page.getByRole("radio", { name: "हिन्दी", exact: true });
  await expect(hindi).toBeInViewport();
  await hindi.click();
  await expect(page.locator("html")).toHaveAttribute("lang", "hi");
  const dark = page.getByRole("radio", { name: "गहरा", exact: true });
  await expect(dark).toBeInViewport();
  await dark.click();
  await page.reload();
  await expect(hindi).toBeChecked();
  await expect(dark).toBeChecked();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("button", { name: "उन्नत", exact: true }).click();
  await expect(page.getByRole("link", { name: "सर्वर", exact: true })).toBeVisible();
  expect(await page.locator("#page-scroll").evaluate((e) => e.scrollWidth <= e.clientWidth + 1)).toBe(true);
  await page.getByRole("radio", { name: "English", exact: true }).click();
  await expect(page.getByRole("searchbox", { name: "Search settings" })).toBeVisible();
});
