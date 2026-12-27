import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

// A wide studio illustration made exclusively in the test page. No disk files or external images.
async function picture(page: Page, mimeType = "image/png") {
  const data = await page.evaluate((mime) => {
    const canvas = document.createElement("canvas");
    canvas.width = 640;
    canvas.height = 400;
    const pen = canvas.getContext("2d")!;
    const sky = pen.createLinearGradient(0, 0, 640, 400);
    sky.addColorStop(0, "#ffbb72");
    sky.addColorStop(1, "#ae5671");
    pen.fillStyle = sky;
    pen.fillRect(0, 0, 640, 400);
    const ellipse = (x: number, y: number, w: number, h: number, c: string) => {
      pen.beginPath();
      pen.ellipse(x, y, w, h, 0, 0, Math.PI * 2);
      pen.fillStyle = c;
      pen.fill();
    };
    ellipse(114, 160, 67, 67, "#fff5d7");
    ellipse(30, 400, 310, 180, "#283168");
    ellipse(585, 355, 310, 169, "#444387");
    ellipse(325, 452, 350, 152, "#27255a");
    ellipse(328, 280, 87, 211, "#f0d7bb");
    ellipse(327, 204, 105, 58, "#233744");
    for (const x of [279, 375]) {
      ellipse(x, 202, 28, 31, "#ffffff");
      ellipse(x + 4, 207, 17, 20, "#293248");
      ellipse(x, 200, 5, 6, "#ffffff");
    }
    ellipse(327, 258, 11, 17, "#fe944c");
    return canvas.toDataURL(mime).split(",")[1]!;
  }, mimeType);
  return {
    name: "private-original." + mimeType.split("/")[1],
    mimeType,
    buffer: Buffer.from(data, "base64"),
  };
}

test("an owner crops a portrait locally, then sees it in agents and chat and can remove it", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio");
  const agent = (await app.call("agents.create", { name: "Rumi", avatar: { color: "#784fbc" } }, ws)) as {
    id: string;
  };
  const read = async () =>
    (await app.call("agents.get", { id: agent.id }, ws)) as { portrait?: string; avatar: { color: string } };
  const url = "/agents/" + agent.id + "?tab=details";
  await page.setViewportSize({ width: 1280, height: 720 });
  await app.open(page, url, ws);
  const file = page.locator('input[type=file][accept*="image/webp"]').first();
  const image = await picture(page);
  const pick = page.getByRole("button", { name: "Choose picture" });
  await expect(pick).toBeVisible();
  const [chooser] = await Promise.all([page.waitForEvent("filechooser"), pick.click()]);
  await chooser.setFiles(image);
  const dialog = page.getByRole("dialog", { name: "Crop picture" });
  const zoom = dialog.getByRole("slider", { name: "Zoom" });
  await zoom.press("ArrowRight");
  await expect(zoom).toHaveValue("101");
  await dialog.getByRole("slider", { name: "Horizontal" }).press("End");
  await dialog.getByRole("button", { name: "Reset crop" }).click();
  await expect(zoom).toHaveValue("100");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  expect((await read()).portrait).toBeFalsy();
  await file.setInputFiles(image);
  await expect(dialog).toBeVisible();
  await expect(dialog).toBeInViewport();
  await page.screenshot({ path: info.outputPath("crop.png"), animations: "disabled" });
  const expected = await dialog
    .locator("canvas")
    .last()
    .evaluate((canvas: HTMLCanvasElement) => {
      if (!canvas.getContext("2d")!.getImageData(48, 48, 1, 1).data[3]) throw new Error("Missing preview");
      return canvas.toDataURL();
    });
  await dialog.getByRole("button", { name: "Save picture" }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Replace picture" })).toBeVisible();
  expect((await read()).portrait).toHaveLength(32);
  await page.reload();
  const faces = page.locator('main img[src^="data:image/png"]');
  await expect(faces.first()).toHaveAttribute("src", expected);
  await page.screenshot({ path: info.outputPath("agent.png") });
  await page.goto(app.url + "/agents");
  await expect(
    page
      .getByRole("listitem")
      .filter({ has: page.getByRole("link", { name: /Rumi/ }) })
      .locator("img"),
  ).toHaveAttribute("src", expected);
  const chat = (await app.call("conversations.create", { agent_ids: [agent.id] }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: chat.id, text: "Check the schedule" }, ws);
  await page.goto(app.url + "/chat/" + chat.id);
  await expect(faces.first()).toHaveAttribute("src", expected);
  await page.goto(app.url + url);
  await page.getByRole("button", { name: "Remove picture" }).click();
  await page.getByRole("button", { name: "Remove picture" }).last().click();
  await expect(pick).toBeVisible();
  await expect(faces).toHaveCount(0);
  expect((await read()).avatar.color).toEqual("#784fbc");
  await page.getByLabel("Custom colour").fill("#1d2f89");
  await page.getByRole("button", { name: "Use colour" }).click();
  await expect.poll(async () => (await read()).avatar.color).toEqual("#1d2f89");
});

test("invalid images stay local, narrow screens work and an older editor cannot overwrite another owner", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Studio east");
  const { id } = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
  await page.setViewportSize({ width: 390, height: 844 });
  await page.emulateMedia({ colorScheme: "dark" });
  await app.open(page, "/agents/" + id + "?tab=details", ws);
  const file = page.locator('input[type=file][accept*="image/webp"]').first();
  await file.setInputFiles({
    name: "not.png",
    mimeType: "image/png",
    buffer: Buffer.from('<svg><image href="https://example.invalid/photo"/></svg>'),
  });
  await expect(page.getByText(/Choose a readable picture/)).toBeVisible();
  const dialog = page.getByRole("dialog", { name: "Crop picture" });
  for (const mime of ["image/jpeg", "image/webp"]) {
    await file.setInputFiles(await picture(page, mime));
    await expect(dialog).toBeVisible();
    if (mime === "image/jpeg") await dialog.getByRole("button", { name: "Cancel" }).click();
  }
  await expect(dialog).toBeInViewport();
  await page.screenshot({ path: info.outputPath("phone.png"), animations: "disabled" });
  expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  const revision = await app.call(
    "agents.set_portrait",
    { id, previous: "", rgba: "fabe55ff".repeat(96 * 96) },
    ws,
  );
  await expect(dialog.getByText(/This picture changed/)).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Save picture" })).toBeDisabled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(await app.call("agents.get", { id }, ws)).toMatchObject({ portrait: revision });
});

test("a paired member sees a portrait only in the workspace where it belongs and cannot edit it", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Shared studio");
  const other = await app.workspace("Other studio");
  const { id } = (await app.call("agents.create", { name: "Portrait agent" }, ws)) as { id: string };
  await app.call("agents.create", { name: "Portrait agent" }, other);
  await app.call("agents.set_portrait", { id, previous: "", rgba: "11ceeaff".repeat(96 * 96) }, ws);
  const { code } = (await app.call("devices.pair_start", {
    name: "Tablet",
    role: "member",
    workspaces: [ws, other],
  })) as { code: string };
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Tablet" }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  await page.addInitScript(([host, w]) => sessionStorage.setItem("chausar.window-workspace." + host, w), [
    new URL(app.url).host,
    ws,
  ] as const);
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/agents/" + id + "?tab=details");
  await expect(page.locator('main img[src^="data:image/png"]').first()).toBeVisible();
  await expect(
    page.getByRole("button", { name: /Replace picture|Remove picture|Choose picture|Reply colour/ }),
  ).toHaveCount(0);
  await page
    .getByRole("button", { name: /Shared studio/ })
    .first()
    .click();
  await page.getByText("Other studio", { exact: true }).first().click();
  await expect(page.getByRole("button", { name: /Workspace: Other studio/ })).toBeVisible();
  await page.getByRole("link", { name: "Agents", exact: true }).click();
  await expect(page.getByRole("link", { name: /Portrait agent/ })).toBeVisible();
  await expect(page.locator('main img[src^="data:image/png"]')).toHaveCount(0);
});
