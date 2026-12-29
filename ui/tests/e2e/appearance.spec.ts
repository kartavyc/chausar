import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

/** What the browser really draws with. The extra elements are only there to be measured. */
const drawn = (page: Page) =>
  page.evaluate(() => {
    const probe = (name: string) => {
      const el = document.body.appendChild(document.createElement("div"));
      el.className = name;
      const style = getComputedStyle(el);
      const seen = { font: style.fontFamily, time: style.animationDuration, display: style.display };
      el.remove();
      return seen;
    };
    const body = getComputedStyle(document.body);
    return {
      text: body.fontFamily,
      code: probe("font-mono").font,
      colours: [body.color, body.backgroundColor],
      working: parseFloat(probe("logo-moves").time),
      stillOnly: probe("motion-reduce:hidden").display,
      transition: parseFloat(getComputedStyle(document.querySelector('[role="switch"]')!).transitionDuration),
    };
  });

test("font and reduced motion stay on this device without overriding the computer", async ({ app, page }) => {
  const ws = await app.workspace("Comfort");
  // The suite asks for reduced motion. Start from a computer that allows movement.
  await page.emulateMedia({ reducedMotion: "no-preference" });
  await app.open(page, "/settings/this-device", ws);
  const geist = page.getByRole("radio", { name: "Geist", exact: true });
  const own = page.getByRole("radio", { name: "Computer font" });
  const still = page.getByRole("switch", { name: /^Reduce motion/ });
  await expect(geist).toBeChecked();
  await expect(still).not.toBeChecked();
  const before = await drawn(page);
  expect(before.text).toMatch(/^"?Geist"?,/);
  expect(before.code).toMatch(/^"Geist Mono",/);
  expect(before.working).toBeCloseTo(2.4);
  expect(before.transition).toBeGreaterThan(0);
  expect(before.stillOnly).toBe("block");

  await own.click();
  await still.click();
  const chosen = {
    text: expect.stringMatching(/^system-ui,/),
    code: expect.stringMatching(/^ui-monospace,/),
    colours: before.colours,
    stillOnly: "none",
    transition: 0,
  };
  await expect.poll(() => drawn(page)).toMatchObject(chosen);
  expect((await drawn(page)).working).toBeLessThan(0.001);

  await page.reload();
  await expect(own).toBeChecked();
  await expect(still).toBeChecked();
  expect(await drawn(page)).toMatchObject(chosen);
  expect((await drawn(page)).working).toBeLessThan(0.001);

  await geist.click();
  await still.click();
  await expect.poll(() => drawn(page)).toEqual(before);

  await page.emulateMedia({ reducedMotion: "reduce" });
  await expect(still).not.toBeChecked();
  await expect.poll(async () => (await drawn(page)).transition).toBe(0);
  const computer = await drawn(page);
  expect(computer.working).toBeLessThan(0.001);
  expect(computer.stillOnly).toBe("none");
});

test("Hindi font and motion choices fit a phone and survive a reload", async ({ app, page }, info) => {
  const ws = await app.workspace("आराम");
  await page.setViewportSize({ width: 360, height: 740 });
  await app.open(page, "/settings/this-device", ws);
  await page.getByRole("radio", { name: "हिन्दी" }).click();
  const own = page.getByRole("radio", { name: "कंप्यूटर का फ़ॉन्ट" });
  const still = page.getByRole("switch", { name: /^हलचल कम करें/ });
  await own.click();
  await still.click();
  await page.reload();
  await expect(own).toBeChecked();
  await expect(still).toBeChecked();
  await expect(page.locator("body")).toHaveCSS("font-family", /^system-ui,/);
  for (const row of ["#setting-font", "#setting-motion"])
    expect(await page.locator(row).evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.locator("#setting-motion").scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("comfort-hindi.png"), animations: "disabled" });
});

test("logo colour changes the mark, survives reload and returns to the brand colour", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Appearance");
  await app.open(page, "/settings/this-device", ws);
  const picker = page.getByLabel("Logo colour");
  const mark = page.locator(".chausar-logo-tile").first();
  // The startup mark can unmount while the settings page loads.
  await expect(picker).toBeVisible();
  const brand = "rgb(47, 182, 124)";
  await expect(mark).toHaveCSS("fill", brand);
  await picker.fill("#a020c0");
  await expect.poll(() => mark.evaluate((el) => getComputedStyle(el).fill)).not.toBe(brand);
  const chosen = await mark.evaluate((el) => getComputedStyle(el).fill);
  await page.reload();
  await expect(picker).toHaveValue("#a020c0");
  await expect.poll(() => mark.evaluate((el) => getComputedStyle(el).fill)).toBe(chosen);
  await page.getByRole("radio", { name: "Dark", exact: true }).click();
  await expect.poll(() => mark.evaluate((el) => getComputedStyle(el).fill)).not.toBe(brand);
  await page.emulateMedia({ forcedColors: "active" });
  await expect
    .poll(() => mark.evaluate((el) => getComputedStyle(el).fill))
    .toBe(
      await page.evaluate(() => {
        const probe = document.body.appendChild(document.createElement("span"));
        probe.style.color = "CanvasText";
        const color = getComputedStyle(probe).color;
        probe.remove();
        return color;
      }),
    );
  await page.emulateMedia({ forcedColors: "none" });
  await page.getByRole("radio", { name: "Light", exact: true }).click();
  await page.getByRole("button", { name: "Use brand colour" }).click();
  await expect.poll(() => mark.evaluate((el) => getComputedStyle(el).fill)).toBe(brand);
  await page.reload();
  await expect(page.getByText("Using brand colour")).toBeVisible();
  await expect.poll(() => mark.evaluate((el) => getComputedStyle(el).fill)).toBe(brand);
});

test("Hindi logo colour choice survives reload and reset", async ({ app, page }) => {
  const ws = await app.workspace("रंग");
  await app.open(page, "/settings/this-device", ws);
  await page.getByRole("radio", { name: "हिन्दी" }).click();
  const picker = page.getByLabel("लोगो का रंग");
  await picker.fill("#375ab0");
  await page.reload();
  await expect(picker).toHaveValue("#375ab0");
  await page.getByRole("button", { name: "मूल रंग लगाएँ" }).click();
  await page.reload();
  await expect(page.getByText("मूल रंग लगा है")).toBeVisible();
});
