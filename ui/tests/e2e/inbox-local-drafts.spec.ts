import type { Page } from "@playwright/test";
import type { ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { draftMailbox } from "./mailbox-draft-fixture";
import { filedEmail } from "./mail-organization-fixture";

function controls(page: Page) {
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const local = page.getByRole("button", { name: /^Local drafts/ });
  const dialog = page.getByRole("dialog", { name: "Local drafts" });
  return {
    button,
    local,
    dialog,
    name: dialog.getByRole("textbox", { name: "Draft name" }),
    reply: page.getByRole("textbox", { name: "Reply", exact: true }),
    cc: page.getByRole("textbox", { name: "Cc", exact: true }),
    saved: page.getByText("Saved on this computer. Nothing sent.", { exact: true }),
  };
}

test("local drafts keep separate files and Cc across windows and restart on a narrow screen", async ({
  app,
  page,
  browser,
}, info) => {
  test.setTimeout(85_000);
  const ws = await app.workspace("Saffron Stationery");
  const mailbox = await draftMailbox();
  try {
    const connection = await mailbox.connect(app, ws);
    const subject = "Pricing options";
    mailbox.receive(subject, "<price@school.test>", "Could you quote for 100 diaries?");
    const { thread } = await filedEmail(app, ws, connection, subject);
    const path = "/inbox?t=" + thread.id;
    const file = "Rates.txt";
    const first = "For a bulk order we can offer a discount.";
    const second = "Individual copies are available too.";
    const cc = "printing@stationery.test";
    const { button, reply, local, dialog, name, saved, cc: copies } = controls(page);
    const filePreview = button("Preview Rates.txt, version 1");
    await app.call("files.write", { path: file, text: "Price per diary" }, ws);
    await app.open(page, path, ws);
    await reply.fill(first);
    await copies.fill(cc);
    await button("Attach a file").click();
    await page
      .getByRole("dialog", { name: "Attach a file" })
      .getByRole("button", { name: /Rates.txt/ })
      .click();
    await button("Attach this version").click();
    await expect(filePreview).toBeVisible();
    await expect(saved).toBeVisible();
    await local.press("Enter");
    await name.fill("WHOLESALE");
    await button("Save name").click();
    await expect(dialog).toBeHidden();
    await expect(local).toContainText("WHOLESALE");
    await local.click();
    await name.fill("Wholesale");
    await expect(button("New draft")).toBeDisabled();
    await button("Save name").click();
    await expect(dialog).toBeHidden();
    await expect(local).toContainText("Wholesale");
    await local.click();
    await name.fill("wholesale");
    await expect(button("New draft")).toBeDisabled();
    await name.fill("Retail");
    await button("New draft").click();
    await expect(reply).toHaveValue("");
    await expect(copies).toHaveValue("");
    await expect(filePreview).toHaveCount(0);
    await reply.fill(second);
    await expect(saved).toBeVisible();
    await page.setViewportSize({ width: 390, height: 820 });
    await local.click();
    await expect(dialog.getByText(first)).toBeVisible();
    await expect(dialog.getByText(second)).toBeVisible();
    await expect(dialog.locator("time")).toHaveCount(2);
    expect(
      await dialog.evaluate(
        (node) => node.scrollWidth <= node.clientWidth && document.documentElement.scrollWidth <= innerWidth,
      ),
    ).toBe(true);
    await page.screenshot({ path: info.outputPath("local-drafts-narrow.png") });
    await button("Continue Wholesale").press("Enter");
    await expect(reply).toHaveValue(first);
    await expect(copies).toHaveValue(cc);
    await expect(filePreview).toBeVisible();
    await button("Mailbox draft").click();
    const review = page.getByRole("dialog", { name: "Review mailbox save" });
    await expect(review).toContainText(first);
    await expect(review).toContainText(cc);
    await expect(review).toContainText(
      "Saving will copy these files to this mailbox. No email will be sent.",
    );
    await review.getByRole("button", { name: "Preview Rates.txt, version 1" }).click();
    await expect(page.getByRole("dialog", { name: file })).toContainText("Price per diary");
    await page.keyboard.press("Escape");
    await expect(review).toBeVisible();
    await expect(review).not.toContainText(second);
    await page.keyboard.press("Escape");
    await local.click();
    await button("Discard Retail").click();
    const confirm = page.getByRole("dialog", { name: "Discard this local draft?" });
    await expect(confirm).toContainText(second);
    const other = await browser.newPage();
    const changed = "An updated retail price.";
    try {
      await app.open(other, path, ws);
      const rival = controls(other);
      await expect(rival.reply).toHaveValue(second);
      await rival.reply.fill(changed);
      await expect(rival.saved).toBeVisible();
    } finally {
      await other.close();
    }
    await confirm.getByRole("button", { name: "Discard local draft" }).click();
    await expect(dialog.getByRole("alert")).toContainText("Could not confirm this draft");
    await dialog.getByRole("button", { name: "Check again" }).click();
    await expect(reply).toHaveValue(first);
    await expect(copies).toHaveValue(cc);
    await app.kill();
    await page.close();
    await app.restart();
    const fresh = await browser.newPage({ viewport: { width: 390, height: 820 } });
    try {
      const reopened = controls(fresh);
      await app.open(fresh, path, ws);
      await expect(reopened.reply).toHaveValue(changed);
      await expect(reopened.cc).toHaveValue("");
      await reopened.local.click();
      await reopened.button("Discard Wholesale").click();
      await reopened.button("Discard local draft").click();
      await expect(reopened.dialog.locator("time")).toHaveCount(1);
      await fresh.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
      await fresh.reload();
      await expect(fresh.getByRole("textbox", { name: "जवाब दें", exact: true })).toHaveValue(changed);
      await fresh.getByRole("button", { name: /^स्थानीय ड्राफ़्ट/ }).click();
      const hindi = fresh.getByRole("dialog", { name: "स्थानीय ड्राफ़्ट" });
      await expect(hindi.locator("time")).toHaveCount(1);
      await expect(hindi).not.toContainText("Wholesale");
      await expect(hindi.getByRole("button", { name: "Retail हटाएँ" })).toBeVisible();
      expect(await hindi.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
      await fresh.screenshot({ path: info.outputPath("local-drafts-hindi.png") });
    } finally {
      await fresh.close();
    }
    const view = (await app.call("inbox.thread", { id: thread.id }, ws)) as ThreadView;
    expect(view.messages.filter((m) => m.direction === "out")).toEqual([]);
    expect(mailbox.writes()).toEqual([]);
    expect(mailbox.sent).toEqual([]);
  } finally {
    await mailbox.stop();
  }
});

test("an edit in another window invalidates an open mailbox review of that local draft", async ({
  app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("School supplies");
  const mailbox = await draftMailbox();
  const other = await browser.newPage();
  try {
    const connection = await mailbox.connect(app, ws);
    const subject = "Delivery options";
    mailbox.receive(subject, "<delivery@school.test>", "Which days are available?");
    const { thread } = await filedEmail(app, ws, connection, subject);
    const path = "/inbox?t=" + thread.id;
    const owner = controls(page);
    await app.open(page, path, ws);
    await owner.local.click();
    await owner.name.fill("Friday");
    await owner.button("New draft").click();
    await expect(owner.dialog).toBeHidden();
    await owner.reply.fill("Friday is available.");
    await expect(owner.saved).toBeVisible();
    await owner.button("Mailbox draft").click();
    const review = page.getByRole("dialog", { name: "Review mailbox save" });
    await expect(review).toContainText("Friday is available.");
    const rival = controls(other);
    await app.open(other, path, ws);
    await expect(rival.reply).toHaveValue("Friday is available.");
    await rival.cc.fill("dispatch@stationery.test");
    await expect(rival.saved).toBeVisible();
    await owner.button("Save to mailbox").click();
    await expect(
      page.getByText("Check Drafts in your email app before making another change."),
    ).toBeVisible();
    expect(mailbox.writes()).toEqual([]);
    expect(mailbox.sent).toEqual([]);
    await page.reload();
    await expect(owner.cc).toHaveValue("dispatch@stationery.test");
    await expect(owner.local).toContainText("Friday");
  } finally {
    await other.close();
    await mailbox.stop();
  }
});
