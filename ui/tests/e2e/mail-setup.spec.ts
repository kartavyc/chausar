import type { ThreadRow, ThreadView } from "../../src/contracts";
import { test, expect } from "./fixtures";
import { standInMail } from "./mail-stand-in";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

const path = "/connections?panel=connector:mail";

test("server suggestions stay local, editable and clear when the address changes", async ({ app, page }) => {
  const ws = await app.workspace("Mailbox settings");
  await app.open(page, path, ws);
  await page.getByRole("button", { name: "Other email provider" }).click();
  const dialog = page
    .getByRole("dialog")
    .filter({ has: page.getByRole("button", { name: "Start", exact: true }) })
    .last();
  await dialog.getByRole("button", { name: "Start", exact: true }).click();
  const email = page.getByRole("textbox", { name: "Email address", exact: true });
  await email.fill("fixture@fastmail.com");
  await page.getByRole("button", { name: "Use suggested servers for fastmail.com" }).click();
  const incoming = page.getByRole("textbox", { name: "IMAP server" });
  const outgoing = page.getByRole("textbox", { name: "SMTP server" });
  await expect(incoming).toHaveValue("imap.fastmail.com");
  await expect(outgoing).toHaveValue("smtp.fastmail.com");
  await outgoing.fill("127.0.0.1");
  await email.fill("fixture@unknown.invalid");
  await expect(incoming).toHaveValue("");
  await expect(outgoing).toHaveValue("");
  await expect(page.getByRole("button", { name: /Use suggested servers/ })).toHaveCount(0);
  // No credentials entered or submitted.
});

test("a refused IMAP login can be corrected in place without retaining the password", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Repair mail");
  const box = await standInMail();
  try {
    const values = box.values("repair@example.test");
    const { connection_id } = (await app.call(
      "connections.start",
      { connector: "mail", config: { plain: true } },
      ws,
    )) as { connection_id: string };
    await app.open(page, path, ws);
    await page.getByRole("button", { name: "Continue setup" }).click();
    const dialog = page
      .getByRole("dialog")
      .filter({ has: page.locator('input[name="password"]') })
      .last();
    for (const [name, value] of Object.entries(values)) {
      await dialog
        .locator('input[name="' + name + '"]')
        .fill(name === "password" ? "refused-by-fixture" : value);
    }
    await dialog.getByRole("button", { name: "Connect", exact: true }).click();
    await expect(page.getByText("The mail server refused the user name or password.").first()).toBeVisible();
    await page.getByRole("button", { name: "Review mailbox settings" }).click();
    await expect(dialog.locator('input[name="password"]')).toHaveValue("");
    await expect(dialog.locator('input[name="address"]')).toHaveValue("repair@example.test");
    await expect(dialog.locator('input[name="imap_port"]')).toHaveValue(String(box.imap));
    await dialog.locator('input[name="password"]').fill(values.password!);
    await dialog.getByRole("button", { name: "Connect", exact: true }).click();
    await expect
      .poll(() => app.call("connections.get", { id: connection_id }, ws))
      .toMatchObject({ state: "ready", account: { email: "repair@example.test" } });
    expect(box.sent).toHaveLength(0);
  } finally {
    await box.stop();
  }
});

test("check both services without sending, then review a draft from the chosen account after reload", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Letters");
  const mail = await standInMail();
  try {
    const setup = async (from: string) =>
      (await app.call(
        "connections.start",
        { connector: "mail", config: { plain: true }, values: mail.values(from) },
        ws,
      )) as { connection_id: string };
    const first = await setup("one@example.test");
    const second = await setup("two@example.test");
    await app.open(page, path, ws);
    await page.getByRole("button", { name: "Check IMAP and SMTP" }).first().click();
    await expect(page.getByText("IMAP and SMTP sign-in worked. No email was sent.")).toBeVisible();
    await page.getByRole("button", { name: "New email draft" }).click();
    const compose = page.getByRole("dialog", { name: "New email draft" });
    await compose.getByRole("textbox", { name: "Recipient" }).fill("reader@example.test");
    await compose.getByRole("textbox", { name: "Subject" }).fill("Second account proof");
    await compose.getByRole("textbox", { name: "Message" }).fill("Please check the last page.");
    const save = compose.getByRole("button", { name: "Save and review in Inbox" });
    await expect(save).toBeDisabled();
    await compose.getByRole("combobox", { name: "Sending mailbox" }).click();
    await page.getByRole("option", { name: "two@example.test" }).click();
    await save.click();
    await expect(page).toHaveURL(/\/inbox\?t=/);
    await page.reload();
    await expect(page.getByText("Please check the last page.", { exact: true }).last()).toBeVisible();
    const threads = (id: string) =>
      app.call("inbox.threads", { connection_id: id }, ws) as Promise<ThreadRow[]>;
    expect(await threads(first.connection_id)).toHaveLength(0);
    const saved = await threads(second.connection_id);
    expect(saved).toHaveLength(1);
    const view = (await app.call("inbox.thread", { id: saved[0]!.id }, ws)) as ThreadView;
    expect(view.messages).toMatchObject([
      {
        delivery: "draft",
        subject: "Second account proof",
        meta: { sending_account_id: "two@example.test" },
      },
    ]);
    expect(mail.sent).toHaveLength(0);
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.goto(app.url + path);
    await expect(page.getByRole("button", { name: "नया ईमेल ड्राफ़्ट" })).toBeVisible();
  } finally {
    await mail.stop();
  }
});

function twoPages() {
  let doc = "%PDF-1.4\n";
  const entries: string[] = [];
  for (const body of [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << >> >>",
  ]) {
    entries.push(String(doc.length).padStart(10, "0") + " 00000 n \n");
    doc += entries.length + " 0 obj\n" + body + "\nendobj\n";
  }
  const start = doc.length;
  doc +=
    "xref\n0 5\n0000000000 65535 f \n" +
    entries.join("") +
    "trailer\n<< /Root 1 0 R /Size 5 >>\nstartxref\n" +
    start +
    "\n%%EOF\n";
  return Buffer.from(doc).toString("base64");
}

test("inspect a mail PDF on demand, then refuse the part if its folder changes", async ({ app, page }) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Mailbox proof");
  const box = await organizationMailbox("letters@example.invalid");
  try {
    const id = await box.connect(app, ws);
    box.receive("Proof attached", undefined, twoPages());
    const { thread } = await filedEmail(app, ws, id, "Proof attached");
    await app.open(page, "/inbox?t=" + thread.id, ws);
    await page.getByRole("button", { name: "Look up downloadable attachments" }).click();
    const download = page.getByRole("button", { name: "Download proof.pdf, MIME part 2" });
    await expect(download).toBeVisible();
    const reads = () => box.commands.filter((c) => c.includes("BODY.PEEK[2]"));
    expect(reads()).toHaveLength(0);
    if (process.platform === "darwin") {
      await page.getByRole("button", { name: "Preview proof.pdf, MIME part 2" }).click();
      const preview = page.getByRole("dialog", { name: "proof.pdf" });
      await expect(preview.getByText("Page 1 of 2")).toBeVisible({ timeout: 15_000 });
      await expect(preview.getByRole("img")).toHaveAttribute("src", /^data:image\/png;base64,iVBOR/);
      await preview.getByRole("button", { name: "Zoom in" }).press("Enter");
      await expect(preview.getByText("150%")).toBeVisible();
      expect(reads()).toHaveLength(1);
      await preview.getByRole("button", { name: "Next" }).click();
      await expect(preview.getByText("Page 2 of 2")).toBeVisible({ timeout: 15_000 });
      await page.keyboard.press("Escape");
      await expect(preview).toBeHidden();
      expect(reads()).toHaveLength(2);
    }
    const before = reads().length;
    box.state.validity++;
    await download.click();
    await expect(page.getByText(/The original email or attachment could not be verified/)).toBeVisible();
    await expect(download).toHaveCount(0);
    expect(reads()).toHaveLength(before);
    expect(box.commands.some((c) => c.includes(" STORE "))).toBe(false);
  } finally {
    await box.stop();
  }
});
