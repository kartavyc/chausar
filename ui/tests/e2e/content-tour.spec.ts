import AxeBuilder from "@axe-core/playwright";
import { readFile } from "node:fs/promises";
import type { Locator, Page } from "@playwright/test";
import { expect, test, type Stage } from "./fixtures";
import { picture } from "./pictures";

// A fictional sunroom. Straight edges in the room become curves in the 2:1 source,
// so a flat crop, an inverted pitch and a broken seam are easy to spot.
async function sunroom(page: Page) {
  return page.evaluate(() => {
    const canvas = document.createElement("canvas");
    const w = (canvas.width = 1920),
      h = (canvas.height = 960);
    const ctx = canvas.getContext("2d")!;
    const frame = ctx.createImageData(w, h);
    for (let row = 0; row < h; row++) {
      const up = Math.tan(Math.PI * (0.5 - row / h));
      for (let col = 0; col < w; col++) {
        const angle = (col / w - 0.5) * Math.PI * 2,
          dx = Math.sin(angle),
          dz = Math.cos(angle);
        const size = Math.max(Math.abs(dx), Math.abs(dz), Math.abs(up) * 1.45);
        const x = dx / size,
          z = dz / size,
          y = up / size;
        let colour = [228, 212, 184],
          light = 0.9 + 0.14 * y + 0.06 * x;
        if (Math.abs(y) > 0.689) {
          if (y < 0) {
            const board = Math.floor(x * 16);
            colour = [176, 118, 75];
            light = 0.85 + 0.05 * Math.sin(board * 42) + 0.1 * z;
            if (x * 16 - board < 0.034 || (z * 4 + 5 + (board % 2) * 0.5) % 1 < 0.007) light *= 0.66;
            if (x < -0.15 && z > -0.5 && z < 0.8) light *= 1.28;
            if (Math.abs(x) < 0.56 && Math.abs(z - 0.06) < 0.48) {
              colour = [125, 62, 44];
              if (Math.abs(x) > 0.48 || Math.abs(z - 0.06) > 0.4 || Math.abs(Math.sin((x + z) * 25)) < 0.12)
                colour = [224, 189, 130];
            }
          } else {
            colour = [249, 242, 226];
            light = 0.96 - 0.12 * Math.abs(x * z);
          }
        } else if (z > 0.999) {
          if (x < 0.08 && x > -0.93 && Math.abs(y - 0.04) < 0.5) {
            colour = [159, 208, 232];
            light = 1.08 - y * 0.23;
            if (y < -0.05 + 0.055 * Math.sin(x * 9)) colour = [102, 157, 151];
            if (y < -0.2 + 0.048 * Math.cos(x * 18)) colour = [57, 109, 89];
            if (
              Math.abs(y - 0.04) > 0.47 ||
              Math.abs(x + 0.42) > 0.47 ||
              Math.abs(Math.sin((x + 0.42) * 6.6)) < 0.07 ||
              Math.abs(y + 0.3) < 0.018
            )
              colour = [80, 63, 52];
          }
          if (x > 0.3 && x < 0.87 && y < 0.43) {
            colour = [114, 68, 44];
            light = 0.91 + 0.05 * Math.sin(x * 150);
            if (x < 0.32 || x > 0.85 || y > 0.4 || Math.abs(y + 0.04) < 0.008) light *= 0.6;
            if (Math.hypot(x - 0.39, y + 0.12) < 0.02) colour = [220, 165, 83];
          }
          if (x < 0.12 && x > -0.96 && y < -0.36 && y > -0.43) colour = [72, 55, 50];
        } else if (x < -0.999) {
          colour = [48, 95, 95];
          light = 1 + 0.25 * z;
          if (Math.abs(z) < 0.36 && Math.abs(y - 0.08) < 0.37) {
            colour = [235, 206, 148];
            if (y < 0.06 + 0.1 * Math.sin(z * 6)) colour = [189, 90, 54];
            if (y < -0.1 - 0.1 * Math.sin(z * 8)) colour = [45, 101, 98];
            if (Math.abs(z) > 0.335 || Math.abs(y - 0.08) > 0.34) colour = [65, 48, 34];
          }
        } else if (z < -0.999) colour = [84, 122, 135];
        if (Math.abs(y) < 0.689 && (y < -0.61 || y > 0.63)) colour = [79, 55, 45];
        const i = (row * w + col) * 4;
        for (let channel = 0; channel < 3; channel++) frame.data[i + channel] = colour[channel]! * light;
        frame.data[i + 3] = 255;
      }
    }
    ctx.putImageData(frame, 0, 0);
    return canvas.toDataURL("image/jpeg", 0.94).split(",")[1]!;
  });
}

async function setup(page: Page, app: Stage, hi = false) {
  const ws = await app.workspace("Sunroom tours");
  const photos = [await picture(app.call, ws, "Sage.png", 100), await picture(app.call, ws, "Sea.png", 200)];
  const panorama = (
    (await app.call(
      "content.asset_import",
      {
        name: "Sunroom.jpg",
        base64: await sunroom(page),
        provenance: { origin: "generated" },
        rights: {
          licence: "owned",
          uses: hi ? ["internal"] : ["web"],
          attribution: hi ? "नमूना स्टूडियो" : "Sample studio",
        },
      },
      ws,
    )) as { asset: { id: string } }
  ).asset.id;
  const rooms = [
    {
      id: "l",
      name: hi ? "बैठक" : "Sunroom",
      photos,
      panorama,
      note: hi ? "बड़ी खिड़की से बगीचे का नज़ारा।" : "The west window looks out over the garden.",
      hotspots: [
        { to: "b", yaw: 28, pitch: -5, label: hi ? "छत देखें" : "To the terrace" },
        { to: "k", yaw: 179, pitch: 25 },
      ],
    },
    { id: "b", name: hi ? "छत" : "Terrace", photos },
    {
      id: "k",
      name: hi ? "रसोई" : "Kitchen",
      panorama,
      photos: [],
      hotspots: [{ to: "l", yaw: 0, pitch: 0 }],
    },
    {
      id: "e",
      name: hi ? "प्रवेश" : "Entrance",
      photos: [],
      note: "</script><img src='bad' onerror='throw 1'>",
    },
  ];
  const body = { property: hi ? "नीम निवास" : "Neem House", area: hi ? "पश्चिम" : "West garden", rooms };
  const project = (await app.call(
    "content.project_save",
    { kind: "walkthrough", title: body.property, body },
    ws,
  )) as { id: string };
  await app.open(page, "/content/projects/" + project.id, ws);
  return { ws, id: project.id, panorama, photos, project };
}

function button(root: Page | Locator, name: string) {
  return root.getByRole("button", { name, exact: true });
}

async function center(button: Locator) {
  return button.evaluate((b) => [parseFloat(b.style.left), parseFloat(b.style.top)]);
}
async function locationAfterUp(stage: Locator, spot: Locator) {
  const [x, y] = await center(spot);
  expect(x).toBeGreaterThan(50);
  await stage.press("ArrowUp");
  await expect.poll(async () => (await center(spot))[1]).toBeGreaterThan(y!);
  return center(spot);
}

test("visitor tour follows the current draft with keyboard, pointer and photos, without saving", async ({
  page,
  app,
}, info) => {
  test.setTimeout(60_000);
  const { ws, id, project } = await setup(page, app);
  await page.setViewportSize({ width: 1440, height: 1024 });
  const look = page.getByRole("region", { name: "Looking around" });
  const text = look.getByLabel("Words on the spot").first();
  await text.fill("Step onto the terrace");
  await look.locator("canvas").first().waitFor();
  await text.scrollIntoViewIfNeeded();
  await page.screenshot({ path: info.outputPath("tile.png") });
  await button(page, "Preview tour").click();
  const modal = page.getByRole("dialog", { name: "Preview tour" });
  const stage = modal.getByRole("group", { name: /Room view/ });
  const spot = button(stage, "Step onto the terrace");
  await expect(spot).toBeVisible();
  await expect(stage).toBeFocused();
  await expect(modal).toContainText("Unsaved changes to version 1");
  await expect(modal).toContainText("AI-generated image");
  await expect(modal).toContainText("Sample studio");
  await page.screenshot({ path: info.outputPath("tour.png") });
  const checks = await new AxeBuilder({ page })
    .include('[role="dialog"]')
    .withTags(["wcag2a", "wcag2aa", "wcag22aa"])
    .analyze();
  expect(checks.violations.map((v) => [v.id, v.nodes.map((n) => n.target)])).toEqual([]);
  const [x] = await locationAfterUp(stage, spot);
  await button(modal, "Zoom in").click();
  await expect.poll(async () => (await center(spot))[0]).toBeGreaterThan(x!);
  await button(modal, "Reset view").click();
  const box = (await stage.boundingBox())!;
  await page.mouse.move(box.x + 120, box.y + 155);
  await page.mouse.down();
  await page.mouse.move(box.x + 230, box.y + 190, { steps: 5 });
  await page.mouse.up();
  await expect.poll(async () => (await center(spot))[0]).toBeGreaterThan(x! + 5);
  await spot.click();
  await expect(button(modal, "Terrace")).toHaveAttribute("aria-current", "true");
  await expect(stage.getByRole("img", { name: "Terrace, photo 1" })).toBeVisible();
  await stage.press("ArrowRight");
  await expect(stage.getByRole("img", { name: "Terrace, photo 2" })).toBeVisible();
  await stage.press("PageUp");
  await expect(spot).toBeVisible();
  await button(modal, "Find a spot").click();
  await button(modal, "Find a spot").click();
  const kitchen = button(stage, "Go to Kitchen");
  await expect(kitchen).toBeVisible();
  await expect(spot).toHaveCount(0);
  await expect(kitchen).toBeFocused();
  await page.screenshot({ path: info.outputPath("seam.png") });
  await page.keyboard.press("Enter");
  await expect(stage).toBeFocused();
  await button(stage, "Go to Sunroom").click();
  await button(modal, "Show photos").click();
  await button(modal, "Photo 2").click();
  await expect(stage.getByRole("img", { name: "Sunroom, photo 2" })).toBeVisible();
  await button(modal, "Show 360 view").click();
  await expect(spot).toBeVisible();
  await button(modal, "Entrance").click();
  await expect(stage).toContainText("This room has no photo.");
  await expect(modal).toContainText("</script><img");
  await expect(modal.locator("img")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(button(page, "Preview tour")).toBeFocused();
  await expect(text).toHaveValue("Step onto the terrace");
  await look
    .getByRole("button", { name: /Preview from this spot/ })
    .first()
    .click();
  await expect(spot).toBeVisible();
  expect(await center(spot)).toEqual([50, 50]);
  await page.keyboard.press("Escape");
  expect(await app.call("content.project_get", { id }, ws)).toEqual(project);
  expect(await app.call("content.assets", { kind: "document" }, ws)).toMatchObject({ total: 0 });
});

test("visitor tour and the downloaded page project the same directions offline", async ({
  page,
  app,
}, info) => {
  test.setTimeout(60_000);
  const { ws, id } = await setup(page, app);
  await page.setViewportSize({ width: 1280, height: 1000 });
  await button(page, "Preview tour").click();
  const modal = page.getByRole("dialog", { name: "Preview tour" });
  const stage = modal.getByRole("group", { name: /Room view/ });
  const spot = button(stage, "To the terrace");
  await expect(spot).toBeVisible();
  const pos = await locationAfterUp(stage, spot);
  await page.keyboard.press("Escape");
  await app.call(
    "content.review",
    { id, action: "approve", expected_version: 1, expected_state: "draft" },
    ws,
  );
  const web = page.getByRole("region", { name: "Page for the web" });
  await button(web, "Make the page").click();
  const download = page.waitForEvent("download");
  await button(web, "Download").click();
  const html = await readFile(await (await download).path(), "utf8");
  const docs = (await app.call("content.assets", { kind: "document" }, ws)) as { assets: { id: string }[] };
  const pageId = docs.assets[0]!.id;
  await app.call("content.asset_archive", { id: pageId }, ws);
  await expect(web).toContainText("Restore the page");
  await expect(button(web, "Download")).toHaveCount(0);
  await app.call("content.asset_restore", { id: pageId }, ws);
  await expect(button(web, "Download")).toBeVisible();
  const visitor = await page.context().newPage();
  await visitor.setViewportSize({ width: 1100, height: 1050 });
  const unexpected: string[] = [];
  visitor.on("pageerror", (e) => unexpected.push(e.message));
  await visitor.route("**/*", (r) => {
    unexpected.push(r.request().url());
    return r.abort();
  });
  await visitor.setContent(html);
  const room = visitor.locator("#stage");
  const next = button(room, "To the terrace");
  await expect(next).toBeVisible();
  await expect(visitor.locator("#disclosure")).toContainText("made with AI");
  await expect(room).toContainText("AI-generated image");
  await expect(visitor.locator("#credit")).toHaveText("Sample studio");
  await visitor.screenshot({ path: info.outputPath("offline.png") });
  const projected = await locationAfterUp(room, next);
  expect(projected[0]).toBeCloseTo(pos[0]!, 1);
  expect(projected[1]).toBeCloseTo(pos[1]!, 1);
  await next.click();
  await expect(room.getByRole("img", { name: "Terrace, photo 1" })).toBeVisible();
  await button(visitor, "Entrance").click();
  await expect(room).toHaveText("This room has no photo.");
  await expect(visitor.locator("#note")).toContainText("</script><img");
  await expect(visitor.locator("img")).toHaveCount(0);
  // Hold an actual decoded panorama until its room has been replaced. In software
  // mode the page must still navigate and ignore the previous room's onload.
  await visitor.evaluate(() => {
    const original = HTMLCanvasElement.prototype.getContext;
    HTMLCanvasElement.prototype.getContext = new Proxy(original, {
      apply: (target, self, args) => (args[0].startsWith("webgl") ? null : Reflect.apply(target, self, args)),
    });
    const previous = window.Image;
    window.Image = new Proxy(previous, {
      construct(target, args) {
        const image = Reflect.construct(target, args) as HTMLImageElement;
        window.Image = previous;
        image.addEventListener(
          "load",
          (event) => {
            event.stopImmediatePropagation();
            window.addEventListener("deliver-room", () => image.onload?.call(image, event), { once: true });
            document.body.dataset.held = "yes";
          },
          { once: true },
        );
        return image;
      },
    });
  });
  await button(visitor, "Sunroom").click();
  await expect(visitor.locator("body")).toHaveAttribute("data-held", "yes");
  await button(visitor, "Kitchen").click();
  const back = button(room, "Go to Sunroom");
  await expect(back).toBeVisible();
  expect(await room.locator("canvas").evaluate((c: HTMLCanvasElement) => !!c.getContext("2d"))).toBeTruthy();
  await visitor.evaluate(() => window.dispatchEvent(new Event("deliver-room")));
  await room.press("ArrowUp");
  await expect.poll(async () => (await center(back))[1]).toBeGreaterThan(50);
  await back.click();
  await expect(next).toBeVisible();
  expect(unexpected).toEqual([]);
  await visitor.close();
});

test.describe("small touch screen", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 }, colorScheme: "dark" });
  test("Hindi visitor tour can look around without WebGL and respects changing permission", async ({
    page,
    app,
  }, info) => {
    await page.addInitScript(() => {
      localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" }));
      const original = HTMLCanvasElement.prototype.getContext;
      HTMLCanvasElement.prototype.getContext = new Proxy(original, {
        apply: (target, self, args) =>
          args[0].startsWith("webgl") ? null : Reflect.apply(target, self, args),
      });
    });
    const { ws, panorama } = await setup(page, app, true);
    await button(page, "सैर का पूर्वावलोकन").tap();
    const modal = page.getByRole("dialog", { name: "सैर का पूर्वावलोकन" });
    const stage = modal.getByRole("group", { name: /कमरे का दृश्य/ });
    const spot = button(stage, "छत देखें");
    await expect(spot).toBeVisible();
    await expect(modal).toContainText("सिर्फ़ पूर्वावलोकन");
    expect(await modal.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBeTruthy();
    expect(
      await stage.locator("canvas").evaluate((c: HTMLCanvasElement) => !!c.getContext("2d")),
    ).toBeTruthy();
    await page.screenshot({ path: info.outputPath("narrow-hi.png") });
    await locationAfterUp(stage, spot);
    await spot.tap();
    await expect(button(modal, "छत")).toHaveAttribute("aria-current", "true");
    await button(modal, "बैठक").tap();
    await expect(spot).toBeVisible();
    await app.call(
      "content.asset_update",
      { id: panorama, rights: { licence: "owned", people: [{ name: "Fiction", consent: "refused" }] } },
      ws,
    );
    await expect(stage).toContainText("अनुमति नहीं है");
    await expect(stage.locator("canvas")).toHaveCount(0);
  });
});

test("visitor tour clears old images, camera listeners and GPU state on room changes", async ({
  page,
  app,
}) => {
  const { ws, panorama } = await setup(page, app);
  const gpu = await page.evaluate(() => !!document.createElement("canvas").getContext("webgl"));
  const gate = Promise.withResolvers<void>();
  let hold = true;
  await page.route("**/files/" + panorama + "?*", async (route) => {
    if (hold) {
      hold = false;
      await gate.promise;
    }
    await route.continue();
  });
  await button(page, "Preview tour").click();
  const modal = page.getByRole("dialog", { name: "Preview tour" });
  const stage = modal.getByRole("group", { name: /Room view/ });
  await expect.poll(() => hold).toBeFalsy();
  await button(modal, "Terrace").click();
  await expect(stage.getByRole("img", { name: "Terrace, photo 1" })).toBeVisible();
  gate.resolve();
  await stage.press("ArrowRight");
  await expect(stage.getByRole("img", { name: "Terrace, photo 2" })).toBeVisible();
  await expect(stage.locator("canvas")).toHaveCount(0);
  await button(modal, "Sunroom").click();
  const spot = button(stage, "To the terrace");
  await expect(spot).toBeVisible();
  const [x] = await center(spot);
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(async () => (await center(spot))[0]).toBeGreaterThan(x! + 5);
  const old = await stage.locator("canvas").evaluateHandle((c: HTMLCanvasElement) => ({
    gl: c.getContext("webgl"),
    host: c.parentElement!,
    canvas: c,
  }));
  if (gpu) expect(await old.evaluate((o) => !!o.gl)).toBeTruthy();
  await spot.click();
  await expect(stage).toBeFocused();
  expect(
    await old.evaluate(({ host, canvas, gl }) => ({
      detached: !canvas.isConnected,
      released: !gl || gl.isContextLost() || !gl.getParameter(gl.CURRENT_PROGRAM),
      passive: host.dispatchEvent(new WheelEvent("wheel", { cancelable: true, deltaY: 30 })),
    })),
  ).toEqual({ detached: true, released: true, passive: true });
  await old.dispose();
  await button(modal, "Sunroom").click();
  await expect(spot).toBeVisible();
  if (gpu) {
    const lost = await stage.locator("canvas").evaluate((c: HTMLCanvasElement) => {
      const ext = c.getContext("webgl")?.getExtension("WEBGL_lose_context");
      ext?.loseContext();
      return !!ext;
    });
    if (lost)
      await expect
        .poll(() => stage.locator("canvas").evaluate((c: HTMLCanvasElement) => !!c.getContext("2d")))
        .toBeTruthy();
  }
  await stage.press("ArrowUp");
  await expect.poll(async () => (await center(spot))[1]).toBeGreaterThan(60);
  await app.call("content.asset_archive", { id: panorama }, ws);
  await expect(stage).toContainText("Restore this photo");
  await expect(stage.locator("canvas")).toHaveCount(0);
  await app.call("content.asset_restore", { id: panorama }, ws);
  await expect(spot).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(button(page, "Preview tour")).toBeFocused();
});
