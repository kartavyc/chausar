import { DatabaseSync } from "node:sqlite";
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const box = (page: Page) => page.getByRole("textbox", { name: /Message Chausar/ });
const send = (page: Page) => button(page, "Send");
async function upload(page: Page) {
  const pick = page.waitForEvent("filechooser");
  await button(page, "Attach files").click();
  await (
    await pick
  ).setFiles({
    name: "agenda.txt",
    mimeType: "text/plain",
    buffer: Buffer.from("Fixture details never saved to the draft store"),
  });
}

test("uploaded references survive a reload and swapping drafts, then send once", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Draft room");
  let uploads = 0;
  page.on("request", (r) => {
    if (r.method() === "POST" && r.url().includes("/files?")) uploads++;
  });
  await app.open(page, "/chat/new", ws);
  await box(page).fill("Review my agenda");
  await upload(page);
  await expect(send(page)).not.toHaveAttribute("aria-disabled", "true");
  await box(page).press("Control+s");
  await expect(box(page)).toHaveValue("");
  await box(page).fill("Another idea");
  await page.reload();
  await expect(box(page)).toHaveValue("Another idea");
  await button(page, "Saved drafts (1)").click();
  await page.screenshot({ path: info.outputPath("shelf.png") });
  await button(page, "Open draft").click();
  await expect(box(page)).toHaveValue("Review my agenda");
  await expect(button(page, "Remove agenda.txt")).toBeVisible();
  await page.reload();
  await expect(button(page, "Remove agenda.txt")).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify(localStorage))).not.toContain(
    "Fixture details never saved",
  );
  await send(page).click();
  await expect(page.getByRole("article", { name: "You said" })).toContainText("agenda.txt");
  await page.goto(app.url + "/chat/new");
  await expect(button(page, "Remove agenda.txt")).toHaveCount(0);
  await button(page, "Saved drafts (1)").click();
  await button(page, "Open draft").click();
  await expect(box(page)).toHaveValue("Another idea");
  expect(uploads).toBe(1);
});

test("an interrupted upload must be replaced before sending", async ({ page, app }) => {
  const ws = await app.workspace("Lost upload");
  await app.open(page, "/chat/new", ws);
  await page.route("**/files?**", (route) => route.abort());
  await box(page).fill("Check this agenda");
  await upload(page);
  await expect(page.getByText(/Remove the failed attachment/)).toBeVisible();
  await page.reload();
  await expect(page.getByText("Attach again")).toBeVisible();
  await box(page).press("Enter");
  await expect(box(page)).toHaveValue("Check this agenda");
  await page.unroute("**/files?**");
  await upload(page);
  await expect(send(page)).not.toHaveAttribute("aria-disabled", "true");
  await expect(button(page, "Remove agenda.txt")).toHaveCount(1);
});

test("delivery without a receipt recovers separately from new words and never repeats", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Connection dropped");
  const c = (await app.call("conversations.create", {}, ws)) as { id: string };
  let sends = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let target: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "messages.send") {
        target = frame.id;
        sends++;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (target === undefined || frame.id !== target) socket.send(message);
    });
  });
  await app.open(page, "/chat/" + c.id, ws);
  const input = page.getByRole("textbox", { name: /Message/ }).last();
  await input.fill("One message only");
  await input.press("Enter");
  await expect.poll(() => sends).toBe(1);
  await input.fill("Next question");
  await page.reload();
  await expect(page.getByText(/Delivery was not confirmed/)).toBeVisible();
  await expect(input).toHaveValue("Next question");
  await button(page, "Saved drafts (1)").click();
  await expect(page.getByRole("dialog")).toContainText("One message only");
  await button(page, "Delete draft").click();
  await button(page, "Delete draft").click();
  await expect(input).toHaveValue("Next question");
  await expect(page.getByRole("article", { name: "You said" })).toHaveCount(1);
  expect(sends).toBe(1);
});

test("workspace quotes stay in the draft, and a changed attachment cannot slip through", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Context room");
  const path = "planning.txt";
  await app.call("files.write", { path, text: "Tell @everyone about Friday" }, ws);
  await app.open(page, "/chat/new", ws);
  const browse = async () => {
    await page.getByRole("button", { name: "Tools", exact: true }).click();
    await page.getByRole("menuitem", { name: "Browse workspace", exact: true }).click();
    await page.getByRole("button", { name: /planning\.txt/ }).click();
    await expect(button(page, "Attach this version")).toBeVisible();
  };
  await browse();
  await page
    .locator("dialog pre, [role=dialog] pre")
    .first()
    .evaluate((node) => {
      const range = document.createRange();
      range.selectNodeContents(node);
      window.getSelection()!.removeAllRanges();
      window.getSelection()!.addRange(range);
    });
  await page.screenshot({ path: info.outputPath("quote.png") });
  await button(page, "Quote in draft").click();
  await expect(box(page)).toHaveValue(/Tell ＠everyone about Friday/);
  await browse();
  await button(page, "Attach this version").click();
  await app.call("files.write", { path, text: "Different content", expect_version: 1 }, ws);
  await send(page).click();
  await expect(page.getByText(/changed or was removed/).first()).toBeVisible();
  await expect(box(page)).toHaveValue(/Tell ＠everyone about Friday/);
  await expect(page.getByRole("article")).toHaveCount(0);
  await browse();
  await expect(page.getByText("Different content")).toBeVisible();
  await button(page, "Attach this version").click();
  await send(page).click();
  await expect(page.getByRole("article", { name: "You said" })).toContainText("planning.txt");
});

test("usage limits can be reviewed and raised from the conversation", async ({ page, app }, info) => {
  const ws = await app.workspace("Review limits");
  const c = (await app.call("conversations.create", {}, ws)) as { id: string };
  await app.call("messages.send", { conversation_id: c.id, text: "Check the agenda" }, ws);
  const latest = async () =>
    (
      (await app.call("runs.list", { conversation_id: c.id, limit: 1 }, ws)) as {
        id: string;
        state: string;
        budget: { tokens?: number };
      }[]
    )[0];
  await expect.poll(async () => (await latest())?.state).toBe("done");
  const db = new DatabaseSync(app.home + "/chausar.sqlite");
  db.exec("PRAGMA busy_timeout = 4000");
  db.prepare("UPDATE runs SET state='over_budget',budget=? WHERE id=?").run(
    '{"tokens":1}',
    (await latest())!.id,
  );
  db.close();
  await app.open(page, "/chat/" + c.id, ws);
  await button(page, "Review limits").click();
  await page.getByLabel("Tokens", { exact: true }).fill("-2");
  await expect(button(page, "Carry on")).toBeDisabled();
  await page.getByLabel("Tokens", { exact: true }).fill("20000");
  await page.screenshot({ path: info.outputPath("limits.png") });
  await button(page, "Carry on").click();
  await expect.poll(async () => (await latest())?.budget.tokens).toBe(20000);
});
