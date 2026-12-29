import type { ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { standInMail } from "./mail-stand-in";

test("an owner saves visible copies, cancels review, then sends the same letter and file once", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Orders");
  const box = await standInMail();
  const from = "desk@example.test";
  const to = "reader@example.test";
  const cc = "buyer@example.test";
  const subject = "April estimate";
  const text = "Please check the attached estimate.";
  try {
    await app.call(
      "connections.start",
      { connector: "mail", config: { plain: true }, values: box.values(from) },
      ws,
    );
    await app.call("files.write", { path: "Estimate.txt", text: "Three sample items." }, ws);
    await app.open(page, "/connections?panel=connector:mail", ws);
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    await button("New email draft").click();
    const compose = page.getByRole("dialog", { name: "New email draft" });
    await compose.getByRole("combobox", { name: "Sending mailbox" }).click();
    await page.getByRole("option", { name: from }).click();
    const field = (name: string) => compose.getByRole("textbox", { name, exact: true });
    await field("Recipient").fill(to);
    await field("Subject").fill(subject);
    await field("Message").fill(text);
    await button("Add Cc").click();
    await field("Cc").fill(to.toUpperCase());
    await expect(button("Save and review in Inbox")).toBeDisabled();
    await field("Cc").fill(cc);
    await button("Attach a file").click();
    const picker = page.getByRole("dialog", { name: "Attach a file" });
    await expect(picker).toContainText(cc);
    await picker.getByLabel("Search by name or contents").fill("Estimate");
    await picker.getByRole("button", { name: /Estimate.txt/ }).click();
    await button("Attach this version").click();
    await button("Save and review in Inbox").click();
    await expect(page).toHaveURL(/\/inbox\?t=/);
    const id = new URL(page.url()).searchParams.get("t");
    const view = () => app.call("inbox.thread", { id }, ws) as Promise<ThreadView>;
    const draft = (await view()).messages[0]!;
    expect(draft).toMatchObject({ delivery: "draft", meta: { owner_cc: { addresses: cc } } });
    await button("Review files").click();
    const review = page.getByRole("dialog", { name: "Review files" });
    for (const value of [from, to, cc, subject, text, "Estimate.txt", "Version 1"])
      await expect(review).toContainText(value);
    await review.getByRole("button", { name: "Cancel" }).click();
    await expect(review).toBeHidden();
    expect(box.sent).toHaveLength(0);
    const submissions: unknown[] = [];
    page.on("websocket", (socket) => {
      if (!socket.url().endsWith("/rpc")) return;
      socket.on("framesent", ({ payload }) => {
        if (typeof payload !== "string" || !payload.includes('"inbox.send"')) return;
        const frame = JSON.parse(payload);
        if (frame.op === "inbox.send") submissions.push(frame.input);
      });
    });
    await page.reload();
    await button("Review files").click();
    await expect(review).toContainText(cc);
    await button("Send email with Cc").click();
    await expect.poll(async () => (await view()).messages[0]?.delivery).toBe("sent");
    const receipt = (await view()).messages[0]?.receipt_id;
    expect(receipt).toBeTruthy();
    expect(submissions).toHaveLength(1);
    expect(await app.call("inbox.send", submissions[0], ws)).toMatchObject({
      state: "sent",
      message: { receipt_id: receipt },
    });
    expect(box.sent).toHaveLength(1);
    expect(box.sent[0]).toMatchObject({ from, to: [to, cc] });
    const raw = box.sent[0]!.data;
    for (const line of ["To: <" + to + ">", "Cc: <" + cc + ">", "Subject: " + subject, text, "Estimate.txt"])
      expect(raw).toContain(line);
    expect(raw).not.toMatch(/^Bcc:/im);
  } finally {
    await box.stop();
  }
});
