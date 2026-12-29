import { linkComputer } from "./computers";
import { expect, test } from "./fixtures";
import { collection, formattedMailbox, invoice } from "./formatted-mail-fixture";
import { filedEmail } from "./mail-organization-fixture";

test("reads only the selected IMAP email and its inline picture, keeping plain text available", async ({
  app,
  page,
  context,
}) => {
  test.setTimeout(45_000);
  const workspace = await app.workspace("Shop orders");
  const outside: string[] = [];
  await context.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.origin === app.url) return route.continue();
    outside.push(url.href);
    return route.abort();
  });
  await context.routeWebSocket(
    (url) => url.host !== new URL(app.url).host,
    (socket) => {
      outside.push(socket.url());
      return socket.close();
    },
  );

  const mailbox = await formattedMailbox();
  try {
    const connection = await mailbox.connect(app, workspace);
    const order = await filedEmail(app, workspace, connection, invoice.subject);
    const pickup = await filedEmail(app, workspace, connection, collection.subject);
    expect(order.message.text.trim()).toBe(invoice.text);
    const viewer = await linkComputer(app, workspace, "viewer");
    const refused = await page.request.post(app.url + "/api/op/inbox.formatted_mail", {
      headers: { authorization: "Bearer " + viewer.token, "x-chausar-workspace": workspace },
      data: { thread_id: order.thread.id, message_id: order.message.id },
    });
    expect(await refused.json()).toMatchObject({ error: { code: "denied" } });

    await app.open(page, "/inbox?t=" + order.thread.id, workspace);
    const original = page.getByRole("list", { name: "Messages" }).getByText(invoice.text, { exact: true });
    const open = page.getByRole("button", { name: "View formatted email" });
    await expect(original).toBeVisible();
    await expect(open).toBeEnabled();
    expect(mailbox.reads).toEqual([]);

    await open.press("Enter");
    const dialog = page.getByRole("dialog", { name: "Formatted email" });
    await expect(dialog.getByText(/Links are inactive/)).toBeVisible();
    const article = dialog.getByRole("article");
    await expect(article.getByRole("heading", { name: "बिल & सामान" })).toBeVisible();
    await expect(article.locator("strong")).toHaveText("₹450");
    await expect(article.locator("em")).toHaveText("due Friday");
    await expect(article).toContainText("Two boxes");
    await expect(article.getByText("View order")).toBeVisible();
    await expect(article.locator("a, script, style, form, iframe, [onclick], [onload]")).toHaveCount(0);
    expect(await article.innerHTML()).not.toMatch(/tracker\.invalid|Private form|window\.print|cid:/);
    await expect(article.locator("img")).toHaveCount(1);
    const stamp = article.getByRole("img", { name: "Shop stamp" });
    await expect(stamp).toBeVisible();
    await expect(stamp).toHaveAttribute("src", /^data:image\/png;base64,iVBORw0KGgo/);
    await expect(stamp).toHaveJSProperty("naturalWidth", 24);
    await expect(stamp).toHaveJSProperty("naturalHeight", 12);
    expect(mailbox.reads).toEqual(["1:metadata", "1:1.2", "1:2"]);
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await expect(original).toBeVisible();

    // A changed Content-ID in the last IMAP answer must invalidate the whole preview.
    mailbox.state.changeStamp = true;
    await open.click();
    await expect(dialog.getByRole("alert")).toContainText("Couldn’t read the original email");
    await expect(article).toHaveCount(0);
    expect(mailbox.reads.slice(3)).toEqual(["1:metadata", "1:1.2", "1:2"]);
    await page.keyboard.press("Escape");
    await expect(original).toBeVisible();

    await page.evaluate(() => {
      const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
      localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
    });
    await page.goto(app.url + "/inbox?t=" + pickup.thread.id);
    const plain = page
      .getByRole("list", { name: "संदेश", exact: true })
      .getByText(collection.text, { exact: true });
    await expect(plain).toBeVisible();
    await page.getByRole("button", { name: "ईमेल फ़ॉर्मैट के साथ देखें" }).click();
    const fallback = page.getByRole("dialog", { name: "फ़ॉर्मैट के साथ ईमेल" });
    await expect(fallback.getByRole("status")).toContainText("बातचीत में सादा टेक्स्ट पढ़ें");
    await expect(fallback.locator("article, img")).toHaveCount(0);
    await page.keyboard.press("Escape");
    await expect(plain).toBeVisible();
    expect(mailbox.reads.slice(6)).toEqual(["2:metadata"]);
    const saved = await app.call("inbox.thread", { id: order.thread.id }, workspace);
    expect(saved).toMatchObject({ messages: [order.message] });
    expect(JSON.stringify(saved)).not.toMatch(/tracker\.invalid|iVBORw0KGgo|बिल & सामान/);
    expect(mailbox.unexpected).toEqual([]);
    expect(outside).toEqual([]);
  } finally {
    await mailbox.stop();
  }
});
