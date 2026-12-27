import { expect, test } from "./fixtures";

test("connect in chat without posting the draft or installing an app", async ({ app, page }, info) => {
  const ws = await app.workspace("Cedar");
  const { id } = (await app.call("conversations.create", { title: "Campaign" }, ws)) as { id: string };
  await app.open(page, "/chat/" + id, ws);
  const box = page.getByRole("textbox", { name: "Message Chausar" }).first();
  const open = page.getByRole("button", { name: "Connect an app", exact: true });
  await box.fill("Connect my Atria account");
  await open.click();
  const chooser = page.getByRole("dialog", { name: "Connect an app" });
  await expect(chooser.getByLabel("Find an app")).toHaveValue("Atria");
  await chooser.getByRole("button", { name: "Browse MCP servers" }).click();
  await page.getByRole("button", { name: "Set up Atria", exact: true }).click();
  await expect(page.getByLabel("Address", { exact: true })).toHaveValue("https://api.tryatria.com/mcp");
  await page.getByRole("button", { name: "Not now" }).click();
  await expect(box).toHaveValue("Connect my Atria account");
  expect(await app.call("mcp.list", {}, ws)).toEqual([]);
  await box.fill("Connect my Gmail");
  await open.click();
  await expect(chooser.getByText("Gmail", { exact: true })).toBeVisible();
  await page.screenshot({ path: info.outputPath("connect-in-chat.png") });
  await chooser.getByText("Gmail", { exact: true }).click();
  await expect(page.getByText("What agents may do with it", { exact: true })).toBeVisible();
  await expect(box).toHaveValue("Connect my Gmail");
});

test("an explicit request to connect an app offers a direct action under the message", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Ferns");
  const { id } = (await app.call("conversations.create", { title: "Connect" }, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: id, text: "Please connect my Google Calendar." }, ws);
  await app.open(page, "/chat/" + id, ws);
  await page
    .getByRole("article", { name: "You said" })
    .getByRole("button", { name: "Connect an app" })
    .click();
  const chooser = page.getByRole("dialog", { name: "Connect an app" });
  await expect(chooser.getByLabel("Find an app")).toHaveValue("Google Calendar");
  await expect(chooser.getByText("Google Calendar", { exact: true })).toBeVisible();
});
