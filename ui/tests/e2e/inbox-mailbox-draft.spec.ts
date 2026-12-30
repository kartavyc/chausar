import type { Page, TestInfo } from "@playwright/test";
import type { ThreadView } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { filedEmail } from "./mail-organization-fixture";
import { draftMailbox } from "./mailbox-draft-fixture";

const subject = "School diaries";
const root = "<order@school.test>";
const parent = "<quantity@school.test>";
const cc = "printing@stationery.test";
const append = 'APPEND "Work Drafts" (\\Draft \\Seen)';
const retire = (uid: number) => [`UID STORE ${uid} +FLAGS.SILENT (\\Deleted)`, `UID EXPUNGE ${uid}`];

async function orders(app: Stage, mailbox: Awaited<ReturnType<typeof draftMailbox>>) {
  const ws = await app.workspace("Saffron Stationery");
  const connection = await mailbox.connect(app, ws);
  mailbox.receive(subject, parent, "Can you deliver 120 diaries by Friday?", root);
  // Another conversation with the same sender on the same account.
  const other = "Art supplies";
  mailbox.receive(other, "<paint@school.test>", "Do you stock watercolours?");
  const { thread } = await filedEmail(app, ws, connection, subject);
  const second = await filedEmail(app, ws, connection, other);
  expect(second.thread.id).not.toBe(thread.id);
  return {
    ws,
    path: "/inbox?t=" + thread.id,
    otherPath: "/inbox?t=" + second.thread.id,
    async nothingSent() {
      for (const { id } of [thread, second.thread]) {
        const view = (await app.call("inbox.thread", { id }, ws)) as ThreadView;
        expect(view.messages.filter((m) => m.direction === "out")).toEqual([]);
      }
      expect(mailbox.sent).toEqual([]);
    },
  };
}

async function openReply(app: Stage, page: Page, ws: string, path: string, hi = false) {
  await page.setViewportSize(hi ? { width: 410, height: 830 } : { width: 1360, height: 860 });
  if (hi)
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, path, ws);
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  const dialog = page.getByRole("dialog");
  const editor = page.getByRole("textbox", { name: hi ? "जवाब दें" : "Reply", exact: true });
  const inspect = () => button(hi ? "मेलबॉक्स का ड्राफ़्ट" : "Mailbox draft").click();
  return {
    button,
    dialog,
    editor,
    copies: page.getByPlaceholder(hi ? "किसी और को भी भेजें (वैकल्पिक)" : "Copy someone else (optional)"),
    inspect,
    empty: dialog.getByText(
      hi
        ? "चौसर ने इस बातचीत का कोई ड्राफ़्ट मेलबॉक्स में नहीं सहेजा है।"
        : "No mailbox draft saved by Chausar for this conversation.",
    ),
    async type(text: string) {
      await editor.fill(text);
      await expect(
        page.getByText(
          hi ? "इस कंप्यूटर पर सहेजा गया। कुछ भी नहीं भेजा गया।" : "Saved on this computer. Nothing sent.",
          { exact: true },
        ),
      ).toBeVisible();
    },
    async review(text: string) {
      await inspect();
      await expect(dialog.getByText(hi ? "सहेजने वाला जवाब" : "Reply to save", { exact: true })).toBeVisible();
      await expect(dialog.getByText(text, { exact: true })).toBeVisible();
    },
    async save(replace = false) {
      await button(
        replace
          ? hi
            ? "मेलबॉक्स का ड्राफ़्ट बदलें"
            : "Replace mailbox draft"
          : hi
            ? "मेलबॉक्स में सहेजें"
            : "Save to mailbox",
      ).click();
      await expect(dialog.getByRole("status")).toContainText(
        hi ? "मेलबॉक्स के ड्राफ़्ट में सहेजा गया। कुछ भेजा नहीं गया।" : "Saved in mailbox Drafts. Nothing sent.",
      );
    },
    async close() {
      await dialog
        .locator("footer")
        .getByRole("button", { name: hi ? "बंद करें" : "Close", exact: true })
        .click();
      await expect(dialog).toBeHidden();
    },
    async screenshot(info: TestInfo, name: string) {
      expect(
        await dialog.evaluate(
          (node) =>
            node.scrollWidth <= node.clientWidth && document.documentElement.scrollWidth <= innerWidth,
        ),
      ).toBe(true);
      await page.screenshot({ path: info.outputPath(name + ".png"), animations: "disabled" });
    },
  };
}

function checkLetter(raw: string, attached: boolean) {
  const headers = raw.split("\r\n\r\n")[0]!.replace(/\r\n[ \t]+/g, " ");
  for (const header of [
    "From: <desk@stationery.test>",
    "To: <office@school.test>",
    "Cc: <" + cc + ">",
    "Subject: Re: " + subject,
    "In-Reply-To: " + parent,
    "References: " + root + " " + parent,
  ])
    expect(headers.split("\r\n")).toContain(header);
  if (attached) {
    expect(headers).toMatch(/^Content-Type: multipart\/mixed/im);
    expect(raw).toMatch(/^Content-Disposition: attachment/im);
    expect(raw).toContain("Rates.txt");
    expect(raw).toContain("Price per diary");
  } else expect(headers).toMatch(/^Content-Type: text\/plain/im);
  expect(headers).not.toMatch(/^Bcc:|paint@school.test/im);
  const id = headers.match(/^Message-ID: (<[^>]+>)/im)?.[1];
  expect(id).toBeTruthy();
  return id;
}

for (const language of ["en", "hi"]) {
  test(
    "the owner saves, reopens, replaces and discards a mailbox reply in " + language,
    async ({ app, page, browser }, info) => {
      test.setTimeout(60_000);
      const hi = language === "hi";
      const mailbox = await draftMailbox();
      try {
        const { ws, path, otherPath, nothingSent } = await orders(app, mailbox);
        const first = hi ? "शुक्रवार तक 120 डायरियाँ तैयार हो जाएँगी।" : "We can deliver 120 diaries on Friday.";
        const updated = hi
          ? "120 डायरियाँ गुरुवार दोपहर तक पहुँच जाएँगी।"
          : "We can deliver all 120 by Thursday afternoon.";
        const local = await openReply(app, page, ws, path, hi);
        if (hi) {
          await app.call("files.write", { path: "Rates.txt", text: "Price per diary" }, ws);
          await local.button("फ़ाइल जोड़ें").click();
          await local.dialog.getByRole("button", { name: /Rates.txt/ }).click();
          await local.button("यह संस्करण जोड़ें").click();
          await expect(local.button("Rates.txt का संस्करण 1 देखें")).toBeVisible();
        }
        await local.copies.fill(cc);
        await local.type(first);
        expect(mailbox.writes()).toEqual([]);
        await local.review(first);
        for (const label of [mailbox.address, "office@school.test", "Work Drafts", cc, "Re: " + subject])
          await expect(local.dialog).toContainText(label);
        await expect(local.empty).toBeVisible();
        if (hi) {
          await expect(local.dialog).toContainText("ये फ़ाइलें इस मेलबॉक्स में कॉपी होंगी। कोई ईमेल नहीं भेजा जाएगा।");
          await expect(local.dialog).toContainText("Rates.txt");
        }
        await local.screenshot(info, "first-review");
        await local.close();
        await expect(local.editor).toHaveValue(first);
        expect(mailbox.writes()).toEqual([]);
        await local.review(first);
        expect(mailbox.writes()).toEqual([]);
        await local.save();
        await local.screenshot(info, "saved");
        await local.close();
        await expect(local.editor).toHaveValue(first);
        expect(mailbox.writes()).toEqual([append]);
        const id = checkLetter(mailbox.drafts.get(11)!, hi);

        // Remove the local recovery copy, then start with a new engine process
        // and a fresh browser context. Only IMAP can supply the words and Cc.
        const discard = hi ? "जवाब हटाएँ" : "Discard reply";
        await local.button(discard).click();
        await local.dialog.getByRole("button", { name: discard, exact: true }).click();
        await expect(local.editor).toHaveValue("");
        await page.close();
        await app.kill();
        await app.restart();
        const reopened = await browser.newPage();
        try {
          const reply = await openReply(app, reopened, ws, otherPath, hi);
          await reply.inspect();
          await expect(reply.empty).toBeVisible();
          await expect(reply.dialog).not.toContainText(first);
          await reply.close();
          await reopened.goto(app.url + path);
          await expect(reply.editor).toHaveValue("");
          await reply.inspect();
          await expect(reply.dialog.getByText(first, { exact: true })).toBeVisible();
          await reply.screenshot(info, "after-restart");
          await reply.button(hi ? "जवाब में कॉपी करें" : "Copy to reply").click();
          await expect(reply.editor).toHaveValue(first);
          await expect(reply.copies).toHaveValue(cc);
          if (hi) await expect(reply.button("Rates.txt का संस्करण 1 देखें")).toBeVisible();
          await reply.type(updated);
          await reply.review(updated);
          await expect(reply.dialog.getByText(first, { exact: true })).toBeVisible();
          await expect(
            reply.dialog.getByText(hi ? "मेलबॉक्स में मौजूदा ड्राफ़्ट" : "Current mailbox draft"),
          ).toBeVisible();
          await reply.screenshot(info, "replace-review");
          expect(mailbox.writes()).toEqual([append]);
          await reply.save(true);
          await reply.close();
          expect(mailbox.writes()).toEqual([append, append, ...retire(11)]);
          expect([...mailbox.drafts.keys()]).toEqual([9, 12]);
          expect(checkLetter(mailbox.drafts.get(12)!, hi)).toBe(id);

          await reply.inspect();
          await reply.button(hi ? "मेलबॉक्स से हटाएँ" : "Discard from mailbox").click();
          await expect(reply.dialog.getByText(updated, { exact: true })).toBeVisible();
          await expect(reply.dialog).not.toContainText(first);
          expect(mailbox.writes()).toEqual([append, append, ...retire(11)]);
          await reply.screenshot(info, "discard-review");
          await reply.button(hi ? "मेलबॉक्स का ड्राफ़्ट हटाएँ" : "Discard mailbox draft").click();
          await expect(reply.dialog.getByRole("status")).toHaveText(
            hi
              ? "मेलबॉक्स का ड्राफ़्ट हटा दिया गया। इस कंप्यूटर पर आपका जवाब वैसा ही है।"
              : "Mailbox draft discarded. Your local reply is unchanged.",
          );
          await reply.close();
          await expect(reply.editor).toHaveValue(updated);
          await expect(reply.copies).toHaveValue(cc);
          await reply.inspect();
          await expect(reply.empty).toBeVisible();
          expect([...mailbox.drafts]).toEqual([[9, "Unrelated draft"]]);
          expect(mailbox.writes()).toEqual([append, append, ...retire(11), ...retire(12)]);
          await nothingSent();
        } finally {
          await reopened.close();
        }
      } finally {
        await mailbox.stop();
      }
    },
  );
}

test("a lost replacement confirmation leaves both drafts alone even after restart", async ({
  app,
  page,
}, info) => {
  test.setTimeout(60_000);
  const mailbox = await draftMailbox();
  try {
    const { ws, path, nothingSent } = await orders(app, mailbox);
    const reply = await openReply(app, page, ws, path);
    const first = "We are checking the paper stock.";
    const update = "The paper is available in blue.";
    await reply.type(first);
    await reply.review(first);
    await reply.save();
    await reply.close();
    await reply.type(update);
    await reply.review(update);
    mailbox.loseNextAppendReply();
    await reply.button("Replace mailbox draft").click();
    await expect(reply.dialog).toContainText("Check Drafts in your email app before making another change.");
    await expect(reply.dialog).toContainText("We can't confirm whether this happened");
    await reply.screenshot(info, "lost-confirmation");
    await reply.close();
    await app.kill();
    await app.restart();
    await page.reload();
    await expect(reply.editor).toHaveValue(update);
    await reply.inspect();
    await expect(reply.dialog).toContainText("A mailbox draft change is unconfirmed.");
    await reply.screenshot(info, "unconfirmed-after-restart");
    await expect(reply.button("Review mailbox save")).toHaveCount(0);
    await expect(reply.button("Discard from mailbox")).toHaveCount(0);
    expect(mailbox.writes()).toEqual([append, append]);
    expect([...mailbox.drafts.keys()]).toEqual([9, 11, 12]);
    await nothingSent();
  } finally {
    await mailbox.stop();
  }
});

test("a discard review cannot remove a draft replaced by another client", async ({ app, page }, info) => {
  test.setTimeout(60_000);
  const mailbox = await draftMailbox();
  try {
    const { ws, path, nothingSent } = await orders(app, mailbox);
    const reply = await openReply(app, page, ws, path);
    const first = "We can print the school logo.";
    await reply.type(first);
    await reply.review(first);
    await reply.save();
    await reply.close();
    await reply.inspect();
    await reply.button("Discard from mailbox").click();
    await expect(reply.dialog.getByText(first, { exact: true })).toBeVisible();
    // A mail app replaces the same Message-ID under a new UID during review.
    const [original] = await mailbox.visit();
    const [, external] = await mailbox.visit("append", original!.uid);
    expect(external!.id).toBe(original!.id);
    expect(await mailbox.visit("remove", original!.uid)).toEqual([external]);
    const writes = mailbox.writes();
    await reply.button("Discard mailbox draft").click();
    await expect(reply.dialog).toContainText("The mailbox or draft changed.");
    await expect(reply.button("Discard mailbox draft")).toHaveCount(0);
    await reply.screenshot(info, "stale-discard");
    await reply.close();
    await expect(reply.editor).toHaveValue(first);
    expect(mailbox.writes()).toEqual(writes);
    expect(await mailbox.visit()).toEqual([external]);
    await nothingSent();
  } finally {
    await mailbox.stop();
  }
});

test("a changed file leaves both originals intact when copying just the words", async ({
  app,
  page,
  browser,
}) => {
  test.setTimeout(65_000);
  const mailbox = await draftMailbox();
  try {
    const { ws, path, otherPath, nothingSent } = await orders(app, mailbox);
    const local = await openReply(app, page, ws, path);
    const file = "Rates.txt";
    const words = "See the estimate for 120 diaries.";
    await app.call("files.write", { path: file, text: "Price per diary" }, ws);
    await local.button("Attach a file").click();
    await local.dialog.getByRole("button", { name: /Rates.txt/ }).click();
    await local.button("Attach this version").click();
    await local.copies.fill(cc);
    await local.type(words);
    await local.review(words);
    await local.save();
    await local.close();
    const original = mailbox.drafts.get(11)!;
    expect(original).toContain(file);
    await app.call("files.write", { path: file, expect_version: 1, text: "Different price" }, ws);
    await expect(page.getByText(/This file changed/)).toBeVisible();
    await expect(local.button("Save as draft")).toBeDisabled();
    await page.getByRole("button", { name: /^Local drafts/ }).click();
    await local.dialog.getByRole("textbox", { name: "Draft name" }).fill("Recheck");
    await local.button("Copy text only").click();
    await expect(local.editor).toHaveValue(words);
    await expect(local.copies).toHaveValue("");
    await expect(local.button("Remove Rates.txt from reply")).toHaveCount(0);
    await local.type("Recheck the price before quoting.");
    await app.kill();
    await page.close();
    await app.restart();
    const fresh = await browser.newPage();
    try {
      const reply = await openReply(app, fresh, ws, otherPath);
      await expect(reply.button("Mailbox draft")).toBeEnabled();
      await expect(reply.editor).toHaveValue("");
      await fresh.goto(app.url + path);
      await expect(reply.editor).toHaveValue("Recheck the price before quoting.");
      await expect(reply.copies).toHaveValue("");
      await fresh.getByRole("button", { name: /^Local drafts/ }).click();
      await reply.button("Continue Unnamed draft").click();
      await expect(reply.editor).toHaveValue(words);
      await expect(reply.copies).toHaveValue(cc);
      await expect(fresh.getByText(/This file changed/)).toBeVisible();
      await fresh.getByRole("button", { name: /^Local drafts/ }).click();
      await reply.dialog.getByRole("textbox", { name: "Draft name" }).fill("From mailbox");
      await reply.button("New draft").click();
      await expect(reply.editor).toHaveValue("");
      await reply.inspect();
      await expect(reply.dialog).toContainText("Some original files are unavailable");
      await expect(reply.button("Copy to reply")).toHaveCount(0);
      await reply.button("Copy text only").click();
      await expect(reply.editor).toHaveValue(words);
      await expect(reply.copies).toHaveValue("");
      await expect(reply.button("Remove Rates.txt from reply")).toHaveCount(0);
      await expect(fresh.getByText("Saved on this computer. Nothing sent.", { exact: true })).toBeVisible();
      expect(mailbox.writes()).toEqual([append]);
      expect(mailbox.drafts.get(11)).toBe(original);
      await nothingSent();
    } finally {
      await fresh.close();
    }
  } finally {
    await mailbox.stop();
  }
});

test("an independent IMAP editor replaces a reply during review and the local edit survives restart", async ({
  app,
  browser,
  page,
}) => {
  test.setTimeout(65_000);
  const mailbox = await draftMailbox();
  try {
    const { ws, path, nothingSent } = await orders(app, mailbox);
    const local = await openReply(app, page, ws, path);
    const initial = "We can supply 120 diaries.";
    const unsent = "Wait for a paper sample before quoting.";
    await app.call("files.write", { path: "Rates.txt", text: "Price per diary" }, ws);
    await local.button("Attach a file").click();
    await local.dialog.getByRole("button", { name: /Rates.txt/ }).click();
    await local.button("Attach this version").click();
    await local.copies.fill(cc);
    await local.type(initial);
    await local.review(initial);
    await local.save();
    await local.close();

    const original = await mailbox.visit();
    expect(original).toEqual([
      {
        uid: expect.any(String),
        digest: expect.any(String),
        id: expect.stringMatching(/^<.+@chausar\.local>$/),
        sender: mailbox.address,
        to: ["office@school.test"],
        cc: [cc],
        bcc: [],
        subject: "Re: " + subject,
        text: initial,
        files: [["Rates.txt", "Price per diary"]],
        parent,
        references: root + " " + parent,
      },
    ]);
    const first = original[0]!;
    await local.inspect();
    await expect(local.dialog).toContainText("Your local reply matches the mailbox draft.");
    await expect(local.button("Replace mailbox draft")).toHaveCount(0);
    await local.close();
    await local.type(unsent);
    await local.review(unsent);
    await expect(local.dialog).toContainText("Your local reply is newer than the mailbox draft.");

    const both = await mailbox.visit("append", first.uid);
    expect(both).toEqual([
      first,
      {
        ...first,
        uid: expect.any(String),
        digest: expect.any(String),
        cc: ["estimates@stationery.test"],
        subject: "Re: Revised quantities",
        text: "Please check the revised rate.",
        files: [["Rates.txt", "Revised price"]],
      },
    ]);
    const external = both[1]!;
    expect(external.uid).not.toBe(first.uid);
    expect(external.digest).not.toBe(first.digest);
    await local.button("Replace mailbox draft").click();
    await expect(local.dialog).toContainText("We can’t tell which version is newer.");
    expect(await mailbox.visit()).toEqual(both);
    await local.close();
    expect(await mailbox.visit("remove", first.uid)).toEqual([external]);
    await page.close();
    await app.kill();
    await app.restart();
    const fresh = await browser.newPage();
    try {
      const restored = await openReply(app, fresh, ws, path);
      await expect(restored.editor).toHaveValue(unsent);
      await expect(restored.copies).toHaveValue(cc);
      await restored.inspect();
      await expect(restored.dialog).toContainText("We can’t tell which version is newer.");
      await expect(restored.dialog).toContainText(unsent);
      await expect(restored.dialog).toContainText(cc);
      await expect(restored.dialog).not.toContainText("estimates@stationery.test");
      await expect(restored.button("Replace mailbox draft")).toHaveCount(0);
      await expect(restored.button("Discard from mailbox")).toHaveCount(0);
      await expect(restored.button("Copy to reply")).toHaveCount(0);
      await restored.close();
      await fresh.getByRole("button", { name: /^Local drafts/ }).click();
      await restored.dialog.getByRole("textbox", { name: "Draft name" }).fill("Check rates");
      await restored.button("Copy text only").click();
      await expect(restored.editor).toHaveValue(unsent);
      await expect(restored.copies).toHaveValue("");
      await expect(restored.button("Remove Rates.txt from reply")).toHaveCount(0);
      await fresh.getByRole("button", { name: /^Local drafts/ }).click();
      await restored.button("Continue Unnamed draft").click();
      await expect(restored.editor).toHaveValue(unsent);
      await expect(restored.copies).toHaveValue(cc);
      await expect(restored.button("Remove Rates.txt from reply")).toBeVisible();
      expect(await mailbox.visit()).toEqual([external]);

      // Deleting the replacement must not permit a fresh APPEND.
      expect(await mailbox.visit("remove", external.uid)).toEqual([]);
      await restored.inspect();
      await expect(restored.dialog).toContainText("We can’t tell which version is newer.");
      await expect(restored.button("Save to mailbox")).toHaveCount(0);
      expect(await mailbox.visit()).toEqual([]);
      await nothingSent();
    } finally {
      await fresh.close();
    }
  } finally {
    await mailbox.stop();
  }
});
