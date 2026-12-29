import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import type { Agent, Conversation, File, Me, Message } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { pairMember } from "./pair-member";

const library = (page: Page) => page.getByRole("dialog", { name: "Server library" });
async function workspace(page: Page, name: string) {
  await library(page).getByRole("combobox", { name: "Workspace", exact: true }).click();
  await page.getByRole("option", { name, exact: true }).click();
}

test("browse one workspace or one agent without changing the window, recent list or grants", async ({
  app,
  page,
}) => {
  const north = await app.workspace("North pottery");
  const south = await app.workspace("South pottery");
  const agent = (await app.call("agents.create", { name: "Meera" }, south)) as Agent;
  const other = (await app.call("agents.create", { name: "Meera Rao" }, south)) as Agent;
  await app.call("files.write", { path: "Orders/price.txt", text: "Northern rate" }, north);
  await app.call("files.write", { path: "Orders/price.txt", text: "Southern rate" }, south);
  await app.call("files.write", { path: agent.dir + "/Clay/Invoice.txt", text: "Glaze sample" }, south);
  await app.call("files.write", { path: other.dir + "/Clay/Invoice.txt", text: "Different sample" }, south);
  await app.open(page, "/files", north);
  const dialog = library(page);
  const button = (name: string) => dialog.getByRole("button", { name, exact: true });
  await page.getByRole("button", { name: "Server library" }).click();
  await button("Orders").click();
  await button("price.txt").click();
  await expect(dialog).toContainText("Northern rate");
  await workspace(page, "South pottery");
  await expect(dialog).not.toContainText("Northern rate");
  await button("Orders").click();
  await button("price.txt").click();
  await expect(dialog).toContainText("Southern rate");
  await expect(dialog.getByRole("button", { name: /trash|link folder|edit|move to folder/i })).toHaveCount(0);
  await button("Agent files").click();
  await dialog.getByRole("combobox", { name: "Agent", exact: true }).click();
  await page
    .getByRole("option", { name: /^Meera\b/ })
    .filter({ hasNotText: "Rao" })
    .click();
  await expect(button("Clay")).toBeVisible();
  await dialog.getByRole("searchbox", { name: "Filter this folder" }).fill("Invoice");
  await button("Search subfolders too").click();
  await button(agent.dir + "/Clay/Invoice.txt").click();
  await expect(dialog).toContainText("Glaze sample");
  await expect(dialog).not.toContainText("Different sample");
  await expect(dialog).not.toContainText(other.dir!);
  await app.call("agents.update", { id: agent.id, hidden: true }, south);
  await expect(dialog).not.toContainText("Glaze sample");
  await expect(dialog).toContainText("This agent is no longer here");
  await button("Close").click();
  expect(new URL(page.url()).search).toBe("");
  await page.getByRole("button", { name: "Recent", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText(
    "Files and folders you open here will appear in this list.",
  );
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Orders", exact: true }).click();
  await page.getByRole("button", { name: "price.txt", exact: true }).click();
  await expect(page.getByText("Northern rate")).toBeVisible();
  expect(await app.call("files.linked", {}, south)).toEqual([]);
});

test("a paired member sees only their workspace and loses the open preview after a grant change", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Saffron desk");
  const other = await app.workspace("Hidden cardamom desk");
  const agent = (await app.call("agents.create", { name: "Kiran" }, ws)) as Agent;
  await app.call("files.write", { path: "spice.txt", text: "Sample batch" }, ws);
  await app.call("files.write", { path: "elsewhere.txt", text: "Different batch" }, other);
  const member = await pairMember(app, ws);
  const me = (await member.call("people.me", {}, ws)) as Me;
  await page.goto(app.url + "/#token=" + member.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/files");
  await page.getByRole("button", { name: "Server library" }).click();
  const dialog = library(page);
  await expect(dialog.getByRole("button", { name: "Agent files" })).toHaveCount(0);
  await dialog.getByRole("combobox", { name: "Workspace" }).click();
  await expect(page.getByRole("option")).toHaveCount(1);
  await page.getByRole("option", { name: "Saffron desk" }).click();
  await expect(dialog).not.toContainText("elsewhere.txt");
  await dialog.getByRole("button", { name: "spice.txt", exact: true }).click();
  await expect(dialog).toContainText("Sample batch");
  await app.call("devices.set_agents", {
    id: me.device_id,
    workspace_id: ws,
    agents: { [agent.id]: "view" },
  });
  await expect(page.getByText("Files are unavailable here.")).toBeVisible();
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText("Sample batch")).toHaveCount(0);
});

test("move a file after reviewing the destination and reject a changed source", async ({ app, page }) => {
  const ws = await app.workspace("Pattern desk");
  const file = (await app.call("files.write", { path: "Sketch.txt", text: "First proof" }, ws)) as File;
  await app.call("files.mkdir", { path: "Archive" }, ws);
  await app.open(page, "/files", ws);
  const move = async () => {
    await page.getByRole("button", { name: "Sketch.txt", exact: true }).hover();
    await page.getByRole("button", { name: "Move Sketch.txt to folder" }).click();
    const dialog = page.getByRole("dialog", { name: "Move to folder" });
    await expect(dialog.getByRole("button", { name: "Move here" })).toBeDisabled();
    await dialog.getByRole("button", { name: "Archive", exact: true }).click();
    await expect(dialog).toContainText("Archive/Sketch.txt");
    return dialog;
  };
  const first = await move();
  await app.call("files.write", { path: "Sketch.txt", text: "Second proof", expect_version: 1 }, ws);
  await first.getByRole("button", { name: "Move here" }).click();
  await expect(first).toContainText("The file or its access changed");
  await first.getByRole("button", { name: "Cancel" }).click();
  const next = await move();
  await next.getByRole("button", { name: "Move here" }).click();
  await expect(next).toBeHidden();
  await page.getByRole("button", { name: "Archive", exact: true }).click();
  await page.getByRole("button", { name: "Sketch.txt", exact: true }).click();
  await expect(page.getByText("Second proof")).toBeVisible();
  expect(await app.call("files.get", { id: file.id }, ws)).toMatchObject({
    path: "Archive/Sketch.txt",
    version: 2,
  });
});

test("trace recorded changes back to a reply, keeping reported paths separate from saved versions", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Label workshop");
  const chat = (await app.call("conversations.create", { title: "Review labels" }, ws)) as Conversation;
  const input = { conversation_id: chat.id };
  const when = "Prepare the green label";
  const path = "Proofs/Green.txt";
  app.ai.turns.push({
    when,
    steps: [
      () => ({
        tool: { name: "files.write", input: { path, text: "Original label", attach_to_reply: true } },
      }),
      () => ({ text: "The label is ready." }),
    ],
  });
  await app.call("messages.send", { ...input, text: when }, ws);
  const reply = async () =>
    ((await app.call("messages.list", input, ws)) as Message[]).find(
      (m) => m.state === "complete" && m.parts.some((p) => p.type === "file"),
    );
  await expect.poll(reply, { timeout: 14000 }).toBeTruthy();
  const answer = (await reply())!.id;
  // The local stand-in cannot emit a provider-specific path event.
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    db.prepare(
      "INSERT INTO message_parts(message_id,idx,item,body) SELECT ?,COALESCE(MAX(idx),-1)+1,NULL,? FROM message_parts WHERE message_id=?",
    ).run(
      answer,
      JSON.stringify({
        type: "tool",
        name: "files.changed",
        state: "done",
        call: "changed",
        title: "Changed files",
        output: ["Notes/Labels.md"],
      }),
      answer,
    );
  } finally {
    db.close();
  }
  await app.call("files.write", { path, text: "Later private edit", expect_version: 1 }, ws);
  await app.open(page, "/chat/" + chat.id, ws);
  const draft = page.locator("textarea[data-message]").last();
  await draft.fill("Keep this note");
  await page.getByRole("button", { name: "Files and results" }).click();
  const dialog = page.getByRole("dialog", { name: "Files and results" });
  await dialog.getByRole("button", { name: "Review file changes" }).click();
  await expect(dialog).toContainText("1 matching reply");
  await dialog.getByRole("combobox", { name: "File action" }).click();
  await page.getByRole("option", { name: "Saved files" }).click();
  await expect(dialog).not.toContainText("Notes/Labels.md");
  await dialog.getByRole("button", { name: "Preview", exact: true }).click();
  await expect(page.getByRole("dialog")).toContainText("Original label");
  await expect(page.getByRole("dialog")).not.toContainText("Later private edit");
  await page.keyboard.press("Escape");
  await dialog.getByRole("combobox", { name: "File action" }).click();
  await page.getByRole("option", { name: "Reported paths" }).click();
  const row = dialog.getByRole("listitem");
  await expect(row).toContainText("Notes/Labels.md");
  await expect(row.getByRole("button")).toHaveCount(1);
  await row.getByRole("button", { name: "Go to message" }).click();
  await expect(page).toHaveURL(new RegExp("message=" + answer));
  await expect(draft).toHaveValue("Keep this note");
});
