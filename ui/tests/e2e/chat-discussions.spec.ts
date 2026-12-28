import type { Conversation, Pairing } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

async function setup(app: Stage) {
  const ws = await app.workspace("Workshop team");
  const { id: first } = (await app.call("agents.create", { name: "Asha" }, ws)) as { id: string };
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as { id: string };
  const { id } = (await app.call(
    "conversations.create",
    { title: "Studio", agent_ids: [first, lead] },
    ws,
  )) as Conversation;
  return { ws, id, first, lead };
}

test("start empty, review a changed lead and return to a separate draft after archive", async ({
  app,
  page,
}) => {
  app.ai.asked = [];
  const { ws, id, lead } = await setup(app);
  await app.call("files.write", { path: "Plans/brief.txt", text: "File canary" }, ws);
  await app.open(page, "/chat/" + id, ws);
  const box = page.locator("[data-chat-main] textarea[data-message]");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const dialog = page.getByRole("dialog");
  await box.fill("Main draft canary");
  await button("Discussions").click();
  await button("Team chat settings").click();
  await dialog.getByLabel("Purpose").fill("Plan the workshop");
  await dialog.getByLabel("Active assignments at once").fill("0");
  await expect(button("Save")).toBeDisabled();
  await dialog.getByLabel("Active assignments at once").fill("2");
  await button("Plans").click();
  await button("Use this folder").click();
  await dialog.getByRole("checkbox", { name: "Mute alerts for finished replies" }).check();
  const image = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    const pen = canvas.getContext("2d")!;
    pen.fillRect(0, 0, 300, 150);
    return canvas.toDataURL().split(",")[1]!;
  });
  await dialog
    .getByLabel("Team picture")
    .setInputFiles({ name: "sample.png", mimeType: "image/png", buffer: Buffer.from(image, "base64") });
  await expect(button("Remove picture")).toBeVisible();
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog).toContainText("The channel default mutes finished reply alerts.");
  expect(await app.call("conversations.channel", { id }, ws)).toMatchObject({ active_limit: 2 });
  await dialog.getByLabel("Discussion name").fill("Invitations");
  await button("Start discussion").click();
  await expect(button("Back to Studio")).toBeVisible();
  await expect(button("Open folder Plans")).toBeVisible();
  await expect(box).toHaveValue("");
  const child = page.url().split("/chat/")[1]!;
  expect(child).not.toBe(id);
  await box.fill("Child draft");
  await button("Team and tasks").click();
  await expect(dialog.getByRole("checkbox", { name: "Asha" })).toBeDisabled();
  await app.call("conversations.update", { id, agent_ids: [lead] }, ws);
  await expect(dialog.getByRole("checkbox", { name: "Asha" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(button("Use current team")).toBeVisible();
  await box.press("Enter");
  await expect(box).toHaveValue("Child draft");
  await page.reload();
  await button("Use current team").click();
  await expect(box).toHaveAttribute("placeholder", /Chausar/);
  await box.press("Enter");
  await expect
    .poll(async () => await app.call("runs.list", { conversation_id: child }, ws))
    .toMatchObject([{ agent_id: lead }]);
  await expect.poll(() => JSON.stringify(app.ai.asked)).toContain("Child draft");
  expect(JSON.stringify(app.ai.asked)).not.toMatch(/Main draft canary|File canary/);
  await button("More for this conversation").click();
  await page.getByRole("menuitem", { name: /^Archive/ }).click();
  await expect(page.getByText("This conversation is archived.")).toBeVisible();
  await button("Back to Studio").click();
  await expect(box).toHaveValue("Main draft canary");
  await button("More for this conversation").click();
  await page.getByRole("menuitem", { name: "Archive", exact: true }).click();
  await button("Open it again").click();
  await expect(box).toHaveValue("Main draft canary");
  await button("Discussions").click();
  await dialog.getByRole("button", { name: "Invitations" }).click();
  await expect(page.getByText("This conversation is archived.")).toBeVisible();
  await button("Open it again").click();
  await expect(box).toHaveValue("");
  await button("Open folder Plans").click();
  await expect(page.getByText("brief.txt", { exact: true }).first()).toBeVisible();
});

test("a paired member loses an open discussion immediately when workspace access changes", async ({
  app,
  page,
}) => {
  const { ws, id } = await setup(app);
  const other = await app.workspace("Other team");
  const { code } = (await app.call("devices.pair_start", {
    role: "member",
    workspaces: [ws, other],
  })) as Pairing;
  const paired = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Mina" }),
  });
  const { ok } = (await paired.json()) as { ok: { token: string; device_id: string } };
  const member = caller(app.url, ok.token);
  const child = (await member(
    "conversations.discuss",
    { channel_id: id, title: "Private to workshop" },
    ws,
  )) as Conversation;
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.addInitScript(
    ([host, workspace]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
      sessionStorage.setItem("chausar.window-workspace." + host, workspace);
    },
    [new URL(app.url).host, ws] as const,
  );
  await page.goto(app.url + "/chat/" + child.id);
  await page.getByRole("button", { name: "Discussions", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("Studio");
  await expect(page.getByRole("button", { name: "Team chat settings" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByRole("radio", { name: "Team post" }).click();
  await page.getByLabel("Write a team post").fill("A workshop-only message");
  await page.getByRole("button", { name: "Post to team" }).click();
  const post = page.getByRole("article").filter({ hasText: "A workshop-only message" });
  await expect(post).toBeVisible();
  await expect(page.getByRole("button", { name: "Back to Studio" })).toBeVisible();
  await app.call("devices.set_workspaces", { id: ok.device_id, workspaces: [other] });
  await expect(post).toHaveCount(0, { timeout: 15000 });
  await expect(page.getByRole("button", { name: "Back to Studio" })).toHaveCount(0);
  await expect(member("messages.send", { conversation_id: child.id, text: "Reply" }, ws)).rejects.toThrow();
  expect(await app.call("runs.list", {}, ws)).toHaveLength(0);
});

test("Hindi discussion navigation fits a narrow phone", async ({ app, page }) => {
  const { ws, id } = await setup(app);
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/chat/" + id, ws);
  await page.getByRole("button", { name: "चर्चाएँ" }).click();
  await page.getByLabel("चर्चा का नाम").fill("शुक्रवार की बैठक");
  await page.getByRole("button", { name: "चर्चा शुरू करें" }).click();
  await expect(page.getByRole("button", { name: "Studio पर लौटें" })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  await page.getByRole("button", { name: "चर्चाएँ" }).click();
  await expect(page.getByRole("dialog")).toContainText("शुक्रवार की बैठक");
  expect(await page.getByRole("dialog").evaluate((e) => e.scrollWidth <= e.clientWidth)).toBeTruthy();
});

test("Hindi team limits and deliberate handoffs work from a discussion", async ({ app, page }) => {
  const { ws, id, first, lead } = await setup(app);
  const child = (await app.call(
    "conversations.discuss",
    { channel_id: id, title: "निमंत्रण" },
    ws,
  )) as Conversation;
  const prompt = "Check badges for the workshop";
  app.ai.turns = [{ when: prompt, steps: [() => ({ text: "@Chausar Please check the badges." })] }];
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await app.open(page, "/chat/" + child.id, ws);
  await page.getByRole("button", { name: "चर्चाएँ" }).click();
  await page.getByRole("button", { name: "टीम की बातचीत की सेटिंग" }).click();
  const settings = page.getByRole("dialog");
  await settings.getByLabel("एक साथ चलने वाले काम").fill("2");
  await settings.getByLabel("हर अनुरोध पर अपने आप काम सौंपने की सीमा").fill("0");
  expect(await settings.evaluate((e) => e.scrollWidth <= e.clientWidth)).toBeTruthy();
  await settings.getByRole("button", { name: "सहेजें", exact: true }).click();
  await expect(settings).toContainText("Studio");
  await page.keyboard.press("Escape");
  const room = { conversation_id: child.id };
  await app.call("messages.send", { ...room, text: prompt }, ws);
  const held = page.getByText("अनुरोध की सीमा पर अपने आप काम सौंपना रुका है।", { exact: false });
  await expect(held).toBeVisible();
  await expect(held).toContainText("Chausar");
  expect(await app.call("runs.list", room, ws)).toMatchObject([{ agent_id: first }]);

  const saved = await app.call("conversations.channel", { id }, ws);
  expect(saved).toMatchObject({ active_limit: 2, handoff_limit: 0 });
  await app.call(
    "conversations.set_channel",
    { ...(saved as Record<string, unknown>), handoff_limit: 4 },
    ws,
  );
  await page.reload();
  await expect(held).toBeVisible();
  expect(await app.call("runs.list", room, ws)).toHaveLength(1);
  await page.getByRole("button", { name: "काम आगे सौंपें", exact: true }).click();
  await expect(held).toHaveCount(0);
  await expect.poll(() => app.call("runs.list", { ...room, agent_id: lead }, ws)).toHaveLength(1);
});

test("a reply to a removed agent cannot silently reach the new lead", async ({ app, page }) => {
  const { ws, id, lead } = await setup(app);
  const child = (await app.call(
    "conversations.discuss",
    { channel_id: id, title: "Supplies" },
    ws,
  )) as Conversation;
  const room = { conversation_id: child.id };
  await app.call("messages.send", { ...room, text: "What do we need?" }, ws);
  await app.open(page, "/chat/" + child.id, ws);
  const original = page.getByRole("article", { name: "Asha said" });
  await original.hover();
  await original.getByRole("button", { name: "Reply to this" }).click();
  const box = page.locator("[data-chat-main] textarea[data-message]");
  await box.fill("Order the supplies");
  await app.call("conversations.update", { id, agent_ids: [lead] }, ws);
  await page.getByRole("button", { name: "Use current team" }).click();
  await page.reload();
  await expect(page.getByText(/Original message unavailable/)).toBeVisible();
  await box.press("Enter");
  await expect(box).toHaveValue("Order the supplies");
  expect(await app.call("runs.list", room, ws)).toHaveLength(1);
  await page.getByRole("button", { name: "Do not reply to this" }).click();
  await box.press("Enter");
  await expect
    .poll(() => app.call("runs.list", room, ws))
    .toContainEqual(expect.objectContaining({ agent_id: lead }));
});
