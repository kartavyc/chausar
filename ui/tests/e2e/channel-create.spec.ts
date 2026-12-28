import type { Agent, ChannelSettings, Conversation } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { png } from "./pictures";

const workshopPicture = () => ({
  name: "workshop.png",
  mimeType: "image/png",
  buffer: Buffer.from(png(128, 96), "base64"),
});

test("creates a team chat with its purpose and picture already set", async ({ app, page }) => {
  const ws = await app.workspace("Paper studio");
  const { id: lead } = (await app.call("agents.lead", {}, ws)) as Agent;
  const reviewer = (await app.call(
    "agents.create",
    { name: "Nila", role: "Review print layouts" },
    ws,
  )) as Agent;
  const title = "Paper workshop";
  const purpose = "Plan the print workshop";
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "New team chat", exact: true }).click();
  const create = page.getByRole("dialog", { name: "New team chat", exact: true });
  await create.getByLabel("Chat name").fill(title);
  await create.getByLabel("Purpose (optional)").fill(` ${purpose} `);
  await create.getByRole("checkbox", { name: reviewer.name, exact: true }).check();
  await create.getByLabel("Team picture (optional)").setInputFiles(workshopPicture());
  const preview = create.locator("img[src^='data:image/png']");
  await expect(preview).toHaveJSProperty("naturalWidth", 96);
  const source = await preview.getAttribute("src");
  await create.getByRole("button", { name: "Create team chat", exact: true }).click();
  await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
  const [channel] = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(channel).toMatchObject({ title, kind: "group", agent_ids: [lead, reviewer.id] });
  const read = () => app.call("conversations.channel", { id: channel!.id }, ws) as Promise<ChannelSettings>;
  const settings = await read();
  expect(settings).toMatchObject({ purpose, folder: "", quiet: false });
  expect(settings.picture).toHaveLength(96 * 96 * 4 * 2);
  expect(settings.picture).toMatch(/^[a-f0-9]+$/);

  await page.reload();
  await page.getByRole("button", { name: "Discussions", exact: true }).click();
  await page.getByRole("button", { name: "Team chat settings", exact: true }).click();
  const editor = page.getByRole("dialog", { name: "Team chat settings", exact: true });
  await expect(editor.getByLabel("Purpose")).toHaveValue(purpose);
  await expect(editor.locator("img[src^='data:image/png']")).toHaveAttribute("src", source!);
});

test("a Hindi creation form can recover from an invalid picture and leave the details empty", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Printing studio");
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 360, height: 740 });
  await app.open(page, "/chat/new", ws);
  await page.getByRole("button", { name: "टीम की नई बातचीत", exact: true }).click();
  const create = page.getByRole("dialog", { name: "टीम की नई बातचीत", exact: true });
  const title = "छपाई की योजना";
  await create.getByLabel("बातचीत का नाम").fill(title);
  await expect(create.getByLabel("उद्देश्य (ज़रूरी नहीं)")).toHaveAttribute("maxlength", "280");
  const input = create.getByLabel("टीम की तस्वीर (ज़रूरी नहीं)");
  const submit = create.getByRole("button", { name: "टीम की बातचीत शुरू करें", exact: true });
  await expect(submit).toBeEnabled();
  await input.setInputFiles({ name: "unreadable.png", mimeType: "image/png", buffer: Buffer.from("broken") });
  await expect(create.getByRole("alert")).toContainText("8,192");
  await expect(submit).toBeDisabled();
  const remove = create.getByRole("button", { name: "तस्वीर हटाएँ", exact: true });
  await remove.click();
  await expect(create.getByRole("alert")).toHaveCount(0);
  await expect(submit).toBeEnabled();
  await input.setInputFiles(workshopPicture());
  const preview = create.locator("img[src^='data:image/png']");
  await expect(preview).toBeVisible();
  await remove.click();
  await expect(preview).toHaveCount(0);
  await submit.click();

  await expect(page.getByRole("heading", { name: title, exact: true })).toBeVisible();
  const [channel] = (await app.call("conversations.list", {}, ws)) as Conversation[];
  expect(await app.call("conversations.channel", { id: channel!.id }, ws)).toMatchObject({
    purpose: "",
    picture: null,
  });
});
