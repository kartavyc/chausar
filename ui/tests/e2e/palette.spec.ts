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
                palettes: accent ? [{ id: "Bloom", name: "Bloom", accent }] : [],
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
  await change("");
  await expect.poll(accent).toBe("");
  await change("#56bd79");
  await expect.poll(accent).toBe("#56bd79");
});
