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

test("a delayed rejection restores the side draft without taking over a queued edit or the group", async ({
  page,
  app,
}) => {
  await page.setViewportSize({ width: 1440, height: 960 });
  const ws = await app.workspace("Birch workshop");
  const lead = (await app.call("agents.lead", {}, ws)) as { id: string };
  const artist = (await app.call("agents.create", { name: "Mina" }, ws)) as { id: string };
  const group = (await app.call(
    "conversations.create",
    {
      kind: "group",
      title: "Paper samples",
      agent_ids: [lead.id, artist.id],
    },
    ws,
  )) as { id: string };
  const side = (await app.call(
    "conversations.create",
    {
      parent_id: group.id,
      title: "Ink colours",
      agent_ids: [artist.id],
    },
    ws,
  )) as { id: string };
  await app.call("conversations.pause", { id: side.id }, ws);
  const input = { conversation_id: side.id };
  await app.call("messages.send", { ...input, text: "Waiting for proof" }, ws);

  let reject: (() => void) | undefined;
  const sends: string[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const engine = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op !== "messages.send") return engine.send(raw);
      sends.push(frame.input.conversation_id);
      if (sends.length > 1) return engine.send(raw);
      reject = () =>
        socket.send(
          JSON.stringify({
            id: frame.id,
            error: { code: "conflict", message: "Proof unavailable" },
          }),
        );
    });
  });
  await app.open(page, "/chat/" + group.id + "?panel=conversation:" + side.id, ws);
  const main = page.getByRole("textbox", { name: /Message Chausar or @mention/ });
  const panel = page.getByRole("complementary", { name: "Details" });
  const draft = panel.locator("textarea[data-message]");
  const queue = panel.getByRole("region", { name: "Waiting in line" });
  const edit = queue.getByRole("textbox");
  const attach = async (name: string) => {
    await panel.locator('input[type="file"][multiple]').setInputFiles({
      name,
      mimeType: "text/plain",
      buffer: Buffer.from("Fictional " + name),
    });
    await expect(panel.getByText(/Saved attachments stay/)).toBeVisible();
  };
  await main.fill("Order more paper");
  await draft.fill("Review the ink");
  await attach("swatch.txt");
  await draft.press("Enter");
  await expect.poll(() => sends).toEqual([side.id]);
  await draft.fill("Include the blue sample");
  await attach("blue.txt");
  await queue.getByRole("button", { name: "Change" }).click();
  await edit.fill("Waiting for revised proof");
  reject!();
  const combined = "Review the ink\n\nInclude the blue sample";
  await expect(draft).toHaveValue(combined);
  await expect(edit).toBeFocused();
  await expect(edit).toHaveValue("Waiting for revised proof");

  // Older saved states can reference the same uploaded version under two tray keys.
  await page.evaluate(
    ([workspace, chat]) => {
      const key = "chausar.chat-draft.v1." + JSON.stringify([location.host, workspace, chat]);
      const saved = JSON.parse(localStorage.getItem(key)!);
      saved.files.push({ ...saved.files[0], key: "duplicate" });
      localStorage.setItem(key, JSON.stringify(saved));
    },
    [ws, side.id],
  );
  await page.reload();
  await expect(main).toHaveValue("Order more paper");
  await expect(draft).toHaveValue(combined);
  for (const name of ["swatch.txt", "blue.txt"]) {
    await expect(button(page, "Remove " + name)).toHaveCount(1);
    await expect(panel.getByRole("button", { name: "Remove " + name })).toBeVisible();
  }
  await queue.getByRole("button", { name: "Continue editing" }).click();
  await expect(edit).toHaveValue("Waiting for revised proof");
  await expect(panel.getByText(/Saved drafts|Delivery was not confirmed/)).toHaveCount(0);
  expect(await app.call("messages.queue", input, ws)).toMatchObject([
    { state: "held", text: "Waiting for proof" },
  ]);
  expect(sends).toEqual([side.id]);

  await panel.getByRole("button", { name: "Send", exact: true }).click();
  await expect
    .poll(() => app.call("messages.queue", input, ws))
    .toMatchObject([
      { state: "held", text: "Waiting for proof" },
      { text: combined, files: [{ name: "swatch.txt" }, { name: "blue.txt" }] },
    ]);
  await expect(edit).toHaveValue("Waiting for revised proof");
  await expect(main).toHaveValue("Order more paper");
  expect(sends).toEqual([side.id, side.id]);
});

test("new chat keeps drafts and uploaded files with the selected agents across reloads", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Printed samples");
  const create = async (name: string) => (await app.call("agents.create", { name }, ws)) as { id: string };
  const first = await create("Mira");
  const second = await create("Lata");
  const open = (id: string) => page.goto(app.url + "/chat/new?with=" + id);
  const draft = page.locator("textarea[data-message]");
  await app.open(page, "/chat/new?with=" + first.id, ws);
  await draft.fill("Mira's outline");
  await upload(page);
  await expect(page.getByText(/Saved attachments stay/)).toBeVisible();
  await open(second.id);
  await expect(draft).toHaveValue("");
  await expect(button(page, "Remove agenda.txt")).toHaveCount(0);
  await draft.fill("Lata's outline");
  const picker = page.getByRole("group", { name: "Who it is for" });
  await picker.getByRole("button", { name: "Mira" }).click();
  await expect(draft).toHaveValue("");
  await draft.fill("Joint outline");
  await page.reload();
  await expect(draft).toHaveValue("Joint outline");
  await open(first.id);
  await expect(draft).toHaveValue("Mira's outline");
  await expect(button(page, "Remove agenda.txt")).toBeVisible();
  await open(second.id);
  await expect(draft).toHaveValue("Lata's outline");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});

test("retrying a direct message after a lost response reopens the original reply", async ({ page, app }) => {
  const ws = await app.workspace("Binding orders");
  const c = (await app.call("conversations.create", {}, ws)) as { id: string };
  const attempts: string[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let dropped: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message));
      if (frame.op === "messages.send") {
        if (!attempts.length) dropped = frame.id;
        attempts.push(frame.input.request_id);
      }
      server.send(message);
    });
    server.onMessage((message) => {
      if (dropped === undefined || JSON.parse(String(message)).id !== dropped) socket.send(message);
    });
  });
  await app.open(page, "/chat/" + c.id, ws);
  await box(page).fill("Keep the quote at 15 journals. Draft only.");
  await send(page).click();
  const replies = page.getByRole("article");
  await expect(replies).toHaveCount(2);
  expect(attempts).toEqual([expect.any(String)]);
  await page.reload();
  await button(page, "Saved drafts (1)").click();
  await button(page, "Open draft").click();
  await expect(
    page.getByRole("textbox", { name: "Draft awaiting delivery confirmation" }),
  ).not.toBeEditable();
  await expect(page.getByText("Original message", { exact: true })).toBeVisible();
  await expect(page.getByText(/Retrying keeps any later edits/)).toBeVisible();
  await button(page, "Retry this message").click();
  await expect(box(page)).toBeEditable();
  await expect(button(page, "Saved drafts (1)")).toHaveCount(0);
  expect(attempts).toEqual([attempts[0], attempts[0]]);
  await expect(replies).toHaveCount(2);
  const messages = (await app.call("messages.list", { conversation_id: c.id }, ws)) as { id: string }[];
  expect(messages).toHaveLength(2);
});
