import { expect, test } from "./fixtures";
import { caller } from "./seed";
import type { Conversation, MessageSent, Pairing, QueuedMessage } from "../../src/contracts";

test("a second window keeps its edit without overwriting or releasing newer wording", async ({
  page,
  app,
  browser,
}, info) => {
  const ws = await app.workspace("Copy desk");
  const { id } = (await app.call("conversations.create", { title: "Two windows" }, ws)) as Conversation;
  await app.call("conversations.pause", { id }, ws);
  const chat = { conversation_id: id };
  await app.call("messages.send", { ...chat, text: "Draft an update" }, ws);
  const rows = async () => (await app.call("messages.queue", chat, ws)) as QueuedMessage[];
  const second = await browser.newPage();
  try {
    await app.open(page, "/chat/" + id, ws);
    const first = page.getByRole("region", { name: "Waiting in line" });
    const other = second.getByRole("region", { name: "Waiting in line" });
    await first.getByRole("button", { name: "Change" }).click();
    await first.getByRole("textbox").fill("Include the client summary");
    await app.open(second, "/chat/" + id, ws);
    const remove = other.getByRole("button", { name: "Take it back" });
    await expect(remove).toBeDisabled();
    await expect(remove).toHaveAccessibleDescription(/can’t remove this message.*another device/);
    await expect(other.getByRole("status")).toBeVisible();
    await other.getByRole("button", { name: "Continue editing" }).click();
    await other.getByRole("textbox").fill("Use the shorter note");
    await first.getByRole("button", { name: "Save" }).click();
    await expect(other.getByRole("status")).toContainText("This message changed elsewhere");
    await expect(other.getByRole("textbox")).toHaveValue("Use the shorter note");
    await expect(other.getByRole("button", { name: "Save" })).toHaveCount(0);
    await expect(other.getByRole("status")).toContainText("Include the client summary");
    const copied: string[] = [];
    await second.exposeFunction("rememberEdit", (value: string) => copied.push(value));
    await second.evaluate(() =>
      Object.defineProperty(navigator, "clipboard", {
        value: {
          writeText: (window as unknown as { rememberEdit: (value: string) => Promise<void> }).rememberEdit,
        },
      }),
    );
    await second.screenshot({ path: info.outputPath("conflict.png"), animations: "disabled" });
    await other.getByRole("button", { name: "Copy my edit" }).click();
    await expect.poll(() => copied).toEqual(["Use the shorter note"]);
    await other.getByRole("button", { name: "Discard my edit" }).click();
    await expect(other.getByText("Include the client summary")).toBeVisible();
    expect(await rows()).toMatchObject([{ state: "waiting", text: "Include the client summary" }]);
    await other.getByRole("button", { name: "Change" }).click();
    await other.getByRole("textbox").fill("Review the Tuesday figures");
    const takeBack = first.getByRole("button", { name: "Take it back" });
    await expect(takeBack).toBeDisabled();
    await expect(app.call("messages.queue_cancel", { id: (await rows())[0]!.id }, ws)).rejects.toThrow(
      "This message is being edited",
    );
    await expect(other.getByRole("textbox")).toHaveValue("Review the Tuesday figures");
    await first.getByRole("button", { name: "Continue editing" }).click();
    await first.getByRole("textbox").fill("Review the Wednesday figures");
    await first.getByRole("button", { name: "Save" }).click();
    await expect(other.getByRole("status")).toContainText("Review the Wednesday figures");
    await takeBack.click();
    await expect(other.getByLabel("Unsaved words")).toHaveValue("Review the Tuesday figures");
    await other.getByRole("button", { name: "Dismiss" }).click();
    await expect(other).toHaveCount(0);
    expect(await rows()).toHaveLength(0);
  } finally {
    await second.close();
  }
});

test("the owner sees why a paired member’s queue edit cannot be removed in Hindi", async ({ app, page }) => {
  const ws = await app.workspace("Print shop");
  const { id } = (await app.call("conversations.create", { title: "Proofs" }, ws)) as Conversation;
  await app.call("conversations.pause", { id }, ws);
  const { code } = (await app.call("devices.pair_start", {
    name: "Proofreader",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  const member = caller(app.url, ok.token);
  const chat = { conversation_id: id };
  const text = "पहला मसौदा";
  const sent = (await member("messages.send", { ...chat, text }, ws)) as MessageSent;
  const before = { id: sent.message_id, seen: { state: "waiting", text } };
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/chat/" + id, ws);
  const queue = page.getByRole("region", { name: "कतार में" });
  const remove = queue.getByRole("button", { name: "कतार से हटाएँ" });
  await expect(remove).toBeEnabled();
  await member("messages.queue_hold", before, ws);
  await expect(remove).toBeDisabled();
  await expect(queue.getByRole("status")).toContainText("किसी दूसरे डिवाइस");
  await expect(queue.getByRole("button", { name: "बदलाव जारी रखें" })).toHaveCount(0);
  await expect(app.call("messages.queue_cancel", before, ws)).rejects.toThrow("This message is being edited");
  await member(
    "messages.queue_edit",
    { id: sent.message_id, seen: { state: "held", text }, text: "दूसरा मसौदा" },
    ws,
  );
  await expect(queue.getByText("दूसरा मसौदा")).toBeVisible();
  await expect(remove).toBeEnabled();
  await remove.click();
  await expect(queue).toHaveCount(0);
  expect(await member("messages.queue", chat, ws)).toEqual([]);
});
