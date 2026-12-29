import type { Agent, Approval, Conversation, Entry, HomeBriefing, Task } from "../../src/contracts";
import { expect, test } from "./fixtures";

test.use({ timezoneId: "Europe/London" });

test("a newer blocked task and a declined request leave the next approval in view", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Corner Press");
  const lead = (await app.call("agents.lead", {}, ws)) as Agent;
  await app.call("agents.update", { id: lead.id, autonomy: "suggest" }, ws);
  const chat = (await app.call("conversations.create", { title: "Print proofs" }, ws)) as Conversation;
  const text = "Save both print proofs";
  app.ai.turns.push({
    when: text,
    steps: [
      ...["blue.txt", "gold.txt"].map((path) => () => ({
        tool: { name: "files.write", input: { path, text: "Draft proof" } },
      })),
      () => ({ text: "Finished reviewing the proofs." }),
    ],
  });
  await app.call("messages.send", { conversation_id: chat.id, text }, ws);
  const pending = () => app.call("approvals.list", { state: "pending" }, ws) as Promise<Approval[]>;
  await expect.poll(async () => (await pending()).length).toBe(2);
  const task = (await app.call("tasks.create", { title: "Pack the delivery" }, ws)) as Task;
  await app.call("tasks.update", { id: task.id, event: "start" }, ws);
  await app.call("tasks.update", { id: task.id, event: "stick", problem: "Need the address" }, ws);
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  const area = main.getByRole("region", { name: "Needs you" });
  await expect(area.getByText("2 approvals waiting")).toBeVisible();
  await expect(area.getByRole("link", { name: "Review all approvals" })).toHaveAttribute(
    "href",
    "/approvals",
  );
  const review = area.getByRole("article", { name: /Write .*txt/ });
  await expect(review).toHaveCount(1);
  await expect(main.getByRole("link", { name: "1 unread chat" })).toHaveAttribute("href", "/chat/" + chat.id);
  await expect(main.getByRole("region", { name: "Recent chats" })).toContainText("Needs you");
  await page.screenshot({ path: info.outputPath("decisions.png") });
  await main.getByRole("button", { name: "New request" }).press("Enter");
  const draft = main.locator("textarea[data-message]");
  await expect(draft).toBeFocused();
  await draft.fill("Keep this draft separate");
  const second = area.getByRole("button", { name: /Write .*txt/ });
  const blocked = area.getByRole("button", { name: /Stuck: Pack the delivery/ });
  await expect(second).toHaveAttribute("aria-expanded", "false");
  await expect(blocked).toHaveAttribute("aria-expanded", "false");
  await blocked.press("Enter");
  await expect(blocked).toHaveAttribute("aria-expanded", "true");
  await expect(area.getByText("Need the address")).toBeVisible();
  await blocked.press("Space");
  await expect(area.getByText("Need the address")).toHaveCount(0);
  await expect(blocked).toBeFocused();
  await review.getByRole("button", { name: "No", exact: true }).click();
  await expect.poll(async () => (await pending()).length).toBe(1);
  const [left] = await pending();
  await expect(
    area.getByRole("article", { name: left!.summary }).getByRole("button", { name: "No", exact: true }),
  ).toBeVisible();
  await expect(area.getByText("You said no")).toBeVisible();
  await expect(draft).toHaveValue("Keep this draft separate");
  await expect(main.getByRole("button", { name: "Edit draft" })).toBeVisible();
  expect(((await app.call("files.list", {}, ws)) as Entry[]).filter((file) => file.kind === "file")).toEqual(
    [],
  );
});

test("a failed briefing retries in place and opens every appointment in workspace time", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Lake studio");
  const day = new Intl.DateTimeFormat("en-CA", { timeZone: "Asia/Kolkata" }).format(new Date());
  const start = Date.parse(day + "T09:00:00+05:30");
  // Include both dates since the engine switches to tomorrow at the evening cutoff.
  for (const offset of [0, 86400000]) {
    for (let n = 0; n < 4; n++) {
      await app.call(
        "objects.create",
        {
          type: "appointment",
          fields: { title: "Fitting " + (n + 1), starts_at: start + offset + n * 3600000 },
        },
        ws,
      );
    }
  }
  const briefing = (await app.call("briefings.home", {}, ws)) as HomeBriefing;
  expect(briefing.appointments).toHaveLength(4);
  let fail = true;
  await page.routeWebSocket("**/rpc", (socket) => {
    const server = socket.connectToServer();
    socket.onMessage((raw) => {
      const frame = JSON.parse(String(raw));
      if (frame.op === "briefings.home" && fail) {
        socket.send(
          JSON.stringify({ id: frame.id, error: { code: "unavailable", message: "Synthetic outage" } }),
        );
      } else server.send(raw);
    });
  });
  app.ai.asked = [];
  await page.setViewportSize({ width: 1120, height: 760 });
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  const retry = main.getByRole("button", { name: "Check again", exact: true });
  await expect(retry).toBeVisible();
  await expect(main).not.toContainText("Nothing needs you right now");
  const draft = main.locator("textarea[data-message]");
  await draft.fill("Review my price list");
  const node = await draft.elementHandle();
  fail = false;
  await retry.click();
  await expect(retry).toHaveCount(0);
  await expect(main.getByRole("heading", { name: "Today’s work" })).toBeVisible();
  await expect(main.getByText("Ways to start")).toHaveCount(0);
  const fourth = main.getByRole("button", { name: /Fitting 4/ });
  await expect(fourth).toHaveCount(0);
  await expect(main.getByRole("button", { name: /Fitting 3/ })).toHaveCount(0);
  await main.getByRole("button", { name: "Show 2 more" }).click();
  await expect(fourth).toContainText(/12:00/);
  await expect(main).toContainText("Asia/Kolkata");
  await page.screenshot({ path: info.outputPath("briefing.png") });
  await fourth.click();
  await expect(page.getByRole("heading", { name: "Fitting 4" })).toBeVisible();
  await page.keyboard.press("Escape");
  expect(await node?.evaluate((el) => el.isConnected)).toBe(true);
  await expect(draft).toHaveValue("Review my price list");
  expect(app.ai.asked).toHaveLength(0);
});

test("Hindi Home previews a CV draft without a search, send or attachment on focus", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("नील स्टूडियो");
  await page.addInitScript(() =>
    localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi", theme: "dark" })),
  );
  await page.setViewportSize({ width: 360, height: 780 });
  let picked = 0;
  page.on("filechooser", () => picked++);
  app.ai.asked = [];
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  await expect(main.getByRole("heading", { name: "किससे शुरू करें?" })).toBeVisible();
  const cv = main.getByRole("button", { name: /मेरे CV से शुरू करें/ });
  await cv.focus();
  await expect(cv).toHaveAccessibleDescription(/मेरे जवाब का इंतज़ार/);
  await expect(main.locator("textarea[data-message]")).toHaveValue("");
  expect(picked).toBe(0);
  for (const width of [360, 1440]) {
    await page.setViewportSize({ width, height: 830 });
    expect(await main.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("first-hi-" + width + ".png") });
  }
  const chooser = page.waitForEvent("filechooser");
  await cv.press("Enter");
  await (await chooser).setFiles([]);
  await expect(main.locator("textarea[data-message]")).toHaveValue(/मेरे जवाब का इंतज़ार/);
  expect(picked).toBe(1);
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
  expect(app.ai.asked).toHaveLength(0);
});

test("a question being answered stays open when a newer request arrives", async ({ app, page }) => {
  const ws = await app.workspace("Paper shop");
  const chat = (await app.call("conversations.create", { title: "Packing" }, ws)) as Conversation;
  const text = "Check the carton size";
  const question = "Which size should I use?";
  app.ai.turns.push({
    when: text,
    steps: [
      () => ({ tool: { name: "messages.ask", input: { question, person_only: true } } }),
      () => ({ text: "Size recorded." }),
    ],
  });
  await app.call("messages.send", { conversation_id: chat.id, text }, ws);
  await page.setViewportSize({ width: 360, height: 780 });
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  const answer = main.getByRole("textbox", { name: "Your answer" });
  await answer.fill("Use a small carton");
  const task = (await app.call("tasks.create", { title: "Delivery label" }, ws)) as Task;
  await app.call("tasks.update", { id: task.id, event: "start" }, ws);
  await app.call("tasks.update", { id: task.id, event: "stick", problem: "Missing the postcode" }, ws);
  await expect(main.getByText("Missing the postcode")).toBeVisible();
  await expect(answer).toBeFocused();
  await expect(answer).toHaveValue("Use a small carton");
  expect(await main.locator("#page-scroll").evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(
    true,
  );
  await main.getByRole("button", { name: "Answer", exact: true }).click();
  await expect(answer).toHaveCount(0);
  await expect(main.getByText("Missing the postcode")).toBeVisible();
});

test("a narrow Today keeps one resume link and lets the keyboard reach every blocked task", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Fictional fabric shop");
  for (let i = 1; i <= 5; i++) {
    const task = (await app.call("tasks.create", { title: "Fitting " + i }, ws)) as Task;
    await app.call("tasks.update", { id: task.id, event: "start" }, ws);
    await app.call("tasks.update", { id: task.id, event: "stick", problem: "Missing measurement " + i }, ws);
  }
  for (const title of ["Old samples", "New samples"]) await app.call("conversations.create", { title }, ws);
  await page.setViewportSize({ width: 320, height: 740 });
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  const recent = main.getByRole("region", { name: "Recent chats" });
  await expect(recent.getByRole("link", { name: /samples/ })).toHaveCount(1);
  await expect(recent.getByRole("link", { name: "All chats" })).toHaveAttribute("href", "/chat");
  const area = main.getByRole("region", { name: "Needs you" });
  const details = area.getByRole("button", { name: /Stuck: Fitting/ });
  await expect(details).toHaveCount(2);
  await area.getByRole("button", { name: "Review all (5)" }).press("Enter");
  await expect(details).toHaveCount(4);
  await page.keyboard.press("Tab");
  await expect(details.nth(2)).toBeFocused();
  await details.last().press("Space");
  await expect(area.getByText(/Missing measurement/)).toHaveCount(2);
  await area.getByRole("button", { name: "Show less" }).press("Enter");
  await expect(details).toHaveCount(2);
  expect(await main.locator("#page-scroll").evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});
