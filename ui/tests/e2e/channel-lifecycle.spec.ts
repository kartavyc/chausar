import type { Agent, ChannelSettings, Conversation, Pairing } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { png } from "./pictures";
import { caller } from "./seed";

test("a team chat keeps its settings and each reader's alerts through archive and restore", async ({
  app,
  page,
  browser,
}) => {
  const ws = await app.workspace("Paper studio");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  const assistant = (await app.call("agents.create", { name: "Nila", role: "Review layouts" }, ws)) as Agent;
  const { code } = (await app.call("devices.pair_start", { role: "member", workspaces: [ws] })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Studio member" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string } };
  const member = caller(app.url, ok.token);
  expect(await member("people.me", {}, ws)).toMatchObject({ role: "member" });

  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "New team chat", exact: true }).click();
  const create = page.getByRole("dialog", { name: "New team chat", exact: true });
  await create.getByLabel("Chat name").fill("Paper planning");
  await create.getByRole("checkbox", { name: lead.name, exact: true }).check();
  await create.getByRole("checkbox", { name: assistant.name, exact: true }).check();
  await create.getByRole("button", { name: "Create team chat", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Paper planning", exact: true })).toBeVisible();
  const [channel] = (await app.call("conversations.list", {}, ws)) as Conversation[];
  const id = channel!.id;
  const chat = () => app.call("conversations.get", { id }, ws) as Promise<Conversation>;
  const settings = () => app.call("conversations.channel", { id }, ws) as Promise<ChannelSettings>;
  expect(await chat()).toMatchObject({ kind: "group", agent_ids: [lead.id, assistant.id] });

  const dialog = page.getByRole("dialog", { name: "Team chat settings", exact: true });
  const openSettings = async () => {
    await page.getByRole("button", { name: "Discussions", exact: true }).click();
    await page.getByRole("button", { name: "Team chat settings", exact: true }).click();
  };
  await openSettings();
  await dialog.getByLabel("Purpose").fill("Plan paper workshops");
  await dialog
    .getByLabel("Team picture")
    .setInputFiles({ name: "paper.png", mimeType: "image/png", buffer: Buffer.from(png(96, 96), "base64") });
  await expect(dialog.getByRole("button", { name: "Remove picture", exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const picture = (await settings()).picture;
  expect(picture).toHaveLength(96 * 96 * 4 * 2);
  await page.keyboard.press("Escape");
  await openSettings();
  await expect(dialog.getByLabel("Purpose")).toHaveValue("Plan paper workshops");
  await dialog.getByLabel("Purpose").fill("Plan the next paper workshop");
  await dialog.getByRole("button", { name: "Save", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await page.keyboard.press("Escape");

  const other = await browser.newContext();
  try {
    const memberPage = await other.newPage();
    await memberPage.addInitScript(
      ([host, workspace]) => {
        localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: workspace }));
        sessionStorage.setItem("chausar.window-workspace." + host, workspace);
      },
      [new URL(app.url).host, ws] as const,
    );
    await memberPage.goto(app.url + "/#token=" + ok.token);
    await expect(memberPage.locator("main").first()).toBeVisible();
    await memberPage.goto(app.url + "/chat/" + id);
    await expect(memberPage.getByRole("heading", { name: "Paper planning", exact: true })).toBeVisible();
    const ownerAlerts = await app.call("conversations.channel_alerts", { id }, ws);
    await memberPage.getByRole("button", { name: "Channel alerts", exact: true }).click();
    const alerts = memberPage.getByRole("dialog", { name: "Channel alerts", exact: true });
    await alerts.getByRole("radio", { name: "Mute my finished reply alerts" }).check();
    await alerts.getByRole("button", { name: "Save", exact: true }).click();
    await expect(alerts).toHaveCount(0);
    expect(await member("conversations.channel_alerts", { id }, ws)).toMatchObject({ mode: "quiet" });
    expect(await app.call("conversations.channel_alerts", { id }, ws)).toEqual(ownerAlerts);

    await page.getByRole("button", { name: "More for this conversation" }).click();
    await page.getByRole("menuitem", { name: "Archive", exact: true }).click();
    await expect(page.getByText("This conversation is archived.")).toBeVisible();
    expect(await chat()).toMatchObject({ state: "archived", agent_ids: [lead.id, assistant.id] });
    await page.getByRole("button", { name: "Open it again", exact: true }).click();
    await expect(page.getByText("This conversation is archived.")).toHaveCount(0);
    await page.reload();
    await openSettings();
    await expect(dialog.getByLabel("Purpose")).toHaveValue("Plan the next paper workshop");
    await expect(dialog.locator("img[src^='data:image/png']")).toBeVisible();
    expect(await settings()).toMatchObject({ purpose: "Plan the next paper workshop", picture });
    expect(await chat()).toMatchObject({ state: "open", agent_ids: [lead.id, assistant.id] });
    expect(await app.call("conversations.channel_alerts", { id }, ws)).toEqual(ownerAlerts);
    expect(await member("conversations.channel_alerts", { id }, ws)).toMatchObject({ mode: "quiet" });
    await memberPage.reload();
    await memberPage.getByRole("button", { name: "Channel alerts", exact: true }).click();
    await expect(alerts.getByRole("radio", { name: "Mute my finished reply alerts" })).toBeChecked();
  } finally {
    await other.close();
  }
});
