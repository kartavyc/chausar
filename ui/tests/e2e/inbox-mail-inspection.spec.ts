import { readFileSync } from "node:fs";
import type { File, ThreadView } from "../../src/contracts";
import { expect, test } from "./fixtures";
import { filedEmail, organizationMailbox } from "./mail-organization-fixture";

test("inspect a workbook and return to the unsaved reply with its original mailbox, Cc and file", async ({
  app,
  page,
  context,
}) => {
  test.setTimeout(80_000);
  const ws = await app.workspace("Tea shop");
  const outside: string[] = [];
  await context.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === app.url) return route.continue();
    outside.push(url.href);
    return route.abort();
  });
  const desk = await organizationMailbox("orders@tea.invalid");
  const other = await organizationMailbox("billing@tea.invalid");
  try {
    const [orders, billing] = await Promise.all([desk.connect(app, ws), other.connect(app, ws)]);
    const workbook = readFileSync(
      new URL("../../../crates/files/tests/tables/seller-workbook.xlsx", import.meta.url),
    );
    desk.receive("December prices", undefined, workbook.toString("base64"), "prices.xlsx");
    other.receive(
      "Other order",
      undefined,
      Buffer.from("चाय ₹250\n<img src=https://tracker.invalid>\nचाय ₹350").toString("base64"),
      "list.txt",
    );
    const [first, second] = await Promise.all([
      filedEmail(app, ws, orders, "December prices"),
      filedEmail(app, ws, billing, "Other order"),
    ]);
    const read = () => app.call("inbox.thread", { id: first.thread.id }, ws) as Promise<ThreadView>;
    const path = "Offer.txt";
    const local = (await app.call("files.write", { path, text: "120 packets at ₹250" }, ws)) as File;
    const edits = "Please confirm 12 boxes.";
    const copy = "clerk@tea.invalid";
    const button = (name: string) => page.getByRole("button", { name, exact: true });
    const reply = page.getByRole("textbox", { name: "Reply", exact: true });
    const cc = page.getByRole("textbox", { name: "Cc", exact: true });
    await app.open(page, "/inbox?t=" + first.thread.id, ws);
    await expect(page.getByText("From orders@tea.invalid to orders@sender.example.invalid")).toBeVisible();
    await reply.fill(edits);
    await cc.fill(copy);
    await button("Attach a file").press("Enter");
    const picker = page.getByRole("dialog", { name: "Attach a file" });
    await expect(picker).toContainText(copy);
    await picker.getByRole("button", { name: /Offer.txt/ }).click();
    await button("Attach this version").press("Enter");
    const localPreview = button("Preview Offer.txt, version 1");
    await expect(page.getByText("Saved on this computer. Nothing sent.")).toBeVisible();
    await page.reload();
    await expect(page.getByText("Unfinished reply restored. Check it before sending.")).toBeVisible();
    await expect(reply).toHaveValue(edits);
    await expect(cc).toHaveValue(copy);
    await localPreview.press("Enter");
    await expect(page.getByRole("dialog", { name: path })).toContainText("120 packets");
    await page.keyboard.press("Escape");
    await button("Look up downloadable attachments").press("Enter");
    const preview = button("Preview prices.xlsx, MIME part 2");
    await expect(preview).toBeVisible();
    expect(desk.commands.filter((c) => c.includes("BODY.PEEK[2]"))).toHaveLength(0);
    await preview.press("Enter");
    const dialog = page.getByRole("dialog", { name: "prices.xlsx" });
    await expect(dialog).toContainText(desk.address);
    await expect(dialog.getByRole("cell", { name: "Orders" })).toBeVisible();
    await dialog.getByRole("combobox", { name: "Sheet" }).press("Enter");
    await page.getByRole("option", { name: "Transactions" }).press("Enter");
    await expect(dialog.getByText(/HYPERLINK/)).toBeVisible();
    await expect(dialog.locator("a,img,object,iframe,script")).toHaveCount(0);
    await dialog.getByRole("searchbox").fill("Commission");
    await expect(dialog.getByRole("row")).toHaveCount(3);
    await page.setViewportSize({ width: 390, height: 780 });
    await expect.poll(() => dialog.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
    await page.keyboard.press("Escape");
    await expect(reply).toHaveValue(edits);
    const choose = async (address: string) => {
      await button("All conversations").click();
      await page.getByRole("listitem").filter({ hasText: address }).getByRole("button").first().click();
    };
    await choose(other.address);
    await expect(reply).toHaveValue("");
    await expect(cc).toHaveValue("");
    await expect(localPreview).toHaveCount(0);
    await reply.fill("Separate question");
    await expect(page.getByText("Saved on this computer. Nothing sent.")).toBeVisible();
    await choose(desk.address);
    await expect(reply).toHaveValue(edits);
    await expect(cc).toHaveValue(copy);
    await expect(localPreview).toBeEnabled();
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.getByRole("link", { name: "Home", exact: true }).click();
    await expect(reply).toHaveCount(0);
    await page.goBack();
    await expect(reply).toHaveValue(edits);
    await expect(cc).toHaveValue(copy);
    await localPreview.click();
    await expect(page.getByRole("dialog", { name: path })).toContainText("120 packets");
    await app.call("files.write", { path, text: "Private costs", expect_version: local.version }, ws);
    await expect(page.getByRole("dialog", { name: path })).toHaveCount(0);
    await expect(page.getByText(/This file changed/)).toBeVisible();
    await expect(button("Save as draft")).toBeDisabled();
    await expect(button("Review email with Cc")).toBeDisabled();
    await expect(page.getByText("Private costs")).toHaveCount(0);
    await expect(reply).toHaveValue(edits);
    await expect(cc).toHaveValue(copy);
    expect((await read()).messages.filter((m) => m.direction === "out")).toEqual([]);
    const stored = await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]));
    expect(stored).not.toContain(edits);
    expect(stored).not.toContain(copy);
    await button("Remove Offer.txt from reply").click();
    await button("Save as draft").click();
    await expect(reply).toHaveValue("");
    await page.reload();
    await expect(reply).toHaveValue("");
    await button("Review draft").click();
    const review = page.getByRole("dialog", { name: "Review draft" });
    for (const value of [desk.address, copy, edits, "orders@sender.example.invalid"])
      await expect(review).toContainText(value);
    await expect(review).not.toContainText(other.address);
    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.setViewportSize({ width: 390, height: 780 });
    await page.goto(app.url + "/inbox?t=" + second.thread.id);
    await expect(page.getByRole("textbox", { name: "जवाब दें", exact: true })).toHaveValue("Separate question");
    await button("डाउनलोड के लिए संलग्न फ़ाइलें खोजें").press("Enter");
    await button("list.txt का MIME भाग 2 देखें").press("Enter");
    const text = page.getByRole("dialog", { name: "list.txt" });
    await text.getByRole("searchbox", { name: "टेक्स्ट में खोजें" }).fill("चाय");
    await expect(text.getByRole("status")).toContainText("कुल 2");
    await text.getByRole("button", { name: "अगला" }).press("Enter");
    await expect(text.locator("mark")).toHaveText("चाय");
    await expect(text.locator("a,img,object,iframe,script")).toHaveCount(0);
    await expect(text).toContainText("<img src=https://tracker.invalid>");
    await expect.poll(() => text.evaluate((e) => e.scrollWidth - e.clientWidth)).toBeLessThanOrEqual(1);
    expect(outside).toEqual([]);
    expect(await app.call("receipts.list", {}, ws)).toEqual([]);
  } finally {
    await desk.stop();
    await other.stop();
  }
});
