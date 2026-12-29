import type { Conversation, Run } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("Home opens the live work list and the latest unread chat without including other workspaces", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Design studio");
  const privateSpace = await app.workspace("Other studio");
  const room = async (title: string, space: string) =>
    (await app.call("conversations.create", { title }, space)) as Conversation;
  const done = await room("Website review", ws);
  const hidden = await room("Unrelated client", privateSpace);
  const job = await room("Plan the week", ws);
  const send = async (c: Conversation, text: string, answer: string, slow = false) => {
    app.ai.turns.push({ when: text, steps: [() => ({ text: answer, slow })] });
    await app.call("messages.send", { conversation_id: c.id, text }, c.workspace_id);
  };
  const unread = async (c: Conversation) =>
    ((await app.call("conversations.get", { id: c.id }, c.workspace_id)) as Conversation).unread;
  await send(done, "Review the site", "The design is ready for review.");
  await expect.poll(() => unread(done)).toBeGreaterThan(0);
  await send(hidden, "Check the hidden file", "Private update.");
  await expect.poll(() => unread(hidden)).toBeGreaterThan(0);
  await send(job, "Prepare a launch plan", "Start the week with the new collection. ".repeat(200), true);
  const runs = async () => (await app.call("runs.list", { open: true }, ws)) as Run[];
  await expect.poll(async () => (await runs()).some((r) => r.state === "working")).toBe(true);
  // A live response starts an unread message too. Here the running chat was
  // already seen, leaving the completed result as the single unread chat.
  await expect.poll(() => unread(job)).toBeGreaterThan(0);
  await app.call("conversations.read", { id: job.id }, ws);
  await page.setViewportSize({ width: 1280, height: 720 });
  await app.open(page, "/", ws);
  const main = page.getByRole("main");
  const draft = main.locator("textarea[data-message]");
  const active = main.getByRole("button", { name: "1 job running" });
  const result = main.getByRole("link", { name: "1 unread chat" });
  await expect(active).toBeVisible();
  await expect(result).toHaveAttribute("href", "/chat/" + done.id);
  await expect(main).not.toContainText(/Nothing needs you|Unrelated client|Private update/);
  const recent = main.getByRole("region", { name: "Recent chats" });
  await expect(recent.getByRole("link", { name: /Website review/ })).toBeVisible();
  await expect(recent).not.toContainText("Plan the week");
  await expect(main.getByText("The design is ready for review.", { exact: true })).toHaveCount(1);
  await draft.fill("Sketch a short onboarding guide");
  await page.screenshot({ path: info.outputPath("today.png") });
  await active.press("Enter");
  await expect(page.getByRole("dialog", { name: "Agents and chats" })).toContainText("Plan the week");
  await page.keyboard.press("Escape");
  await expect(draft).toHaveValue("Sketch a short onboarding guide");
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(result).toBeInViewport();
  await page.screenshot({ path: info.outputPath("today-phone.png") });
  await result.click();
  await expect(page).toHaveURL(app.url + "/chat/" + done.id);
  await expect.poll(() => unread(done)).toBe(0);
  await page.goto(app.url + "/");
  await expect(draft).toHaveValue("Sketch a short onboarding guide");
  await expect(result).toHaveCount(0);
});

for (const task of [false, true]) {
  test(
    "Home checks " +
      (task ? "blocked tasks" : "workflow questions") +
      " before offering to resume and retries without remounting the composer",
    async ({ page, app }, info) => {
      const ws = await app.workspace("Service desk");
      await app.call("conversations.create", { title: "Delivery notes" }, ws);
      let failed = true;
      let waiting = false;
      let release!: () => void;
      const wait = new Promise<void>((resolve) => {
        release = resolve;
      });
      await page.routeWebSocket("**/rpc", (socket) => {
        const server = socket.connectToServer();
        socket.onMessage(async (message) => {
          const frame = JSON.parse(String(message));
          if (
            failed &&
            (task
              ? frame.op === "tasks.board" && frame.input.focus === "needs_help"
              : frame.op === "workflows.questions")
          ) {
            waiting = true;
            await wait;
            socket.send(
              JSON.stringify({ id: frame.id, error: { code: "unavailable", message: "Synthetic outage" } }),
            );
          } else server.send(message);
        });
      });
      await app.open(page, "/", ws);
      const main = page.getByRole("main");
      const draft = main.locator("textarea[data-message]");
      await draft.fill("Keep the client's draft intact");
      await expect.poll(() => waiting).toBe(true);
      const check = main.getByRole("button", { name: "Check again", exact: true });
      const clean = main.getByRole("heading", { name: "Nothing needs you right now" });
      await expect(main.getByRole("heading", { name: "Checking activity" })).toBeVisible();
      await expect(clean).toHaveCount(0);
      const handle = await draft.elementHandle();
      release();
      await expect(check).toBeVisible();
      await expect(clean).toHaveCount(0);
      await page.screenshot({ path: info.outputPath("retry.png") });
      failed = false;
      await check.click();
      await expect(clean).toHaveCount(0);
      await expect(main.getByRole("heading", { name: "Pick up where you left off" })).toBeVisible();
      await expect(check).toHaveCount(0);
      expect(await handle?.evaluate((node) => node.isConnected)).toBe(true);
      await expect(draft).toHaveValue("Keep the client's draft intact");
    },
  );
}

test("Home shows a viewer their own unread result after the owner has read it", async ({ page, app }) => {
  const ws = await app.workspace("Shared desk");
  const chat = (await app.call("conversations.create", { title: "Proof review" }, ws)) as Conversation;
  app.ai.turns.push({ when: "Check a proof", steps: [() => ({ text: "The final cover is ready." })] });
  await app.call("messages.send", { conversation_id: chat.id, text: "Check a proof" }, ws);
  await expect
    .poll(async () => ((await app.call("conversations.get", { id: chat.id }, ws)) as Conversation).preview)
    .toContain("final cover");
  await app.call("conversations.read", { id: chat.id }, ws);
  const { code } = (await app.call("devices.pair_start", {
    name: "Observer",
    role: "viewer",
    workspaces: [ws],
  })) as { code: string };
  const pair = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Observer" }),
  });
  const { ok } = (await pair.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  const main = page.getByRole("main");
  await expect(main.getByRole("link", { name: "1 unread chat" })).toHaveAttribute("href", "/chat/" + chat.id);
  await expect(
    main.getByRole("region", { name: "Recent chats" }).getByRole("link", { name: /Proof review/ }),
  ).toHaveAttribute("href", "/chat/" + chat.id);
  await expect(main.locator("textarea[data-message]")).toHaveCount(0);
  await expect(main.getByRole("button", { name: "Check again" })).toHaveCount(0);
  await expect(main.getByRole("button", { name: "Use computer" })).toHaveCount(0);
  await expect(main.getByRole("button", { name: "Set a goal" })).toHaveCount(0);
  await expect(main).not.toContainText("Nothing needs you right now");
});
