import { expect, test, type Stage } from "./fixtures";
import type { Conversation, Message } from "../../src/contracts";

const when = "Write the customer follow-up checklist";
const name = "Checklist.txt";
const path = "Delivery/" + name;
const phrase = "Ask which two time slots work.";
const done = "The checklist is ready for your review.";
const write =
  (text: string, file = path, include = true) =>
  () => ({
    tool: { name: "files.write", input: { path: file, text, attach_to_reply: include } },
  });
async function mailbox(app: Stage, ws: string) {
  const c = (await app.call("conversations.create", { title: "Follow-up checklist" }, ws)) as Conversation;
  const id = c.id;
  const messages = async () => (await app.call("messages.list", { conversation_id: id }, ws)) as Message[];
  const send = (text: string) => app.call("messages.send", { conversation_id: id, text }, ws);
  return { messages, send, id };
}

test("only the successful final answer carries the deliverable and keeps its revision", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Delivery desk");
  const { messages, send, id } = await mailbox(app, ws);
  app.ai.turns.push({
    when,
    steps: [
      write("First version"),
      write("A working note", "scratch.txt", false),
      write(phrase),
      () => ({ text: done }),
    ],
  });
  await send(when);
  await app.open(page, "/chat/" + id, ws);
  await expect(page.getByText(done, { exact: false }).first()).toBeVisible({ timeout: 14000 });
  const file = page.getByRole("button", { name: /Checklist\.txt.*Version 2/ });
  await expect(file).toHaveCount(1);
  const all = await messages();
  const delivered = all.flatMap((m) => m.parts.filter((p) => p.type === "file"));
  expect(delivered).toMatchObject([{ name, version: 2, sha256: expect.stringMatching(/^[a-f0-9]{64}$/) }]);
  expect(all.find((m) => m.parts.some((p) => p.type === "text" && p.text === done))?.parts).toContainEqual(
    delivered[0],
  );
  await page.screenshot({ path: info.outputPath("handover.png") });
  await page.getByRole("button", { name: "Files and results" }).click();
  const picker = page.getByRole("dialog", { name: "Files and results" });
  const rows = picker.getByRole("listitem");
  await expect(rows).toHaveCount(3);
  await expect(picker).toContainText("Saved and attached · Version 2");
  await expect(picker).toContainText("scratch.txt");
  const search = picker.getByPlaceholder("Search names, columns or senders");
  await search.fill("Delivery/");
  await expect(rows).toHaveCount(2);
  const history = rows
    .filter({ hasText: "Version 2" })
    .getByRole("button", { name: "History of Checklist.txt" });
  await history.click();
  await expect(picker).toContainText("File history in this chat");
  await expect(rows).toHaveCount(2);
  await expect(rows.first()).toContainText("Saved and attached · Version 2");
  await page.screenshot({ path: info.outputPath("history.png") });
  await rows.filter({ hasText: "Saved version 1" }).getByRole("button", { name: "Preview" }).click();
  const prior = page.getByRole("dialog", { name });
  await expect(prior).toContainText("Saved version 1");
  await expect(prior).toContainText("First version");
  await page.keyboard.press("Escape");
  await expect(prior).toBeHidden();
  await picker.getByRole("button", { name: "Back to results" }).click();
  await expect(history).toBeFocused();
  await expect(search).toHaveValue("Delivery/");
  // The refocused History icon can have a tooltip, which gets Escape first.
  await page.keyboard.press("Tab");
  await expect(rows.filter({ hasText: "Version 2" }).getByRole("button", { name: "Preview" })).toBeFocused();
  await expect(page.getByRole("tooltip")).toBeHidden();
  await page.keyboard.press("Escape");
  await expect(picker).toBeHidden();
  await app.call("files.write", { path, text: "Changed by the owner", expect_version: 2 }, ws);
  await page.reload();
  await file.click();
  const review = page.getByRole("dialog", { name });
  await expect(review).toContainText(phrase);
  await expect(review).not.toContainText("Changed by the owner");
  await expect(review.getByRole("button", { name: "Download this version" })).toBeVisible();
  await page.screenshot({ path: info.outputPath("original.png") });
  app.ai.asked = [];
  await send("What is the next step?");
  await expect.poll(() => app.ai.asked?.length ?? 0).toBeGreaterThan(0);
  expect(JSON.stringify(app.ai.asked)).not.toContain("Changed by the owner");
  expect(JSON.stringify(app.ai.asked)).not.toContain("input_file");
  expect(JSON.stringify(app.ai.asked)).not.toContain(phrase);
});

test("an unselected edit supersedes a staged version and an invented path never becomes a file", async ({
  app,
}) => {
  const ws = await app.workspace("Working files");
  const { messages, send } = await mailbox(app, ws);
  const answer = "See Delivery/Checklist.txt and [bill](file:///bill.pdf)";
  app.ai.turns.push({
    when,
    steps: [write(phrase), write("Draft only", path, false), () => ({ text: answer })],
  });
  await send(when);
  await expect
    .poll(async () =>
      (await messages()).some(
        (m) => m.state === "complete" && m.parts.some((p) => p.type === "text" && p.text === answer),
      ),
    )
    .toBe(true);
  await expect
    .poll(async () => ((await app.call("runs.list", { open: true }, ws)) as unknown[]).length)
    .toBe(0);
  const parts = (await messages()).flatMap((m) => m.parts);
  expect(parts.filter((p) => p.type === "file")).toHaveLength(0);
  expect(parts.some((p) => p.type === "note" && p.text.includes("Some files could not"))).toBe(true);
});

test("a stopped reply does not deliver the file it was preparing", async ({ app }) => {
  const ws = await app.workspace("Interrupted delivery");
  const { messages, send } = await mailbox(app, ws);
  // After a private write, partial provider text must never be checkpointed.
  // The next provider request proves the write returned while the reply is live.
  const streaming = Promise.withResolvers<void>();
  app.ai.turns.push({
    when,
    steps: [
      write(phrase),
      () => {
        streaming.resolve();
        return { text: "Long answer ".repeat(450), slow: true };
      },
    ],
  });
  const { run_id } = (await send(when)) as { run_id: string };
  await streaming.promise;
  await expect
    .poll(async () =>
      (await messages()).some(
        (m) =>
          m.run_id === run_id &&
          m.state === "writing" &&
          m.parts.some((p) => p.type === "tool" && p.name === "files.write" && p.state === "done"),
      ),
    )
    .toBe(true);
  expect(JSON.stringify(await messages())).not.toMatch(/Long answer|Ask which two time slots/);
  await app.call("runs.stop", { id: run_id }, ws);
  await expect
    .poll(async () => ((await app.call("runs.list", { open: true }, ws)) as unknown[]).length)
    .toBe(0);
  const stopped = await messages();
  expect(stopped.some((m) => m.run_id === run_id && m.state === "stopped")).toBe(true);
  expect(stopped.flatMap((m) => m.parts.filter((p) => p.type === "file"))).toHaveLength(0);
  expect(JSON.stringify(stopped)).not.toMatch(/Long answer|Ask which two time slots/);
  await expect(app.call("files.agent_results", {}, ws)).resolves.toMatchObject({ items: [] });
  await expect(app.call("files.read", { path }, ws)).rejects.toThrow();
});

test("stopping a reply keeps a record of a finished workspace write without publishing a draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Desk before closing");
  const { messages, send, id } = await mailbox(app, ws);
  const ready = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  const saved = "Orders/Count.txt";
  app.ai.turns.push({
    when,
    steps: [
      write("Counted four bowls", saved, false),
      write("Private draft", path, true),
      async () => {
        ready.resolve();
        await release.promise;
        return { text: "Done." };
      },
    ],
  });
  try {
    const { run_id } = (await send(when)) as { run_id: string };
    await ready.promise;
    await app.call("runs.stop", { id: run_id }, ws);
    const stopped = async () => (await messages()).find((m) => m.run_id === run_id && m.state === "stopped");
    await expect.poll(stopped).toBeTruthy();
    const reply = (await stopped())!;
    await app.call("files.write", { path: saved, text: "Later count", expect_version: 1 }, ws);
    await app.open(page, "/chat/" + id, ws);
    await page.getByRole("button", { name: "Files and results" }).click();
    const dialog = page.getByRole("dialog", { name: "Files and results" });
    await dialog.getByRole("button", { name: "Review file changes" }).click();
    const row = dialog.getByRole("listitem");
    await expect(row).toHaveCount(1);
    await expect(row).toContainText(saved);
    await expect(row).toContainText("File saved · Reply stopped");
    await expect(dialog).not.toContainText(/Checklist|Private draft|Later count/);
    await expect(row.getByRole("button")).toHaveCount(1);
    await row.getByRole("button", { name: "Go to message" }).click();
    await expect(page).toHaveURL(new RegExp("message=" + reply.id));
  } finally {
    release.resolve();
  }
});
