import { expect, test } from "./fixtures";
import type { Conversation, QueuedMessage } from "../../src/contracts";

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
    await app.call("messages.queue_cancel", { id: (await rows())[0]!.id }, ws);
    await expect(other.getByLabel("Unsaved words")).toHaveValue("Review the Tuesday figures");
    await other.getByRole("button", { name: "Dismiss" }).click();
    await expect(other).toHaveCount(0);
    expect(await rows()).toHaveLength(0);
  } finally {
    await second.close();
  }
});
