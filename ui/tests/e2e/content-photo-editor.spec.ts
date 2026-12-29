import { readFile } from "node:fs/promises";
import AxeBuilder from "@axe-core/playwright";
import type { Page } from "@playwright/test";
import type { ContentProject, MarketListing } from "../../src/contracts";
import { test, expect } from "./fixtures";
import { picture } from "./pictures";

// A made-up tin photographed against two colours. The crop direction is measurable at its top edge.
function product(page: Page) {
  return page.evaluate(() => {
    const image = document.createElement("canvas");
    image.width = 640;
    image.height = 480;
    const ctx = image.getContext("2d")!;
    ctx.fillStyle = "#264c45";
    ctx.fillRect(0, 0, 320, 480);
    ctx.fillStyle = "#ffcf82";
    ctx.fillRect(320, 0, 320, 480);
    ctx.fillStyle = "#c68b64";
    ctx.fillRect(0, 376, 640, 104);
    const oval = (x: number, y: number, w: number, h: number, colour: string) => {
      ctx.fillStyle = colour;
      ctx.beginPath();
      ctx.ellipse(x, y, w, h, 0, 0, 2 * Math.PI);
      ctx.fill();
    };
    oval(268, 415, 204, 26, "#6c351e66");
    oval(346, 397, 120, 24, "#623a22");
    const gold = ctx.createLinearGradient(226, 0, 466, 0);
    gold.addColorStop(0, "#a04b2c");
    gold.addColorStop(0.6, "#f2894d");
    gold.addColorStop(1, "#ef6831");
    ctx.fillStyle = gold;
    ctx.fillRect(226, 86, 240, 310);
    oval(346, 394, 120, 21, "#bd5123");
    ctx.fillStyle = "#1b342e";
    ctx.fillRect(224, 85, 244, 22);
    oval(346, 108, 122, 22, "#1b342e");
    oval(346, 83, 122, 22, "#51645c");
    oval(346, 84, 113, 18, "#2b443b");
    oval(346, 207, 48, 48, "#ffdb8e");
    ctx.fillStyle = "#233931";
    ctx.textAlign = "center";
    ctx.font = "bold 39px Georgia";
    ctx.fillText("Daybreak", 346, 303);
    ctx.font = "bold 17px sans-serif";
    ctx.fillText("C O F F E E", 346, 335);
    return image.toDataURL("image/png").split(",")[1]!;
  });
}
function cropColour(page: Page) {
  return edited(page).evaluate(async (img: HTMLImageElement) => {
    await img.decode();
    const ctx = document.createElement("canvas").getContext("2d")!;
    ctx.drawImage(img, 0, 0, 100, 100);
    return ctx.getImageData(50, 4, 1, 1).data[0];
  });
}
const dialog = (page: Page) => page.getByRole("dialog", { name: "Photo editor" });
const edited = (page: Page) => dialog(page).getByRole("img", { name: "Preview of Edited photo" });

test("a Marketplace photo edit stays unsaved through comparison then exports the exact approved pixels", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Daybreak Coffee");
  const other = await app.workspace("Other studio");
  await picture(app.call, other, "unrelated.png");
  const {
    asset: { id },
  } = (await app.call(
    "content.asset_import",
    {
      base64: await product(page),
      name: "daybreak.png",
      rights: { licence: "owned", uses: ["social", "ads", "web", "print"] },
    },
    ws,
  )) as { asset: { id: string } };
  await page.setViewportSize({ width: 1100, height: 720 });
  await app.open(page, "/market", ws);
  await page.getByRole("button", { name: "Create content", exact: true }).click();
  const area = page.getByRole("region", { name: "Start in Content" });
  const photo = area.getByRole("link", { name: "Photo editor" });
  await expect(photo).toBeVisible();
  await page.screenshot({ path: info.outputPath("market-create.png") });
  await photo.click();
  const modal = dialog(page);
  await expect(modal).toContainText("workspace’s library");
  await expect(modal.getByRole("checkbox", { name: "daybreak.png" })).toBeVisible();
  await expect(modal).not.toContainText("unrelated.png");
  await modal.getByRole("checkbox", { name: "daybreak.png" }).click();
  await expect(modal.getByText("daybreak.png", { exact: true })).toBeVisible();
  const save = modal.getByRole("button", { name: "Save as design" });
  await expect(save).toBeEnabled();
  const original = await edited(page).getAttribute("src");
  const zoom = modal.getByRole("spinbutton", { name: "Zoom value" });
  await zoom.fill("200");
  const x = modal.getByRole("slider", { name: "Horizontal position" });
  await x.press("Home");
  await modal.getByRole("slider", { name: "Vertical position" }).press("Home");
  await expect(save).toBeEnabled();
  expect(await cropColour(page)).toBeLessThan(60);
  await x.press("End");
  await expect(save).toBeEnabled();
  expect(await cropColour(page)).toBeGreaterThan(230);
  await modal.getByRole("button", { name: "Reset Horizontal position" }).click();
  await expect(zoom).toHaveValue("200");
  await expect(x).toHaveAttribute("aria-valuetext", "50%");
  await modal.getByRole("button", { name: "Reset Vertical position" }).click();
  await zoom.fill("110");
  await modal.getByRole("spinbutton", { name: "Saturation value" }).fill("-12");
  await modal.getByRole("slider", { name: "Warmth" }).press("PageUp");
  await expect(save).toBeEnabled();
  const after = await edited(page).getAttribute("src");
  expect(after).not.toEqual(original);
  await modal.getByRole("radio", { name: "Before", exact: true }).click();
  await expect(save).toBeDisabled();
  await expect(modal.getByRole("img", { name: "Preview of Original photo" })).toHaveAttribute(
    "src",
    original!,
  );
  await modal.getByRole("radio", { name: "After", exact: true }).click();
  await expect(edited(page)).toHaveAttribute("src", after!);
  await expect(app.call("content.projects", {}, ws)).resolves.toEqual([]);
  const axe = await new AxeBuilder({ page })
    .include("[role=dialog]")
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(axe.violations.map((v) => v.id)).toEqual([]);
  await page.screenshot({ path: info.outputPath("photo-editor.png") });
  await save.click();
  await expect(page).toHaveURL(/content\/projects\/prj_/);
  const project = new URL(page.url()).pathname.split("/").pop();
  const saved = (await app.call("content.project_get", { id: project }, ws)) as ContentProject;
  expect(saved).toMatchObject({
    kind: "design",
    body: {
      width: 640,
      height: 480,
      background: "transparent",
      steps: [{ op: "image", asset_id: id, rect: { w: 1.1 }, adjust: { saturation: -12, warmth: 20 } }],
    },
  });
  await page.reload();
  const form = page.getByRole("form", { name: "Words and photo" });
  await expect(form.getByRole("img", { name: /Preview of/ })).toHaveAttribute("src", after!);
  await form.getByRole("button", { name: "Edit layer 1", exact: true }).click();
  await form.getByText("Photo adjustments", { exact: true }).click();
  await expect(form.getByRole("slider", { name: "Saturation" })).toHaveValue("-12");
  await page.getByRole("button", { name: "Make a file" }).click();
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    page.getByRole("button", { name: "Download", exact: true }).click(),
  ]);
  const bytes = await readFile(await download.path());
  const matches = await page.evaluate(
    async ([expected, actual]) => {
      const pixels = async (url: string) => {
        const img = new Image();
        img.src = url;
        await img.decode();
        const canvas = document.createElement("canvas");
        canvas.width = img.width;
        canvas.height = img.height;
        const ctx = canvas.getContext("2d")!;
        ctx.drawImage(img, 0, 0);
        return ctx.getImageData(0, 0, img.width, img.height);
      };
      const a = await pixels(expected);
      const b = await pixels(actual);
      return a.width === b.width && a.height === b.height && a.data.every((x, i) => x === b.data[i]);
    },
    [after!, "data:image/png;base64," + bytes.toString("base64")] as const,
  );
  expect(matches).toBe(true);
});

test("the Studio imports a photo transparently and cancelling a resized preview leaves only the original", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("North Studio");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/content", ws);
  await page.getByRole("button", { name: "More tools" }).click();
  await page.getByRole("button", { name: "Photo editor", exact: true }).click();
  const modal = dialog(page);
  const picker = page.waitForEvent("filechooser");
  await modal.getByRole("button", { name: "Add files" }).click();
  await (
    await picker
  ).setFiles({
    name: "poster.png",
    mimeType: "image/png",
    buffer: Buffer.from(await product(page), "base64"),
  });
  // Selection replaces the picker. Verify the editor instead of waiting for a checked state.
  await modal.getByRole("checkbox", { name: "poster.png" }).click();
  await expect(modal.getByText("poster.png", { exact: true })).toBeVisible();
  await modal.getByRole("combobox", { name: "Size" }).click();
  await page.getByRole("option", { name: /Portrait/ }).click();
  await expect(modal).toContainText("1080 × 1350 px");
  await expect(modal.getByRole("slider", { name: "Horizontal position" })).toBeVisible();
  await modal.getByRole("spinbutton", { name: "Horizontal position value" }).fill("60");
  await expect(modal.getByRole("button", { name: "Save as design" })).toBeEnabled();
  await expect.poll(() => edited(page).evaluate((img: HTMLImageElement) => img.naturalHeight)).toBe(800);
  await expect.poll(() => modal.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await page.screenshot({ path: info.outputPath("photo-phone.png") });
  const last = modal.getByRole("slider", { name: "Warmth" });
  await last.press("ArrowRight");
  await expect(last).toHaveValue("1");
  await expect(last).toBeInViewport({ ratio: 1 });
  await expect
    .poll(() =>
      last.evaluate((el) => {
        const { x, y, width, height } = el.getBoundingClientRect();
        return document.elementFromPoint(x + width / 2, y + height - 1) === el;
      }),
    )
    .toBe(true);
  await expect(modal.getByRole("button", { name: "Save as design" })).toBeEnabled();
  await page.screenshot({ path: info.outputPath("photo-phone-adjustments.png") });
  await modal.getByText("Background removal", { exact: true }).click();
  await expect(modal.getByRole("button", { name: "Fetch it" })).toBeVisible();
  await modal.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(modal).toHaveCount(0);
  await expect(app.call("content.projects", {}, ws)).resolves.toEqual([]);
  await expect(app.call("content.assets", {}, ws)).resolves.toMatchObject({
    total: 1,
    assets: [{ name: "poster.png" }],
  });
  await page.goto(app.url + "/market?goal=content");
  await page
    .getByRole("region", { name: "Start in Content" })
    .getByRole("link", { name: "Cut from words" })
    .click();
  const cut = page.getByRole("dialog", { name: "Cut from words" });
  await expect(cut).toContainText("Video clips");
  await cut.getByRole("button", { name: "Cancel" }).click();
  await expect(cut).toHaveCount(0);
  await expect(page).toHaveURL(app.url + "/content");
  await expect(app.call("content.projects", {}, ws)).resolves.toEqual([]);
});

test("an installed Marketplace tool leads to the exact editor and availability is rechecked there", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Coffee");
  await picture(app.call, ws, "roast.png");
  // Only simulate catalogue status. The actual engine has no installed cutout model.
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    const ids = new Set<number>();
    socket.onMessage((message) => {
      const f = JSON.parse(String(message));
      if (f.op === "market.search") ids.add(f.id);
      server.send(message);
    });
    server.onMessage((message) => {
      const f = JSON.parse(String(message));
      if (!ids.delete(f.id) || !f.ok) return socket.send(message);
      for (const item of f.ok.items as MarketListing[]) {
        if (item.kind === "creative" && item.id === "model-u2netp")
          item.installed = {
            installation: "model:u2netp",
            version: "",
            health: { state: "working", words: "On this computer, checked against its published checksum." },
          };
      }
      socket.send(JSON.stringify(f));
    });
  });
  await app.open(page, "/market?goal=content", ws);
  await page.getByRole("link", { name: "Remove background", exact: true }).click();
  await expect(page).toHaveURL(/content\?tool=background/);
  const modal = dialog(page);
  await modal.getByRole("checkbox", { name: "roast.png" }).click();
  await expect(modal.getByText("roast.png", { exact: true })).toBeVisible();
  await expect(modal.getByRole("button", { name: "Fetch it" })).toBeVisible();
  await expect(modal.getByRole("checkbox", { name: "Remove background" })).toHaveCount(0);
  await expect(app.call("content.projects", {}, ws)).resolves.toEqual([]);
});

test("a viewer cannot reopen an editor through a bookmarked Marketplace shortcut", async ({ page, app }) => {
  const ws = await app.workspace("Editorial team");
  await app.open(page, "/content?tool=photo", ws);
  await expect(dialog(page)).toBeVisible();
  const { code } = (await app.call("devices.pair_start", {
    name: "Reader",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Reader" }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  for (const tool of ["photo", "background", "cut"]) {
    await page.goto(app.url + "/content?tool=" + tool);
    await expect(page.getByRole("radio", { name: "Library", exact: true })).toBeChecked();
    await expect(page.getByRole("dialog", { name: /Photo editor|Cut from words/ })).toHaveCount(0);
  }
});
