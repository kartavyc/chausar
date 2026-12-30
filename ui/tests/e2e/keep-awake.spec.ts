import { test, expect } from "./fixtures";

test("Mac sleep controls default to plugged in, follow battery changes and explain failures", async ({
  page,
  app,
}, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    let mode = "off";
    let supply = "plugged";
    let display = "idle";
    let failed = false;
    let stale = false;
    let changed = () => {};
    window.addEventListener("control", (event) => {
      display = (event as CustomEvent<string>).detail;
      changed();
    });
    window.addEventListener("battery", () => {
      supply = "battery";
      changed();
    });
    window.addEventListener("missing", () => {
      failed = true;
      changed();
    });
    window.addEventListener("stale", () => {
      stale = true;
    });
    Object.assign(window, {
      __TAURI__: {
        core: {
          invoke: async (name: string, input?: { mode: string; expected: string }) => {
            if (name !== "keep_awake") throw Error("unknown");
            if (input) {
              if (stale) {
                stale = false;
                mode = "off";
                throw "changed";
              }
              if (input.expected !== mode) throw "changed";
              mode = input.mode;
            }
            return {
              mode,
              display,
              supply,
              active: !failed && (mode === "always" || (mode === "plugged" && supply === "plugged")),
              unsaved: false,
            };
          },
        },
        event: {
          listen: async (name: string, f: () => void) => {
            if (name === "keep-awake-changed") changed = f;
            return () => {};
          },
        },
      },
    });
  });
  await app.open(page, "/settings/this-device", await app.workspace("Device test"));
  const power = page.getByRole("switch", { name: /Keep this Mac awake/ });
  const battery = page.getByRole("switch", { name: /Also on battery/ });
  await expect(power).not.toBeChecked();
  await expect(battery).toHaveCount(0);
  await power.focus();
  await page.keyboard.press("Space");
  await expect(battery).not.toBeChecked();
  await expect(page.getByText("Keeping this Mac awake while plugged in.")).toBeVisible();
  const display = page.getByText(/The display can sleep again/);
  await expect(page.getByText(/only while an agent controls this Mac/)).toBeVisible();
  await expect(display).toHaveCount(0);
  const control = (detail: string) =>
    page.evaluate((detail) => window.dispatchEvent(new CustomEvent("control", { detail })), detail);
  await control("active");
  await expect(display).toBeVisible();
  await control("unavailable");
  await expect(display).toHaveCount(0);
  await expect(page.getByText(/could not keep the display on/)).toBeVisible();
  await control("idle");
  await expect(page.getByText(/could not keep the display on/)).toHaveCount(0);
  await expect(power).toBeChecked();
  await page.evaluate(() => window.dispatchEvent(new Event("battery")));
  await expect(page.getByText("Paused on battery. Plug in to resume.")).toBeVisible();
  await battery.click();
  await expect(page.getByText("Keeping this Mac awake on battery.")).toBeVisible();
  await power.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("battery.png") });
  await page.evaluate(() => window.dispatchEvent(new Event("missing")));
  await expect(page.getByText(/The Mac sleep control is unavailable/)).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event("stale")));
  await battery.click();
  await expect(page.getByText(/Another window changed this setting/)).toBeVisible();
  await expect(power).not.toBeChecked();
  await expect(battery).toHaveCount(0);
  await power.click();
  await expect(battery).not.toBeChecked();
  await power.click();
  await expect(page.getByText("Normal sleep settings apply.")).toBeVisible();
  await expect(page.getByText(/Another window changed this setting/)).toHaveCount(0);
});

test("a browser alone never offers Mac sleep settings", async ({ app, page }) => {
  await app.open(page, "/settings/this-device", await app.workspace("Browser"));
  await expect(page.getByRole("heading", { name: "Language and appearance", exact: true })).toBeVisible();
  await expect(page.getByRole("switch", { name: /Keep this Mac awake/ })).toHaveCount(0);
});
