import { expect, test } from "./fixtures";
import { readFile } from "node:fs/promises";
test("review a palette locally, export and apply across themes with a single reset", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Appearance");
  await app.open(page, "/settings/this-device", ws);
  const accent = () => page.evaluate(() => document.documentElement.style.getPropertyValue("--accent"));
  await page.getByRole("button", { name: "Chausar green" }).click();
  const popup = page.getByRole("dialog", { name: "Accent colour" });
  const choose = async (value: string) =>
    popup.getByLabel("Palette file").setInputFiles({
      name: "lake.json",
      mimeType: "application/json",
      buffer: Buffer.from(JSON.stringify({ name: "Lake", colors: { accent: value } })),
    });
  await choose("url(x)");
  await expect(popup.getByRole("alert")).toBeVisible();
  const apply = popup.getByRole("button", { name: "Apply colour" });
  await expect(apply).toBeDisabled();
  await choose("#3366bb");
  await expect(popup.getByLabel("Palette name")).toHaveValue("Lake");
  expect(await accent()).toBe("");
  const download = page.waitForEvent("download");
  await popup.getByRole("button", { name: "Save JSON" }).click();
  const file = await download;
  expect(JSON.parse(await readFile(await file.path(), "utf8"))).toEqual({
    name: "Lake",
    colors: { accent: "#3366bb" },
  });
  await page.screenshot({ path: info.outputPath("palette.png"), animations: "disabled" });
  await apply.click();
  await expect.poll(accent).not.toBe("");
  const applied = await accent();
  await page.reload();
  await expect(page.getByRole("button", { name: "Lake" })).toBeVisible();
  expect(await accent()).toBe(applied);
  await page.getByText("Dark", { exact: true }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await page.getByRole("button", { name: "Lake" }).click();
  await popup.getByRole("button", { name: "Chausar green" }).click();
  await popup.getByRole("button", { name: "Apply colour" }).click();
  await expect.poll(accent).toBe("");
});
test("a named theme in the desktop folder follows changes and falls back on deletion", async ({
  app,
  page,
}) => {
  await page.addInitScript(() => {
    let accent = "#56bd79";
    Object.assign(window, {
      changePalette: (hex: string) => {
        accent = hex;
        window.dispatchEvent(new Event("focus"));
      },
      __TAURI__: {
        core: {
          invoke: async (cmd: string) => {
            if (cmd === "device_palettes")
              return {
                palettes: accent
                  ? [
                      {
                        id: "Bloom",
                        name: "Bloom",
                        accent,
                        ...(accent === "#bb95ff"
                          ? {
                              surface: "#fffbfc",
                              chat: "#fff5ed",
                              text: "#282036",
                              background: "#f9fbff",
                              chatBackground: "#f7fffc",
                            }
                          : {}),
                      },
                    ]
                  : [],
                limited: false,
                skipped: 0,
              };
            if (cmd === "show_palettes") return;
            throw new Error("unsupported");
          },
        },
        event: { listen: async () => () => {} },
      },
    });
  });
  const ws = await app.workspace("Local folder");
  await app.open(page, "/settings/this-device", ws);
  await page.getByRole("button", { name: "Chausar green" }).click();
  await page.getByRole("button", { name: "Bloom" }).click();
  await page.getByRole("button", { name: "Apply colour" }).click();
  const accent = () => page.evaluate(() => document.documentElement.style.getPropertyValue("--accent"));
  await expect.poll(accent).toBe("#56bd79");
  const change = (hex: string) =>
    page.evaluate(
      (value) =>
        (window as unknown as Window & { changePalette: (color: string) => void }).changePalette(value),
      hex,
    );
  await change("#bb95ff");
  await expect.poll(accent).toBe("#bb95ff");
  const roles = () =>
    page.evaluate(() =>
      ["--surface", "--chat", "--fg", "--bg", "--chat-background"].map((key) =>
        document.documentElement.style.getPropertyValue(key),
      ),
    );
  const full = ["#fffbfc", "#fff5ed", "#282036", "#f9fbff", "#f7fffc"];
  await expect.poll(roles).toEqual(full);
  await page.emulateMedia({ colorScheme: "dark" });
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  await expect.poll(roles).not.toEqual(full);
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(roles).toEqual(full);
  await change("");
  await expect.poll(accent).toBe("");
  await expect.poll(roles).toEqual(["", "", "", "", ""]);
  await change("#56bd79");
  await expect.poll(accent).toBe("#56bd79");
  await change("#bb95ff");
  await expect.poll(roles).toEqual(full);
  await page.getByRole("button", { name: "Bloom" }).click();
  const popup = page.getByRole("dialog", { name: "Accent colour" });
  await popup.getByLabel("Palette name").fill("Local copy");
  await popup.getByRole("button", { name: "Apply colour" }).click();
  await change("");
  await page.reload();
  await expect(page.getByRole("button", { name: "Local copy" })).toBeVisible();
  expect(await roles()).toEqual(full);
});

test("full themes preview, edit and travel without independent chat preferences", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Orchid Studio");
  const { id } = (await app.call("conversations.create", { title: "Studio notes" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Plan a studio visit" }, ws);
  const settings = "/settings/this-device";
  await app.open(page, settings, ws);
  await page.getByRole("radio", { name: "Light", exact: true }).click();
  const prop = (key: string) => page.evaluate((k) => document.documentElement.style.getPropertyValue(k), key);
  const file = {
    name: "Orchid",
    colors: {
      accent: "#b88cf6",
      surface: "#fffbfc",
      background: "#f9fbff",
      text: "#282036",
      chat: "#fff5ed",
      chatBackground: "#f7fffc",
    },
  };
  const popup = page.getByRole("dialog", { name: "Accent colour" });
  const upload = (data: string) =>
    popup
      .getByLabel("Palette file")
      .setInputFiles({ name: "theme.json", mimeType: "application/json", buffer: Buffer.from(data) });
  const apply = popup.getByRole("button", { name: "Apply colour" });
  await page.getByRole("button", { name: "Chausar green" }).click();
  for (const body of [
    JSON.stringify(file) + " ".repeat(65536),
    JSON.stringify({ ...file, colors: { ...file.colors, text: "url(x)" } }),
  ]) {
    await upload(body);
    await expect(popup.getByRole("alert")).toBeVisible();
    await expect(apply).toBeDisabled();
  }
  await upload(JSON.stringify({ ...file, id: "SomeFile", style: "bad" }));
  await expect(popup.getByLabel("Text colour", { exact: true })).toHaveValue(file.colors.text);
  await popup.getByLabel("Palette name").fill("Lavender");
  await popup.getByLabel("Page background", { exact: true }).fill("#fffafa");
  await expect(popup.getByText("Light", { exact: true })).toHaveCSS("background-color", "rgb(255, 251, 252)");
  expect(await prop("--surface")).toBe("");
  await page.screenshot({ path: info.outputPath("theme-preview.png"), animations: "disabled" });
  await apply.click();
  await expect.poll(() => prop("--bg")).toBe("#fffafa");
  expect(await prop("--fg")).toBe(file.colors.text);
  expect(await prop("--chat-background")).toBe(file.colors.chatBackground);
  await page.getByLabel("Chat background", { exact: true }).fill("#fffcf1");
  await page.getByRole("radio", { name: "Outline" }).click();
  await page.reload();
  await page.getByRole("button", { name: "Lavender" }).click();
  await popup.getByRole("button", { name: "Reset Page background" }).click();
  const download = page.waitForEvent("download");
  await popup.getByRole("button", { name: "Save JSON" }).click();
  const saved = JSON.parse(await readFile(await (await download).path(), "utf8"));
  expect(saved).toEqual({ name: "Lavender", colors: { ...file.colors, background: undefined } });
  expect(saved.colors).not.toHaveProperty("background");
  await popup.getByRole("button", { name: "Cancel" }).click();
  expect(await prop("--bg")).toBe("#fffafa");

  const chat = page.locator("[data-chat-main]");
  const bubble = page.getByRole("article", { name: "You said" }).locator(".bg-accent-soft").first();
  await page.goto(app.url + "/chat/" + id);
  await expect(chat).toHaveCSS("background-color", "rgb(255, 252, 241)");
  await expect(bubble).toHaveCSS("box-shadow", /inset/);
  await expect(bubble).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await page.goto(app.url + settings);
  await page.getByRole("radio", { name: "Plain text" }).click();
  await page.getByRole("button", { name: "Use theme background" }).click();
  await page.goto(app.url + "/chat/" + id);
  await expect(chat).toHaveCSS("background-color", "rgb(247, 255, 252)");
  await expect(bubble).toHaveCSS("box-shadow", "none");
  await expect(bubble).toHaveCSS("background-color", "rgba(0, 0, 0, 0)");
  await page.goto(app.url + settings);
  await page.getByRole("radio", { name: "Filled" }).click();
  await page.goto(app.url + "/chat/" + id);
  await expect(bubble).toHaveCSS("background-color", "rgb(255, 245, 237)");
  await expect(bubble).toHaveCSS("color", "rgb(40, 32, 54)");
});

test("Hindi colour controls fit a phone and use the same stored theme", async ({ app, page }, info) => {
  const ws = await app.workspace("कमल");
  await page.setViewportSize({ width: 360, height: 740 });
  await app.open(page, "/settings/this-device", ws);
  await page.getByRole("radio", { name: "हिन्दी" }).click();
  await expect(page.getByLabel("चैट की पृष्ठभूमि", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "चौसर हरा" }).click();
  const popup = page.getByRole("dialog", { name: "मुख्य रंग और थीम" });
  await expect(popup.getByRole("button", { name: "रंग आयात करें" })).toBeVisible();
  await popup.getByLabel("रंग का नाम").fill("कमल");
  await popup.getByLabel("पाठ का रंग").fill("#282036");
  await expect(popup.getByRole("button", { name: "पहले जैसा करें (पाठ का रंग)" })).toBeVisible();
  expect(await popup.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({ path: info.outputPath("theme-hindi.png"), animations: "disabled" });
  await popup.getByRole("button", { name: "रंग लगाएँ" }).click();
  await page.reload();
  await expect(page.locator("#setting-accent").getByRole("button", { name: "कमल" })).toBeVisible();
});
