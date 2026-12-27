import { readFile } from "node:fs/promises";
import type { Page } from "@playwright/test";
import type { Conversation, File, Message, MessageSend, QueuedMessage } from "../../src/contracts";
import { expect, test } from "./fixtures";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const attach = async (page: Page, name: string) => {
  await page.getByRole("button", { name: "Tools", exact: true }).click();
  await page.getByRole("menuitem", { name: "Browse workspace", exact: true }).click();
  await page
    .getByRole("dialog")
    .getByRole("button", { name: new RegExp(name) })
    .click();
  await button(page, "Attach this version").click();
};

test("a file replaced between the last check and Send keeps the draft until reviewed", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("New receipt");
  const path = "Brief.txt";
  const { id, version, sha256 } = (await app.call("files.write", { path, text: "Old brief" }, ws)) as File;
  let release: (() => void) | undefined;
  let outgoing: MessageSend | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw)) as { op?: string; input?: MessageSend };
      if (frame.op === "messages.send" && !release) {
        outgoing = frame.input;
        release = () => server.send(raw);
      } else server.send(raw);
    });
  });
  await app.open(page, "/chat/new", ws);
  const box = page.getByRole("textbox", { name: /Message/ }).last();
  await box.fill("Read this exact brief");
  await attach(page, path);
  await button(page, "Send").click();
  await expect.poll(() => outgoing?.expect_files).toEqual([{ id, version, sha256 }]);
  expect(outgoing?.files).toEqual([id]);
  await app.call("files.write", { path, text: "New brief", expect_version: 1 }, ws);
  release!();
  await expect(page.getByText(/An attachment changed/).first()).toBeVisible();
  await expect(box).toHaveValue("Read this exact brief");
  await expect(button(page, "Remove Brief.txt")).toBeVisible();
  await expect(
    app.call("messages.list", { conversation_id: outgoing!.conversation_id }, ws),
  ).resolves.toEqual([]);
  await attach(page, path);
  await box.press("Enter");
  await expect(page.getByRole("article", { name: "You said" })).toContainText("Version 2");
  expect(await app.call("conversations.list", {}, ws)).toHaveLength(1);
});

test("an uploaded file keeps its revision in the queue, transcript and download", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Queue receipt");
  const { id } = (await app.call("conversations.create", { title: "Orders" }, ws)) as Conversation;
  const input = { conversation_id: id };
  await app.call("conversations.pause", { id }, ws);
  await app.open(page, "/chat/" + id, ws);
  const chooser = page.waitForEvent("filechooser");
  await button(page, "Attach files").click();
  const original = "item,count\nLemon,9\n";
  await (await chooser).setFiles({ name: "orders.csv", mimeType: "text/csv", buffer: Buffer.from(original) });
  await page
    .getByRole("textbox", { name: /Message/ })
    .last()
    .fill("Which item?");
  await button(page, "Send").click();
  await expect(page.getByRole("region", { name: "Waiting in line" })).toContainText("Which item?");
  const rows = (await app.call("messages.queue", input, ws)) as QueuedMessage[];
  const path = "Attachments/orders.csv";
  const file = (await app.call("files.get", { path }, ws)) as File;
  expect(rows[0]!.files[0]).toMatchObject({
    type: "file",
    file_id: file.id,
    version: 1,
    sha256: file.sha256,
  });
  await app.call("files.write", { path, text: "item,count\nOrange,4\n", expect_version: 1 }, ws);
  await app.call("conversations.resume", { id }, ws);
  const mine = page.getByRole("article", { name: "You said" });
  await expect(mine).toContainText("Version 1");
  const history = (await app.call("messages.list", input, ws)) as Message[];
  expect(history.find((r) => r.sender.kind === "owner")?.parts[1]).toEqual(rows[0]!.files[0]);
  await page.reload();
  await mine.getByRole("button", { name: /orders.csv/ }).click();
  const preview = page.getByRole("dialog", { name: "orders.csv" });
  await expect(preview).toContainText("Sent version 1");
  await expect(preview).toContainText("Lemon");
  await expect(preview).not.toContainText("Orange");
  await expect(preview).not.toContainText("Only the start is shown.");
  await page.screenshot({ path: info.outputPath("sent-version.png") });
  const download = page.waitForEvent("download");
  await button(page, "Download this version").click();
  expect(await readFile(await (await download).path(), "utf8")).toEqual(original);
  await button(page, "Open latest in Files").click();
  await expect(page.getByText("Orange", { exact: true }).first()).toBeVisible();
  await app.call("files.remove", { path }, ws);
  await page.reload();
  await mine.getByRole("button", { name: /orders.csv/ }).click();
  await expect(preview.getByRole("alert")).toContainText("This version is unavailable.");
  await expect(button(page, "Download this version")).toHaveCount(0);
  await expect(preview).not.toContainText("Lemon");
});
