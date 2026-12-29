import { readFileSync } from "node:fs";
import type { ContentProject, Render } from "../../src/contracts";
import { test, expect } from "./fixtures";
import { picture } from "./pictures";

test("review the opening, fix a price, compare and check the exported video with its actual SRT", async ({
  app,
  page,
}, info) => {
  test.setTimeout(110000);
  const ws = await app.workspace("Tea counter");
  const asset = await picture(app.call, ws, "tea-counter.png", 42);
  const { id } = (await app.call(
    "content.project_save",
    {
      kind: "video",
      title: "Sunday tea",
      body: {
        width: 320,
        height: 480,
        fps: 25,
        tracks: [
          { id: "main", kind: "video", clips: [{ id: "counter", asset_id: asset, duration_ms: 2200 }] },
        ],
        captions: {
          burn_in: false,
          language: "hi-IN",
          cues: [
            { start_ms: 100, end_ms: 950, text: "रविवार की चाय" },
            { start_ms: 1000, end_ms: 2100, text: "₹४९९ & pickup" },
          ],
        },
      },
    },
    ws,
  )) as ContentProject;
  await page.setViewportSize({ width: 1024, height: 800 });
  await app.open(page, "/content/projects/" + id, ws);
  const open = () => page.getByRole("button", { name: "Review cut", exact: true }).press("Enter");
  const modal = page.getByRole("dialog");
  const button = (name: string) => modal.getByRole("button", { name, exact: true });
  const controls = async (hi: boolean, actions: string[]) => {
    // Visibility alone passes even if the scrollport cuts a button in half.
    const jumps = hi
      ? ["पहला फ़्रेम", "शुरुआती शब्द", "अंक जाँचें", "अंत"]
      : ["First frame", "First words", "Check numbers", "Ending"];
    for (const name of [...jumps, ...actions]) {
      const control = button(name);
      await expect(control).toBeInViewport({ ratio: 0.99 });
      expect(
        await control.evaluate((el) => {
          const { left, right, top, bottom } = el.getBoundingClientRect();
          return [left + 6, right - 6].every((x) =>
            [top + 6, bottom - 6].every((y) => el.contains(document.elementFromPoint(x, y))),
          );
        }),
        name,
      ).toBe(true);
    }
    const selected = button(jumps[2]!);
    await expect(selected).toHaveAttribute("aria-pressed", "true");
    await expect
      .poll(() =>
        selected.evaluate((el) => {
          const luminance = (rgb: string) => {
            const [r, g, b] = rgb
              .match(/\d+/g)!
              .map(Number)
              .map((n) => {
                const c = n / 255;
                return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
              });
            return 0.2126 * r! + 0.7152 * g! + 0.0722 * b!;
          };
          const style = getComputedStyle(el);
          const fg = luminance(style.color),
            bg = luminance(style.backgroundColor);
          return (Math.max(fg, bg) + 0.05) / (Math.min(fg, bg) + 0.05);
        }),
      )
      .toBeGreaterThanOrEqual(4.5);
    expect(
      await modal.evaluate((el) =>
        [el, ...el.querySelectorAll("div")].every(
          (node) => node.scrollWidth <= node.clientWidth + 1 || getComputedStyle(node).overflowX === "hidden",
        ),
      ),
    ).toBe(true);
  };
  await open();
  await expect(modal.getByRole("img")).toBeVisible({ timeout: 15000 });
  await button("Add opening title").press("Enter");
  await modal.getByRole("textbox", { name: "Title text" }).fill("Tea for two");
  await expect(modal.getByRole("img", { name: "Preview before saving" })).toBeVisible({ timeout: 15000 });
  await button("Apply to video").click();
  await expect(modal).toBeHidden();
  await expect(page.getByText("Saved as version 2", { exact: true })).toBeVisible();
  expect(await page.locator(".toasts").textContent()).not.toContain("Saved as");
  await open();
  await button("Check numbers").press("Enter");
  await button("Fix this caption").press("Enter");
  const text = modal.getByRole("textbox", { name: "Caption text" });
  await expect(text).toHaveValue("₹४९९ & pickup");
  await text.fill("₹५४९ & pickup");
  await text.press("Control+Enter");
  await expect(modal).toBeHidden();
  await expect(page.getByText("Saved as version 3", { exact: true })).toBeVisible();
  await expect(page.getByText("Saved as version 2", { exact: true })).toHaveCount(0);
  const preview = page.getByRole("region", { name: "Draft preview", exact: true });
  await expect(preview).toHaveCount(1);
  await expect(preview).toContainText("₹५४९ & pickup");
  await expect(preview).not.toContainText("₹४९९ & pickup");
  expect(await page.locator(".toasts").textContent()).not.toContain("Saved as");
  await open();
  await button("Compare with version 2").press("Enter");
  const newer = modal.getByRole("radio", { name: "Export version 3" });
  const earlier = modal.getByRole("radio", { name: "Export version 2" });
  await expect(newer).toBeChecked();
  await page.keyboard.press("Tab");
  await expect(modal.getByRole("slider", { name: "Moment" })).toBeFocused();
  for (const name of ["First frame", "First words", "Check numbers"]) {
    await page.keyboard.press("Tab");
    await expect(button(name)).toBeFocused();
    if (name === "First words") {
      await page.keyboard.press("Enter");
      await expect(modal.getByText("रविवार की चाय", { exact: true })).toHaveCount(2);
    }
  }
  await page.keyboard.press("Enter");
  await expect(modal.getByRole("slider")).toHaveValue("1550");
  await newer.press("ArrowLeft");
  await expect(earlier).toBeChecked();
  await expect(button("Export version 2")).toBeEnabled();
  await expect(button("Fix this caption")).toHaveCount(0);
  await earlier.press("ArrowRight");
  await expect(newer).toBeChecked();
  await expect(modal.getByText("₹४९९ & pickup", { exact: true })).toBeVisible();
  await expect(modal.getByText("₹५४९ & pickup", { exact: true })).toBeVisible();
  await expect(modal.getByRole("img", { name: /00:01\.550/ })).toHaveCount(2, { timeout: 20000 });
  await expect(button("Fix this caption")).toHaveAccessibleDescription(/₹५४९ & pickup/);
  await controls(false, ["Edit title card", "Fix this caption", "Export version 3"]);
  await page.screenshot({ path: info.outputPath("compare.png") });
  expect(await app.call("content.renders", { id }, ws)).toEqual([]);
  await button("Export version 3").press("Enter");
  await expect(modal.locator("video")).toHaveAttribute("src", /^blob:/, { timeout: 65000 });
  await expect(modal.getByText("The SRT file matches the saved words and times.")).toBeVisible();
  expect(await page.locator(".toasts").textContent()).not.toContain("Making the file");
  await button("Play video").press("Enter");
  await expect
    .poll(() => modal.locator("video").evaluate((video: HTMLVideoElement) => video.currentTime))
    .toBeGreaterThan(0);
  await button("Check numbers").press("Enter");
  await expect(modal.locator("video")).toHaveJSProperty("paused", true);
  await expect(modal.locator("video")).toHaveJSProperty("seeking", false);
  await controls(false, ["Play video", "Download MP4", "Download SRT"]);
  await expect(modal.getByText("₹५४९ & pickup", { exact: true })).toBeInViewport({ ratio: 0.99 });
  await expect
    .poll(() => modal.locator("video").evaluate((video: HTMLVideoElement) => video.currentTime))
    .toBeCloseTo(1.55, 2);
  const renders = (await app.call("content.renders", { id }, ws)) as Render[];
  expect(renders).toHaveLength(1);
  expect(renders[0]).toMatchObject({ state: "done", project_version: 3 });
  expect(await app.call("content.project_get", { id }, ws)).toMatchObject({ version: 3, state: "draft" });
  const download = page.waitForEvent("download");
  await button("Download SRT").click();
  expect(readFileSync(await (await download).path(), "utf8")).toContain("₹५४९ &amp; pickup");
  await page.screenshot({ path: info.outputPath("handoff.png") });
  await page.keyboard.press("Escape");
  await page.setViewportSize({ width: 360, height: 780 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.reload();
  await page.getByRole("button", { name: "वीडियो जाँचें", exact: true }).press("Enter");
  await button("संस्करण 2 से तुलना करें").press("Enter");
  await button("अंक जाँचें").press("Enter");
  await expect(modal.getByRole("img")).toHaveCount(2, { timeout: 20000 });
  await controls(true, ["शीर्षक बदलें", "यह कैप्शन सुधारें", "संस्करण 3 निर्यात करें"]);
  await page.screenshot({ path: info.outputPath("comparison-hi.png") });
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "तैयार वीडियो चलाएँ", exact: true }).press("Enter");
  await button("अंक जाँचें").press("Enter");
  await expect(modal.getByText("₹५४९ & pickup", { exact: true })).toBeInViewport({ ratio: 0.99 });
  await controls(true, ["वीडियो चलाएँ", "MP4 डाउनलोड करें", "SRT डाउनलोड करें"]);
});
