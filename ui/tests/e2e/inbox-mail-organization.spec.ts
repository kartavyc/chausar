import type { Locator } from "@playwright/test";
import { expect, test } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

async function select(dialog: Locator, name: string, option: string) {
  await dialog.getByRole("combobox", { name }).click();
  await dialog.page().getByRole("option", { name: option, exact: true }).click();
}

test("reviews the original IMAP account and email, verifies Seen, and moves to the exact server folder", async ({
  app,
  page,
  browser,
}) => {
  test.setTimeout(65_000);
  const workspace = await app.workspace("Mailbox organization");
  const desk = await organizationMailbox("dispatch@example.invalid");
  const other = await organizationMailbox("office@example.invalid", "Not this mailbox");
  try {
    const [connection] = await Promise.all([desk.connect(app, workspace), other.connect(app, workspace)]);
    const invoice = desk.receive("December invoice");
    const second = desk.receive("Leave this email here", invoice.id);
    const { thread, message } = await filedEmail(app, workspace, connection, "December invoice");
    const path = "/inbox?t=" + thread.id;
    expect(thread.unread).toBe(2);
    expect(message.external_id).toBe("7:" + invoice.uid);
    const pairing = (await app.call("devices.pair_start", {
      name: "Mailbox viewer",
      role: "viewer",
      workspaces: [workspace],
    })) as { code: string };
    const paired = await fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ code: pairing.code, name: "Mailbox viewer" }),
    });
    const { ok } = (await paired.json()) as { ok: { token: string } };
    const viewer = await browser.newPage();
    try {
      await viewer.addInitScript(
        ([host, ws]) => {
          localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
          sessionStorage.setItem("chausar.window-workspace." + host, ws);
        },
        [new URL(app.url).host, workspace] as const,
      );
      await viewer.goto(app.url + "/#token=" + ok.token);
      await expect(viewer.locator("main").first()).toBeVisible();
      await viewer.goto(app.url + path);
      await expect(viewer.getByText("Details for December invoice", { exact: true })).toBeVisible();
      await expect(viewer.getByRole("button", { name: "Change mailbox read status" })).toHaveCount(0);
      await expect(viewer.getByRole("button", { name: "Move email" })).toHaveCount(0);
      expect(desk.commands.filter((cmd) => /^(LIST|SELECT|UID (STORE|MOVE))/.test(cmd))).toEqual([]);
    } finally {
      await viewer.close();
    }

    await app.open(page, path, workspace);
    const original = page.getByRole("listitem").filter({
      has: page.getByText("Details for December invoice", { exact: true }),
    });
    const sibling = page.getByRole("listitem").filter({
      has: page.getByText("Details for Leave this email here", { exact: true }),
    });
    const mark = original.getByRole("button", { name: "Change mailbox read status", exact: true });
    const move = original.getByRole("button", { name: "Move email", exact: true });
    await expect(mark).toBeEnabled();
    await expect
      .poll(() => app.call("inbox.thread", { id: thread.id }, workspace))
      .toMatchObject({ thread: { unread: 0 } });
    expect([...desk.inbox.get(invoice.uid)!.flags]).toEqual(["\\Flagged"]);

    await mark.focus();
    await page.keyboard.press("Enter");
    const review = page.getByRole("dialog", { name: "Review mailbox read status" });
    await expect(review.getByText(`Email (IMAP and SMTP) (${desk.address})`, { exact: true })).toBeVisible();
    await expect(review.getByText(invoice.id, { exact: true })).toBeVisible();
    await expect(review.getByText(/unread badge is separate/)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(mark).toBeFocused();
    expect(desk.commands.some((cmd) => cmd.startsWith("SELECT"))).toBe(false);

    await page.keyboard.press("Enter");
    const status = review.getByRole("combobox", { name: "Set mailbox read status to" });
    await status.focus();
    await page.keyboard.press("Enter");
    await page.keyboard.press("Home");
    await page.keyboard.press("Enter");
    const read = review.getByRole("button", { name: "Mark email as read" });
    await expect(read).toBeEnabled();
    await read.press("Enter");
    await expect(page.getByText("The mail server confirmed the email was marked read.")).toBeVisible();
    await expect(mark).toBeFocused();
    expect([...desk.inbox.get(invoice.uid)!.flags]).toEqual(["\\Flagged", "\\Seen"]);

    await mark.click();
    await select(review, "Set mailbox read status to", "Unread on the server");
    await review.getByRole("button", { name: "Mark email as unread" }).click();
    await expect(page.getByText("The mail server confirmed the email was marked unread.")).toBeVisible();
    expect([...desk.inbox.get(invoice.uid)!.flags]).toEqual(["\\Flagged"]);
    expect([...desk.inbox.get(second.uid)!.flags]).toEqual(["\\Flagged"]);
    await expect
      .poll(() => app.call("inbox.thread", { id: thread.id }, workspace))
      .toMatchObject({ thread: { unread: 0 } });

    await move.click();
    const moveReview = page.getByRole("dialog", { name: "Review email move" });
    await expect(moveReview.getByRole("button", { name: "Move this email" })).toBeDisabled();
    await moveReview.getByRole("combobox", { name: "Destination folder" }).click();
    await expect(page.getByRole("option")).toHaveCount(1);
    await page
      .getByRole("option", {
        name: "Projects / Work É (" + desk.destination + ")",
        exact: true,
      })
      .click();
    await expect(moveReview.getByText(desk.destination, { exact: true })).toBeVisible();
    expect(desk.commands.some((cmd) => cmd.startsWith("UID MOVE"))).toBe(false);
    await moveReview.getByRole("button", { name: "Move this email" }).press("Enter");
    await expect(page.getByText(/The mail server confirmed the move/)).toBeVisible();
    await expect(move).toBeFocused();
    await expect(move).toBeDisabled();
    await expect(sibling.getByRole("button", { name: "Move email", exact: true })).toBeEnabled();
    await expect(page.getByText("Details for December invoice")).toBeVisible();
    expect(desk.inbox.has(invoice.uid)).toBe(false);
    expect(desk.inbox.has(second.uid)).toBe(true);
    expect([...desk.filed.values()].map((mail) => mail.id)).toEqual([invoice.id]);
    expect(desk.commands.filter((cmd) => /^UID (STORE|MOVE)/.test(cmd))).toEqual([
      "UID STORE " + invoice.uid + " +FLAGS.SILENT (\\Seen)",
      "UID STORE " + invoice.uid + " -FLAGS.SILENT (\\Seen)",
      "UID MOVE " + invoice.uid + ' "' + desk.destination + '"',
    ]);
    await expect(mark).toBeEnabled();
    await mark.click();
    await expect(review.getByText(desk.destination, { exact: true })).toBeVisible();
    await select(review, "Set mailbox read status to", "Read on the server");
    await review.getByRole("button", { name: "Mark email as read" }).click();
    await expect(original.getByText("The mail server confirmed the email was marked read.")).toBeVisible();
    expect([...desk.filed.values()][0]?.flags.has("\\Seen")).toBe(true);
    expect(other.commands.filter((cmd) => /^(LIST|SELECT|UID (STORE|MOVE))/.test(cmd))).toEqual([]);
  } finally {
    await Promise.all([desk.stop(), other.stop()]);
  }
});

test("reviews folder names in one mailbox and offers safe deletion guidance in Hindi", async ({
  app,
  page,
}) => {
  const workspace = await app.workspace("Mail folders");
  const desk = await organizationMailbox("dispatch@example.invalid");
  try {
    await desk.connect(app, workspace);
    const path = "/connections?panel=connector:mail";
    await app.open(page, path, workspace);
    await page.getByRole("button", { name: "Manage mailbox folders" }).click();
    const manager = page.getByRole("dialog", { name: "Manage mailbox folders" });
    await manager.getByRole("button", { name: "Load folders" }).click();
    await manager.getByRole("textbox", { name: "New folder name" }).fill("Invoices");
    await manager.getByRole("button", { name: "Review folder change" }).click();
    await expect(manager.getByText("Invoices", { exact: true })).toBeVisible();
    await expect(manager.getByText(desk.address, { exact: true })).toBeVisible();
    expect(desk.commands.filter((cmd) => cmd.startsWith("CREATE "))).toEqual([]);
    await manager.getByRole("button", { name: "Create folder" }).click();
    await expect(manager.getByText("The mail server confirmed the folder change.")).toBeVisible();
    await select(manager, "Folder change", "Rename folder");
    await select(manager, "Current folder", "Invoices");
    await manager.getByRole("textbox", { name: "New folder name" }).fill("Paid invoices");
    await manager.getByRole("button", { name: "Review folder change" }).click();
    await expect(manager.getByText("Paid invoices", { exact: true })).toBeVisible();
    await manager.getByRole("button", { name: "Rename folder" }).click();
    await expect(manager.getByText("Paid invoices", { exact: true })).toBeVisible();
    await expect(manager.getByText("The mail server confirmed the folder change.")).toBeVisible();
    expect(desk.commands.filter((cmd) => /^(CREATE|RENAME|DELETE) /.test(cmd))).toEqual([
      'CREATE "Invoices"',
      'RENAME "Invoices" "Paid invoices"',
    ]);
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.reload();
    await page.getByRole("button", { name: "मेल खाते के फ़ोल्डर संभालें" }).click();
    const hindi = page.getByRole("dialog", { name: "मेल खाते के फ़ोल्डर संभालें" });
    await expect(hindi.getByText(/हटाते समय फ़ोल्डर खाली रहेगा/)).toBeVisible();
  } finally {
    await desk.stop();
  }
});

test("stale reviews write nothing and lost IMAP answers stay unconfirmed after reopening in Hindi", async ({
  app,
  page,
}) => {
  test.setTimeout(65_000);
  const workspace = await app.workspace("Mail receipts");
  const desk = await organizationMailbox("returns@example.invalid");
  try {
    const connection = await desk.connect(app, workspace);
    const markItem = desk.receive("Inspect flag");
    const moveItem = desk.receive("Inspect move");
    const marked = await filedEmail(app, workspace, connection, "Inspect flag");
    const moved = await filedEmail(app, workspace, connection, "Inspect move");
    const markPath = "/inbox?t=" + marked.thread.id;
    const movePath = "/inbox?t=" + moved.thread.id;
    await app.open(page, markPath, workspace);
    const mark = page.getByRole("button", { name: "Change mailbox read status" });
    const markReview = page.getByRole("dialog", { name: "Review mailbox read status" });
    await mark.click();
    await select(markReview, "Set mailbox read status to", "Read on the server");
    desk.state.validity = 8;
    await markReview.getByRole("button", { name: "Mark email as read" }).click();
    await expect(page.getByText(/could not be verified/)).toBeVisible();
    expect(desk.commands.filter((cmd) => cmd.startsWith("UID STORE"))).toEqual([]);

    desk.state.validity = 7;
    desk.state.dropStore = true;
    await mark.click();
    await select(markReview, "Set mailbox read status to", "Read on the server");
    await markReview.getByRole("button", { name: "Mark email as read" }).click();
    await expect(page.getByText(/The read status change is unconfirmed/)).toBeVisible();
    await expect(page.getByRole("button", { name: "View receipt" })).toBeVisible();
    await expect(mark).toBeDisabled();
    expect(desk.inbox.get(markItem.uid)?.flags.has("\\Seen")).toBe(true);
    expect(desk.commands.filter((cmd) => cmd.startsWith("UID STORE"))).toHaveLength(1);

    await page.goto(app.url + movePath);
    const move = page.getByRole("button", { name: "Move email", exact: true });
    const moveReview = page.getByRole("dialog", { name: "Review email move" });
    await move.click();
    await select(moveReview, "Destination folder", "Projects / Work É (" + desk.destination + ")");
    desk.state.listDestination = false;
    await moveReview.getByRole("button", { name: "Move this email" }).click();
    await expect(page.getByText(/could not be verified/)).toBeVisible();
    expect(desk.commands.filter((cmd) => cmd.startsWith("UID MOVE"))).toEqual([]);

    desk.state.listDestination = true;
    desk.state.dropMove = true;
    await move.click();
    await select(moveReview, "Destination folder", "Projects / Work É (" + desk.destination + ")");
    await moveReview.getByRole("button", { name: "Move this email" }).click();
    await expect(page.getByText(/The move to .* is unconfirmed/)).toBeVisible();
    await expect(page.getByText(/The mail server confirmed the move/)).toHaveCount(0);
    expect(desk.inbox.has(moveItem.uid)).toBe(false);
    expect([...desk.filed.values()].map((mail) => mail.id)).toEqual([moveItem.id]);

    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.reload();
    await expect(page.getByText(/ईमेल के .* में जाने की पुष्टि नहीं हुई/)).toBeVisible();
    await expect(page.getByRole("button", { name: "ईमेल दूसरे फ़ोल्डर में ले जाएँ", exact: true })).toBeDisabled();
    await expect(page.getByRole("button", { name: "रसीद देखें", exact: true })).toBeVisible();
    await page.goto(app.url + markPath);
    await expect(page.getByText(/पढ़ने की स्थिति में बदलाव की पुष्टि नहीं हुई/)).toBeVisible();
    await expect(page.getByRole("button", { name: "मेल खाते में पढ़ने की स्थिति बदलें" })).toBeDisabled();
    expect(desk.commands.filter((cmd) => cmd.startsWith("UID MOVE"))).toHaveLength(1);
    expect(desk.commands.filter((cmd) => cmd.startsWith("UID STORE"))).toHaveLength(1);
  } finally {
    await desk.stop();
  }
});
