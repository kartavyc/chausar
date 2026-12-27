import { expect, test } from "./fixtures";
import { caller } from "./seed";

test("the sender can keep a photo visible while leaving only that photo out of later requests", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Fabric samples");
  const chat = (await app.call("conversations.create", {}, ws)) as { id: string };
  const { plum, mint } = await page.evaluate(() => {
    const swatch = (color: string) => {
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 32;
      const g = canvas.getContext("2d")!;
      g.fillStyle = color;
      g.fillRect(0, 0, 32, 32);
      return canvas.toDataURL();
    };
    return { plum: swatch("plum"), mint: swatch("mintcream") };
  });
  const save = async (path: string, image: string) => {
    const file = (await app.call("files.write", { path, base64: image.split(",")[1] }, ws)) as { id: string };
    return file.id;
  };
  const files = [await save("plum.png", plum), await save("mint.png", mint)];
  app.ai.asked = [];
  const sent = (await app.call(
    "messages.send",
    { conversation_id: chat.id, text: "Compare swatches", files },
    ws,
  )) as { message_id: string };
  await app.open(page, `/chat/${chat.id}`, ws);
  const message = page.getByRole("article", { name: "You said" });
  const action = message.getByRole("button", { name: "Exclude from future AI replies · plum.png" });
  const other = message.getByRole("button", { name: "Exclude from future AI replies · mint.png" });
  const status = message.getByRole("status").filter({ hasText: "Excluded from future AI replies" });
  await expect(action).toBeVisible();
  await expect(other).toBeVisible();
  await expect.poll(() => JSON.stringify(app.ai.asked)).toContain(plum);
  expect(JSON.stringify(app.ai.asked)).toContain(mint);
  await action.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Exclude plum.png from future AI replies?" });
  await expect(dialog).toContainText("This cannot undo what the AI already received.");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(status).toHaveCount(0);
  await action.press("Enter");
  await dialog.getByRole("button", { name: "Exclude image" }).press("Enter");
  await expect(status).toBeVisible();
  await expect(action).toHaveCount(0);
  await expect(other).toBeVisible();
  await page.reload();
  await expect(status).toBeVisible();
  await message.getByRole("button", { name: "Open plum.png" }).click();
  await expect(page.getByRole("dialog", { name: "plum.png" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(message.getByRole("button", { name: "Open mint.png" })).toBeVisible();
  app.ai.asked = [];
  await app.call("messages.edit", { id: sent.message_id, text: "Compare again", rerun: true }, ws);
  await expect.poll(() => JSON.stringify(app.ai.asked)).toContain(mint);
  const request = JSON.stringify(app.ai.asked);
  expect(request).not.toContain(plum);
  expect(request).not.toContain("plum.png");
  await expect(status).toBeVisible();
});

test("with photo previews off, a member controls their own image and other readers see its status", async ({
  page,
  app,
  browser,
}) => {
  const ws = await app.workspace("Pattern room");
  const { id } = (await app.call("conversations.create", { kind: "group" }, ws)) as { id: string };
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as {
    code: string;
  };
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Mina" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string } };
  const member = caller(app.url, ok.token);
  const file = (await app.call(
    "files.write",
    {
      path: "border.png",
      base64: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=",
    },
    ws,
  )) as { id: string };
  await member("messages.send", { conversation_id: id, text: "Check this border", files: [file.id] }, ws);
  await app.open(page, `/chat/${id}`, ws);
  const reader = page.getByRole("article").filter({ hasText: "Check this border" }).first();
  await expect(reader.getByRole("button", { name: "Open border.png" })).toBeVisible();
  await expect(reader.getByRole("button", { name: /Exclude/ })).toHaveCount(0);
  const author = await browser.newPage({ viewport: { width: 390, height: 844 } });
  try {
    await author.addInitScript(() =>
      localStorage.setItem("chausar.display-privacy", JSON.stringify({ pictures: false, excerpts: true })),
    );
    await author.goto(app.url + "/#token=" + ok.token);
    await expect(author.locator("main").first()).toBeVisible();
    await author.goto(app.url + "/chat/" + id);
    await expect(author.getByRole("article", { name: "You said" })).toContainText("border.png");
    await author.getByRole("button", { name: "Exclude from future AI replies · border.png" }).click();
    await author.getByRole("button", { name: "Exclude image", exact: true }).click();
    await expect(reader).toContainText("Excluded from future AI replies");
    await expect(reader.getByRole("button", { name: "Open border.png" })).toBeVisible();
  } finally {
    await author.close();
  }
});
