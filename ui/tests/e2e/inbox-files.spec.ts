import { expect, test } from "./fixtures";
import { mailbox } from "./mock-gmail";
import type { File, InboxMessage, ThreadView } from "../../src/contracts";

test("mail drafts keep the reviewed file and warn when the same name changes", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Design team");
  mailbox(app, ws, "con_mail_" + ws);
  const call = (name: string, input: Record<string, unknown>) => app.call(name, input, ws);
  const to = "asha@example.test";
  const { thread_id: id } = (await call("inbox.draft", {
    to,
    channel: "gmail",
    text: "I will share the estimates.",
    subject: "Estimate",
    key: "note",
  })) as InboxMessage;
  const view = () => call("inbox.thread", { id }) as Promise<ThreadView>;
  expect((await view()).can_attach_files).toBe(true);
  const path = "Client work/Estimate.txt";
  const text = "Two product photographs and a cover.";
  const original = (await call("files.write", { path, text })) as File;
  await app.open(page, "/inbox?t=" + id, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const reply = page.getByRole("textbox", { name: "Reply", exact: true });
  const save = button("Save as draft");
  const attach = async (version: number) => {
    await button("Attach a file").click();
    const picker = page.getByRole("dialog", { name: "Attach a file" });
    await expect(picker).toContainText(to);
    await picker.getByLabel("Search by name or contents").fill("Estimate");
    await picker.getByRole("button", { name: /Estimate.txt/ }).click();
    await expect(picker).toContainText(text);
    await expect(picker).toContainText("Version " + version);
    await button("Attach this version").click();
  };
  await reply.fill("Here is the estimate for the launch.");
  await attach(1);
  await expect(save).toBeEnabled();
  await call("files.write", { path, text: "Superseded copy", expect_version: original.version });
  // Restore the original bytes. It is still a later revision, requiring a fresh review.
  await call("files.write", { path, text, expect_version: 2 });
  await expect(page.getByText(/This file changed/)).toBeVisible();
  await expect(save).toBeDisabled();
  await expect(reply).toHaveValue("Here is the estimate for the launch.");
  await button("Remove Estimate.txt from reply").click();
  await attach(3);
  const body = "Here is the updated estimate.";
  await reply.fill(body);
  await expect(save).toBeEnabled();
  await save.click();
  await expect(reply).toHaveValue("");
  const saved = (await view()).messages.find((m) => m.text === body);
  expect(saved).toMatchObject({
    delivery: "draft",
    meta: { files: [original.id], expect: [{ id: original.id, version: 3, path, sha256: original.sha256 }] },
  });
  await page.reload();
  await button("Review files").click();
  const review = page.getByRole("dialog", { name: "Review files" });
  await expect(review).toContainText(body);
  await expect(review).toContainText("office@example.invalid");
  await expect(review).toContainText(to);
  await expect(review).toContainText("Version 3");
  await expect(button("Send with files")).toBeEnabled();
  await page.screenshot({ path: info.outputPath("mail-files.png") });
  await call("files.write", { path, text: "Different estimate", expect_version: 3 });
  await expect(review).toContainText("This file changed. Copy the text");
  await expect(button("Send with files")).toBeDisabled();
  await page.setViewportSize({ width: 390, height: 780 });
  await expect.poll(() => review.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("mail-recheck.png") });
  await button("Copy text only").click();
  await expect(reply).toHaveValue(body);
  await expect(button("Remove Estimate.txt from reply")).toHaveCount(0);
  expect((await view()).messages.every((m) => m.delivery === "draft")).toBe(true);
});
